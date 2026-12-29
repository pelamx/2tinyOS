//! Fetches pages over HTTP and HTTPS.

use crate::eprintln;
use crate::net::{Connection, Result};
use crate::sys::alloc::{format, vec::Vec};
use crate::tls;

/// Passes the whole answer on to `take`, piece by piece, with the lines before the page.
pub fn get(url: &str, mut take: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let (is_secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://").unwrap_or(url)),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (name, port) = host.split_once(':').unwrap_or((host, if is_secure { "443" } else { "80" }));
    let port = port.parse().map_err(|_| "geçersiz adres")?;
    if name.is_empty() || !rest.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("geçersiz adres");
    }
    let request = format!("GET /{path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: web\r\n\r\n");
    let mut connection = Connection::open(name, port)?;
    if is_secure {
        tls::exchange(&mut connection, name, request.as_bytes(), take)?;
    } else {
        connection.send(request.as_bytes())?;
        while connection.receive()? {
            take(&connection.incoming)?;
            connection.incoming.clear();
        }
        take(&connection.incoming)?;
    }
    connection.close()
}

/// Like get, but passes on only the page, and nothing if the server has another answer.
pub fn get_page(url: &str, mut take: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    // The start of the answer while it is still incomplete.
    let mut header = Some(Vec::new());
    get(url, |data| {
        let Some(start) = &mut header else { return take(data) };
        start.extend_from_slice(data);
        let Some(end) = start.windows(4).position(|end| end == b"\r\n\r\n") else { return Ok(()) };
        let line = start.split(|&byte| byte == b'\r').next().unwrap_or(&[]);
        if line.get(8..12) != Some(b" 200") {
            let line: Vec<u8> = line.iter().copied().filter(|byte| matches!(byte, b' '..=b'~')).collect();
            eprintln!("{}", str::from_utf8(&line).unwrap_or(""));
            return Err("sayfa alınamadı");
        }
        let result = take(&start[end + 4..]);
        header = None;
        result
    })?;
    if header.is_some() { Err("sunucudan sayfa gelmedi") } else { Ok(()) }
}
