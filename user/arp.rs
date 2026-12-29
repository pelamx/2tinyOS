//! Checks the network: asks the gateway for its hardware address.
#![no_std]
#![no_main]

mod sys;

use sys::fs::Error;

// shortcut: QEMU's fixed addresses; DHCP will replace them
const OWN_IP: [u8; 4] = [10, 0, 2, 15];
const GATEWAY_IP: [u8; 4] = [10, 0, 2, 2];

const REQUEST: [u8; 10] = [
    8, 6, // Ethernet type: ARP
    0, 1, 8, 0, 6, 4, // IPv4 over Ethernet, with address sizes
    0, 1, // question
];

fn main(_args: &str) {
    match ask() {
        Ok(Some([a, b, c, d, e, f])) => println!("ağ geçidi: {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}"),
        Ok(None) => eprintln!("yanıt yok"),
        Err(error) => eprintln!("{}", error.text()),
    }
}

/// Returns the gateway's hardware address, or None if it does not answer within a second.
fn ask() -> Result<Option<[u8; 6]>, Error> {
    let own = sys::net_address()?;
    let mut frame = [0; 60]; // the shortest frame Ethernet allows
    frame[..6].fill(0xff); // to everyone
    frame[6..12].copy_from_slice(&own);
    frame[12..22].copy_from_slice(&REQUEST);
    frame[22..28].copy_from_slice(&own);
    frame[28..32].copy_from_slice(&OWN_IP);
    frame[38..42].copy_from_slice(&GATEWAY_IP);
    sys::send_frame(&frame)?;

    let mut buf = [0; 1514];
    for _ in 0..100 {
        while let len @ 1.. = sys::receive_frame(&mut buf)? {
            let is_answer = len >= 42 && buf[12..14] == [8, 6] && buf[20..22] == [0, 2] && buf[28..32] == GATEWAY_IP;
            if is_answer {
                return Ok(buf[22..28].try_into().ok());
            }
        }
        sys::sleep_ms(10);
    }
    Ok(None)
}
