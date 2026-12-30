//! Installs programs from the internet: apt search [WORD], apt install NAME..., apt remove NAME..., apt list
//!
//! The source is a folder on a web server with the programs and index.txt, which packages.sh makes.
//! Each line of the index is: name, size, SHA-256 checksum, description.
#![no_std]
#![no_main]

#[path = "../http.rs"]
mod http;
#[path = "../net.rs"]
mod net;
#[path = "../../../user/sys.rs"]
mod sys;
#[path = "../tls.rs"]
mod tls;

use net::Result;
use sha2::{Digest, Sha256};
use sys::Options;
use sys::alloc::{format, string::String, vec::Vec};

const SOURCE: &str = "https://raw.githubusercontent.com/pelamx/2tinyOS/main/packages";
/// A file with another address, for packages of one's own.
const SOURCE_FILE: &str = "/apt/source";

struct Package<'a> {
    name: &'a str,
    size: usize,
    checksum: &'a str,
    about: &'a str,
}

fn main(args: &str) {
    let options = Options::new(args, "", 1, "apt search [kelime] | install <ad>... | remove <ad>... | list");
    let (command, names) = options.names.split_first().unwrap();
    let result = match (command.as_ref(), names) {
        ("search", _) => search(names.first().map_or("", |name| name.as_ref())),
        ("install", [_, ..]) => install(names),
        ("remove", [_, ..]) => {
            names.iter().for_each(|name| remove(name.as_ref()));
            Ok(())
        }
        ("list", []) => list(),
        _ => options.fail(),
    };
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

fn source() -> Result<String> {
    if !sys::exists(SOURCE_FILE) {
        return Ok(SOURCE.into());
    }
    let address = sys::read(SOURCE_FILE).map_err(|error| error.text())?;
    Ok(str::from_utf8(address).map_err(|_| "geçersiz adres")?.trim().trim_end_matches('/').into())
}

fn download(url: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    http::get_page(url, |part| {
        data.extend_from_slice(part);
        Ok(())
    })?;
    Ok(data)
}

fn packages(index: &[u8]) -> Result<Vec<Package<'_>>> {
    let index = str::from_utf8(index).ok().filter(|text| !text.chars().any(|c| c.is_control() && c != '\n'));
    index.and_then(|text| text.lines().map(parse).collect()).ok_or("paket listesi bozuk")
}

fn parse(line: &str) -> Option<Package<'_>> {
    let mut fields = line.splitn(4, ' ');
    let name = fields.next()?;
    // The name becomes a path, so it must not lead out of the folder.
    let is_good = !name.is_empty()
        && name.len() <= 32
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    is_good.then_some(())?;
    Some(Package { name, size: fields.next()?.parse().ok()?, checksum: fields.next()?, about: fields.next()? })
}

fn receipt(name: &str) -> String {
    format!("/apt/{name}.txt")
}

fn is_installed(name: &str) -> bool {
    !name.contains('/') && sys::exists(&receipt(name))
}

fn search(word: &str) -> Result<()> {
    let index = download(&format!("{}/index.txt", source()?))?;
    for package in packages(&index)? {
        if package.name.contains(word) || package.about.contains(word) {
            let mark = if is_installed(package.name) { " [kurulu]" } else { "" };
            println!("{:10} {} ({}){mark}", package.name, package.about, sys::human(package.size));
        }
    }
    Ok(())
}

fn install(names: &[impl AsRef<str>]) -> Result<()> {
    let source = source()?;
    let index = download(&format!("{source}/index.txt"))?;
    let packages = packages(&index)?;
    for name in names.iter().map(|name| name.as_ref()) {
        let Some(package) = packages.iter().find(|package| package.name == name) else {
            eprintln!("{name}: böyle bir paket yok (apt search yaz)");
            continue;
        };
        let program = format!("/bin/{name}");
        if sys::exists(&program) && !is_installed(name) {
            eprintln!("{name}: sistemin kendi programı, değiştirilmedi");
            continue;
        }
        let data = download(&format!("{source}/{name}"))?;
        let checksum: String = Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect();
        if data.len() != package.size || checksum != package.checksum {
            eprintln!("{name}: inen dosya bozuk, kurulmadı");
            continue;
        }
        if !sys::is_folder("/apt") {
            sys::make_folder("/apt").map_err(|error| error.text())?;
        }
        // The receipt comes first: without it the program could be neither removed nor replaced.
        sys::write_file(&receipt(name), format!("{}\n", package.about).as_bytes()).map_err(|error| error.text())?;
        sys::write_file(&program, &data).map_err(|error| error.text())?;
        sys::set_rights(&program, None, Some(0o755)).map_err(|error| error.text())?;
        println!("{name} kuruldu ({})", sys::human(data.len()));
    }
    Ok(())
}

fn remove(name: &str) {
    if !is_installed(name) {
        return eprintln!("{name}: apt ile kurulmamış");
    }
    let program = format!("/bin/{name}");
    let result = if sys::exists(&program) { sys::remove_file(&program) } else { Ok(()) };
    match result.and_then(|()| sys::remove_file(&receipt(name))) {
        Ok(()) => println!("{name} silindi"),
        Err(error) => sys::complain(name, error),
    }
}

fn list() -> Result<()> {
    if !sys::is_folder("/apt") {
        return Ok(());
    }
    for entry in sys::list("/apt").map_err(|error| error.text())? {
        if let Some(name) = entry.name.strip_suffix(".txt") {
            let about = sys::read(&receipt(name)).map_err(|error| error.text())?;
            println!("{name:10} {}", str::from_utf8(about).unwrap_or("").trim_end());
        }
    }
    Ok(())
}
