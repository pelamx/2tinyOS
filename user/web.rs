//! Fetches a page over HTTP: web example.com/path. Contains the whole network stack it needs:
//! ARP, IPv4, UDP, DHCP, DNS and one TCP connection.
// shortcut: no TLS, so anyone on the way can read and change the page; add it before sending secrets
#![no_std]
#![no_main]

mod sys;

use core::arch::asm;
use core::net::Ipv4Addr;
use core::ops::Range;

type Result<T> = core::result::Result<T, &'static str>;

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
const WINDOW: u16 = 16 * 1460;
/// The request must fit in one packet.
const MAX_REQUEST: usize = 1460;

fn main(args: &str) {
    if let Err(error) = fetch(args) {
        eprintln!("{error}");
    }
}

fn fetch(url: &str) -> Result<()> {
    if url.starts_with("https://") {
        return Err("https henüz yok, yalnızca http");
    }
    let url = url.strip_prefix("http://").unwrap_or(url);
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    let port = port.parse().map_err(|_| "geçersiz adres")?;
    if name.is_empty() || !url.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("kullanım: web <adres>");
    }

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
    let server = match name.parse::<Ipv4Addr>() {
        Ok(ip) => ip.to_bits(),
        Err(_) => net.look_up(name)?,
    };
    let mut request = Buffer { bytes: [0; MAX_REQUEST], len: 0 };
    for part in ["GET /", path, " HTTP/1.0\r\nHost: ", host, "\r\n\r\n"] {
        request.push(part.as_bytes())?;
    }
    net.download(server, port, &request.bytes[..request.len])
}

struct Buffer {
    bytes: [u8; MAX_REQUEST],
    len: usize,
}

impl Buffer {
    fn push(&mut self, data: &[u8]) -> Result<()> {
        let free = self.bytes.get_mut(self.len..self.len + data.len()).ok_or("adres çok uzun")?;
        free.copy_from_slice(data);
        self.len += data.len();
        Ok(())
    }
}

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

// shortcut: guessable by someone who knows the uptime; use the hardware's random numbers with TLS
fn random() -> u32 {
    let time: u64;
    // SAFETY: only reads the clock.
    unsafe { asm!("rdtime {}", out(reg) time) };
    (time.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as u32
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

        let id = random();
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
        let id = random();
        let port = 49152 | (id >> 16) as u16;
        let mut query = Buffer { bytes: [0; MAX_REQUEST], len: 0 };
        query.push(&(id as u16).to_be_bytes())?;
        query.push(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
        for label in name.trim_end_matches('.').split('.') {
            if label.is_empty() || label.len() > 63 {
                return Err("geçersiz adres");
            }
            query.push(&[label.len() as u8])?;
            query.push(label.as_bytes())?;
        }
        query.push(&[0, 0, 1, 0, 1])?;
        for _ in 0..4 {
            self.send_udp(self.dns, port, 53, &query.bytes[..query.len])?;
            let mut wait = 150;
            while let Some(range) = self.receive_udp(53, port, &mut wait)? {
                let answer = &self.frame[range];
                let is_ours = be32(&self.frame, 26) == self.dns
                    && answer.len() >= query.len
                    && answer[..2] == query.bytes[..2]
                    && answer[2] & 0x80 != 0;
                if is_ours {
                    return find_address(answer, query.len).ok_or("adres bulunamadı");
                }
            }
        }
        Err("ad sunucusu yanıt vermedi")
    }

    /// Sends the request over a new TCP connection and prints everything that comes back.
    fn download(&mut self, server: u32, port: u16, request: &[u8]) -> Result<()> {
        let own_port = 49152 | random() as u16;
        let first = random();
        let after_request = first.wrapping_add(1 + request.len() as u32);
        let mut header = [0; 24];
        header[..2].copy_from_slice(&own_port.to_be_bytes());
        header[2..4].copy_from_slice(&port.to_be_bytes());
        header[14..16].copy_from_slice(&WINDOW.to_be_bytes());
        let mut send = |net: &mut Net, flags, sequence: u32, expected: u32, data: &[u8]| {
            header[4..8].copy_from_slice(&sequence.to_be_bytes());
            header[8..12].copy_from_slice(&expected.to_be_bytes());
            // Only the first packet has an option: the largest packet we take.
            let len = if flags == SYN { 24 } else { 20 };
            header[20..].copy_from_slice(&[2, 4, 5, 180]);
            header[12] = len as u8 / 4 << 4;
            header[13] = flags;
            net.send(TCP, server, &header[..len], data)
        };

        // The next byte we expect; None until the server answers.
        let mut expected = None;
        let mut delivered = false;
        let mut previous = 0;
        let mut silent = 0;
        while silent < 10 {
            match expected {
                None => send(self, SYN, first, 0, &[])?,
                Some(expected) if !delivered => {
                    send(self, PSH | ACK, first.wrapping_add(1), expected, request)?
                }
                Some(expected) => send(self, ACK, after_request, expected, &[])?,
            }
            silent += 1;
            let mut wait = 100;
            while let Some(range) = self.receive(TCP, &mut wait)? {
                let from = be32(&self.frame, 26);
                let packet = &mut self.frame[range];
                if from != server || packet.len() < 20 || be16(packet, 0) != port || be16(packet, 2) != own_port {
                    continue;
                }
                let (sequence, acknowledged, flags) = (be32(packet, 4), be32(packet, 8), packet[13]);
                let Some(data) = packet.get_mut((packet[12] >> 4) as usize * 4..) else { continue };
                let Some(next) = expected else {
                    if acknowledged != first.wrapping_add(1) {
                        continue;
                    }
                    if flags & RST != 0 {
                        return Err("bağlantı reddedildi");
                    }
                    if flags & (SYN | ACK) == SYN | ACK {
                        expected = Some(sequence.wrapping_add(1));
                        silent = 0;
                        break;
                    }
                    continue;
                };
                if flags & RST != 0 && sequence == next {
                    return Err("bağlantı koptu");
                }
                if flags & ACK != 0 && acknowledged == after_request {
                    delivered = true;
                }
                let len = data.len() as u32;
                let mut next = next;
                let mut finished = false;
                // Anything out of order is dropped; the acknowledgement makes the server resend it.
                if sequence == next {
                    show(data, &mut previous);
                    next = next.wrapping_add(len);
                    finished = flags & FIN != 0;
                    if len > 0 {
                        silent = 0;
                        wait = 100;
                    }
                }
                expected = Some(next);
                if finished {
                    return send(self, FIN | ACK, after_request, next.wrapping_add(1), &[]);
                }
                if len > 0 || flags & (SYN | FIN) != 0 {
                    let sequence = if delivered { after_request } else { first.wrapping_add(1) };
                    send(self, ACK, sequence, next, &[])?;
                }
            }
        }
        Err(TIMEOUT)
    }
}

/// Prints text without control characters, which could otherwise take over the terminal.
fn show(data: &mut [u8], previous: &mut u8) {
    let mut len = 0;
    for i in 0..data.len() {
        let byte = data[i];
        let is_control = (byte < b' ' && byte != b'\n' && byte != b'\t')
            || byte == 0x7f
            || (*previous == 0xc2 && (0x80..0xa0).contains(&byte));
        *previous = byte;
        if !is_control {
            data[len] = byte;
            len += 1;
        }
    }
    let _ = sys::write(&data[..len]);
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
