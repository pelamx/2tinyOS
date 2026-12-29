//! The network stack: ARP, IPv4, UDP, DHCP, DNS and TCP.

use core::net::Ipv4Addr;
use core::ops::Range;

use crate::sys::{self, alloc::vec::Vec};

pub type Result<T> = core::result::Result<T, &'static str>;

const TIMEOUT: &str = "yanıt yok";

const TCP: u8 = 6;
const UDP: u8 = 17;
const BROADCAST: u32 = !0;

const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const PSH: u8 = 8;
const ACK: u8 = 16;

/// The kernel keeps the last 64 frames, for all programs together.
const WINDOW: u16 = 16 * MAX_DATA as u16;
/// The most data one packet carries.
const MAX_DATA: usize = 1460;

fn be16(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn be32(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// The Internet checksum before its final inversion; 0xffff over data that includes its checksum.
fn sum(start: u32, data: &[u8]) -> u32 {
    let total = data.chunks(2).fold(start, |total, pair| {
        total + ((pair[0] as u32) << 8 | *pair.get(1).unwrap_or(&0) as u32)
    });
    let total = (total & 0xffff) + (total >> 16);
    (total & 0xffff) + (total >> 16)
}

/// The start of a TCP or UDP checksum. The two addresses lie next to each other in the IP header.
fn pseudo_sum(addresses: &[u8], protocol: u8, len: usize) -> u32 {
    sum(protocol as u32 + len as u32, addresses)
}

fn random() -> Result<u32> {
    let mut bytes = [0; 4];
    sys::random(&mut bytes).map_err(|_| "rastgele sayı alınamadı")?;
    Ok(u32::from_ne_bytes(bytes))
}

struct Net {
    mac: [u8; 6],
    ip: u32,
    mask: u32,
    gateway: u32,
    dns: u32,
    /// The neighbour that packets go through, and its hardware address once known.
    hop: u32,
    hop_mac: Option<[u8; 6]>,
    frame: [u8; 1514],
}

impl Net {
    /// Starts using the network card and gets an address.
    fn open() -> Result<Net> {
        let mut net = Net {
            mac: sys::net_address().map_err(|error| error.text())?,
            ip: 0,
            mask: 0,
            gateway: 0,
            dns: 0,
            hop: 0,
            hop_mac: None,
            frame: [0; 1514],
        };
        net.configure()?;
        Ok(net)
    }

    fn send_frame(&self, frame: &[u8]) -> Result<()> {
        sys::send_frame(frame).map_err(|error| error.text())
    }

    fn send_arp(&self, kind: u8, to_mac: [u8; 6], to: u32) -> Result<()> {
        let mut frame = [0; 60]; // the shortest frame Ethernet allows
        frame[..6].copy_from_slice(&to_mac);
        frame[6..12].copy_from_slice(&self.mac);
        frame[12..22].copy_from_slice(&[8, 6, 0, 1, 8, 0, 6, 4, 0, kind]);
        frame[22..28].copy_from_slice(&self.mac);
        frame[28..32].copy_from_slice(&self.ip.to_be_bytes());
        frame[32..38].copy_from_slice(&to_mac);
        frame[38..42].copy_from_slice(&to.to_be_bytes());
        self.send_frame(&frame)
    }

    /// Sends an IP packet. The checksum's place in `header` must be zero.
    fn send(&mut self, protocol: u8, to: u32, header: &[u8], data: &[u8]) -> Result<()> {
        let mac = if to == BROADCAST { [0xff; 6] } else { self.route(to)? };
        let mut frame = [0; 1514];
        let len = header.len() + data.len();
        let end = 34 + len;
        frame[..6].copy_from_slice(&mac);
        frame[6..12].copy_from_slice(&self.mac);
        frame[12..16].copy_from_slice(&[8, 0, 0x45, 0]);
        frame[16..18].copy_from_slice(&(20 + len as u16).to_be_bytes());
        frame[20] = 0x40; // do not fragment
        frame[22..24].copy_from_slice(&[64, protocol]);
        frame[26..30].copy_from_slice(&self.ip.to_be_bytes());
        frame[30..34].copy_from_slice(&to.to_be_bytes());
        let checksum = !sum(0, &frame[14..34]) as u16;
        frame[24..26].copy_from_slice(&checksum.to_be_bytes());
        frame[34..34 + header.len()].copy_from_slice(header);
        frame[34 + header.len()..end].copy_from_slice(data);
        let checksum = !sum(pseudo_sum(&frame[26..34], protocol, len), &frame[34..end]) as u16;
        let at = if protocol == TCP { 50 } else { 40 };
        frame[at..at + 2].copy_from_slice(&checksum.to_be_bytes());
        self.send_frame(&frame[..end.max(60)])
    }

    /// Finds the hardware address that leads to `to`.
    fn route(&mut self, to: u32) -> Result<[u8; 6]> {
        let hop = if (to ^ self.ip) & self.mask == 0 { to } else { self.gateway };
        if hop != self.hop {
            self.hop = hop;
            self.hop_mac = None;
        }
        for _ in 0..5 {
            if let Some(mac) = self.hop_mac {
                return Ok(mac);
            }
            self.send_arp(1, [0xff; 6], hop)?;
            while self.receive(0, &mut 50)?.is_some() {}
        }
        self.hop_mac.ok_or(TIMEOUT)
    }

    /// Waits for a valid packet and returns where its contents are in `frame`. None comes after
    /// `wait` times 10 ms, or when the awaited hardware address arrives.
    fn receive(&mut self, protocol: u8, wait: &mut u32) -> Result<Option<Range<usize>>> {
        loop {
            let len = sys::receive_frame(&mut self.frame).map_err(|error| error.text())?;
            if len == 0 {
                if *wait == 0 {
                    return Ok(None);
                }
                *wait -= 1;
                sys::sleep_ms(10);
                continue;
            }
            let frame = &self.frame[..len];
            if len >= 42 && frame[12..14] == [8, 6] {
                let sender_mac = [frame[22], frame[23], frame[24], frame[25], frame[26], frame[27]];
                let sender = be32(frame, 28);
                if frame[21] == 1 && be32(frame, 38) == self.ip && self.ip != 0 {
                    self.send_arp(2, sender_mac, sender)?;
                } else if frame[21] == 2 && sender == self.hop && self.hop_mac.is_none() {
                    self.hop_mac = Some(sender_mac);
                    return Ok(None);
                }
                continue;
            }
            if len < 34 || frame[12..14] != [8, 0] || frame[14] >> 4 != 4 || frame[23] != protocol {
                continue;
            }
            let start = 14 + (frame[14] & 15) as usize * 4;
            let end = 14 + be16(frame, 16) as usize;
            // The other end must not split packets, because they fit.
            let is_fragment = be16(frame, 20) & 0x3fff != 0;
            if start < 34 || end < start || end > len || is_fragment || sum(0, &frame[14..start]) != 0xffff {
                continue;
            }
            // Before there is an address, DHCP answers go to everyone or to the future address.
            if self.ip != 0 && be32(frame, 30) != self.ip {
                continue;
            }
            let contents = &frame[start..end];
            let no_checksum = protocol == UDP && contents.len() >= 8 && be16(contents, 6) == 0;
            let total = sum(pseudo_sum(&frame[26..34], protocol, contents.len()), contents);
            if no_checksum || total == 0xffff {
                return Ok(Some(start..end));
            }
        }
    }

    fn send_udp(&mut self, to: u32, from_port: u16, to_port: u16, data: &[u8]) -> Result<()> {
        let mut header = [0; 8];
        header[..2].copy_from_slice(&from_port.to_be_bytes());
        header[2..4].copy_from_slice(&to_port.to_be_bytes());
        header[4..6].copy_from_slice(&(8 + data.len() as u16).to_be_bytes());
        self.send(UDP, to, &header, data)
    }

    /// Like receive, but only for UDP between the given ports.
    fn receive_udp(&mut self, from_port: u16, to_port: u16, wait: &mut u32) -> Result<Option<Range<usize>>> {
        while let Some(range) = self.receive(UDP, wait)? {
            let packet = &self.frame[range.clone()];
            if packet.len() >= 8 && be16(packet, 0) == from_port && be16(packet, 2) == to_port {
                return Ok(Some(range.start + 8..range.end));
            }
        }
        Ok(None)
    }

    /// Gets an address with DHCP.
    fn configure(&mut self) -> Result<()> {
        const DISCOVER: u8 = 1;
        const OFFER: u8 = 2;
        const REQUEST: u8 = 3;
        const CONFIRM: u8 = 5;

        let id = random()?;
        let (mut offered, mut server) = (0, 0);
        for _ in 0..8 {
            let kind = if server == 0 { DISCOVER } else { REQUEST };
            let mut message = [0; 300];
            message[..3].copy_from_slice(&[1, 1, 6]);
            message[4..8].copy_from_slice(&id.to_be_bytes());
            message[10] = 0x80; // answer to everyone
            message[28..34].copy_from_slice(&self.mac);
            message[236..240].copy_from_slice(&[99, 130, 83, 99]);
            // Asks for the mask, the gateway and the name server.
            message[240..248].copy_from_slice(&[53, 1, kind, 55, 3, 1, 3, 6]);
            if kind == REQUEST {
                message[248..250].copy_from_slice(&[50, 4]);
                message[250..254].copy_from_slice(&u32::to_be_bytes(offered));
                message[254..256].copy_from_slice(&[54, 4]);
                message[256..260].copy_from_slice(&u32::to_be_bytes(server));
            }
            message[if kind == REQUEST { 260 } else { 248 }] = 255;
            self.send_udp(BROADCAST, 68, 67, &message)?;

            let mut wait = 100;
            while let Some(range) = self.receive_udp(67, 68, &mut wait)? {
                let answer = &self.frame[range];
                if answer.len() < 240 || answer[0] != 2 || be32(answer, 4) != id {
                    continue;
                }
                let option = |code| find_option(&answer[240..], code);
                let address = |code| option(code).filter(|data| data.len() >= 4).map(|data| be32(data, 0));
                match option(53) {
                    Some(&[OFFER]) if kind == DISCOVER => {
                        offered = be32(answer, 16);
                        server = address(54).unwrap_or(0);
                        break;
                    }
                    Some(&[CONFIRM]) if kind == REQUEST => {
                        let (mask, gateway) = (address(1).unwrap_or(!0), address(3).unwrap_or(0));
                        self.dns = address(6).unwrap_or(gateway);
                        (self.ip, self.mask, self.gateway) = (offered, mask, gateway);
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
        Err("ağ adresi alınamadı")
    }

    /// Asks DNS for a name's address.
    fn look_up(&mut self, name: &str) -> Result<u32> {
        let id = random()?;
        let port = 49152 | (id >> 16) as u16;
        let mut query = Vec::from((id as u16).to_be_bytes());
        query.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        if name.len() > 253 {
            return Err("geçersiz adres");
        }
        for label in name.trim_end_matches('.').split('.') {
            if label.is_empty() || label.len() > 63 {
                return Err("geçersiz adres");
            }
            query.push(label.len() as u8);
            query.extend(label.as_bytes());
        }
        query.extend([0, 0, 1, 0, 1]);
        for _ in 0..4 {
            self.send_udp(self.dns, port, 53, &query)?;
            let mut wait = 150;
            while let Some(range) = self.receive_udp(53, port, &mut wait)? {
                let answer = &self.frame[range];
                let is_ours = be32(&self.frame, 26) == self.dns
                    && answer.len() >= query.len()
                    && answer[..2] == query[..2]
                    && answer[2] & 0x80 != 0;
                if is_ours {
                    return find_address(answer, query.len()).ok_or("adres bulunamadı");
                }
            }
        }
        Err("ad sunucusu yanıt vermedi")
    }
}

/// A TCP connection.
pub struct Connection {
    net: Net,
    server: u32,
    port: u16,
    own_port: u16,
    /// The number of the next byte we send.
    sequence: u32,
    /// The number of the next byte we expect.
    expected: u32,
    /// What has arrived; the user of the connection takes it out.
    pub incoming: Vec<u8>,
    is_finished: bool,
}

struct Packet {
    sequence: u32,
    acknowledged: u32,
    flags: u8,
    /// Where the data is in the frame.
    data: Range<usize>,
}

impl Connection {
    pub fn open(name: &str, port: u16) -> Result<Connection> {
        let mut net = Net::open()?;
        let server = match name.parse::<Ipv4Addr>() {
            Ok(ip) => ip.to_bits(),
            Err(_) => net.look_up(name)?,
        };
        let own_port = 49152 | random()? as u16;
        let sequence = random()?;
        let incoming = Vec::new();
        let mut connection =
            Connection { net, server, port, own_port, sequence, expected: 0, incoming, is_finished: false };
        for _ in 0..10 {
            connection.send_packet(SYN, &[])?;
            let mut wait = 100;
            while let Some(packet) = connection.receive_packet(&mut wait)? {
                if packet.acknowledged != sequence.wrapping_add(1) {
                    continue;
                }
                if packet.flags & RST != 0 {
                    return Err("bağlantı reddedildi");
                }
                if packet.flags & (SYN | ACK) == SYN | ACK {
                    connection.sequence = packet.acknowledged;
                    connection.expected = packet.sequence.wrapping_add(1);
                    connection.send_packet(ACK, &[])?;
                    return Ok(connection);
                }
            }
        }
        Err(TIMEOUT)
    }

    fn send_packet(&mut self, flags: u8, data: &[u8]) -> Result<()> {
        let mut header = [0; 24];
        header[..2].copy_from_slice(&self.own_port.to_be_bytes());
        header[2..4].copy_from_slice(&self.port.to_be_bytes());
        header[4..8].copy_from_slice(&self.sequence.to_be_bytes());
        header[8..12].copy_from_slice(&self.expected.to_be_bytes());
        // Only the first packet has an option: the largest packet we take.
        let len = if flags == SYN { 24 } else { 20 };
        header[12] = len as u8 / 4 << 4;
        header[13] = flags;
        header[14..16].copy_from_slice(&WINDOW.to_be_bytes());
        header[20..].copy_from_slice(&[2, 4, 5, 180]);
        self.net.send(TCP, self.server, &header[..len], data)
    }

    fn receive_packet(&mut self, wait: &mut u32) -> Result<Option<Packet>> {
        while let Some(range) = self.net.receive(TCP, wait)? {
            let from = be32(&self.net.frame, 26);
            let packet = &self.net.frame[range.clone()];
            if from != self.server
                || packet.len() < 20
                || be16(packet, 0) != self.port
                || be16(packet, 2) != self.own_port
            {
                continue;
            }
            let start = (packet[12] >> 4) as usize * 4;
            if start < 20 || start > packet.len() {
                continue;
            }
            return Ok(Some(Packet {
                sequence: be32(packet, 4),
                acknowledged: be32(packet, 8),
                flags: packet[13],
                data: range.start + start..range.end,
            }));
        }
        Ok(None)
    }

    /// Handles the next packet and returns how far the server has our data; None after a pause.
    fn step(&mut self, wait: &mut u32) -> Result<Option<u32>> {
        let Some(packet) = self.receive_packet(wait)? else { return Ok(None) };
        if packet.flags & RST != 0 && packet.sequence == self.expected {
            return Err("bağlantı koptu");
        }
        let len = packet.data.len() as u32;
        // Anything out of order is dropped; the acknowledgement makes the server resend it.
        if packet.sequence == self.expected && !self.is_finished {
            self.incoming.extend_from_slice(&self.net.frame[packet.data]);
            self.is_finished = packet.flags & FIN != 0;
            self.expected = self.expected.wrapping_add(len + self.is_finished as u32);
        }
        if len > 0 || packet.flags & (SYN | FIN) != 0 {
            self.send_packet(ACK, &[])?;
        }
        Ok(Some(if packet.flags & ACK != 0 { packet.acknowledged } else { self.sequence }))
    }

    /// Sends data and waits until the server has it.
    // shortcut: one packet at a time, which is slow for uploads; send a window's worth when something uploads
    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        'next: for part in data.chunks(MAX_DATA) {
            let end = self.sequence.wrapping_add(part.len() as u32);
            for _ in 0..10 {
                self.send_packet(PSH | ACK, part)?;
                let mut wait = 100;
                while let Some(acknowledged) = self.step(&mut wait)? {
                    if acknowledged == end {
                        self.sequence = end;
                        continue 'next;
                    }
                }
            }
            return Err(TIMEOUT);
        }
        Ok(())
    }

    /// Waits for more data in `incoming`. False means the server has sent everything.
    pub fn receive(&mut self) -> Result<bool> {
        let before = self.incoming.len();
        for _ in 0..10 {
            let mut wait = 100;
            while !self.is_finished && self.step(&mut wait)?.is_some() {
                if self.incoming.len() > before {
                    return Ok(true);
                }
            }
            if self.is_finished {
                return Ok(false);
            }
            self.send_packet(ACK, &[])?;
        }
        Err(TIMEOUT)
    }

    pub fn close(&mut self) -> Result<()> {
        self.send_packet(FIN | ACK, &[])
    }
}

/// Finds a DHCP option.
fn find_option(mut options: &[u8], wanted: u8) -> Option<&[u8]> {
    loop {
        match *options {
            [0, ref rest @ ..] => options = rest,
            [code, len, ref rest @ ..] if code != 255 => {
                let (data, rest) = rest.split_at_checked(len as usize)?;
                if code == wanted {
                    return Some(data);
                }
                options = rest;
            }
            _ => return None,
        }
    }
}

/// Finds the first IPv4 address in a DNS answer whose records start at `at`.
fn find_address(answer: &[u8], mut at: usize) -> Option<u32> {
    for _ in 0..be16(answer, 6) {
        loop {
            match *answer.get(at)? {
                0 => break at += 1,
                0xc0.. => break at += 2,
                len => at += 1 + len as usize,
            }
        }
        let record = answer.get(at..at + 10)?;
        let len = be16(record, 8) as usize;
        let data = answer.get(at + 10..at + 10 + len)?;
        if record[..4] == [0, 1, 0, 1] && len == 4 {
            return Some(be32(data, 0));
        }
        at += 10 + len;
    }
    None
}
