//! The command line. It works on bytes, because checking UTF-8 would only add code.

use crate::fs::Error;
use crate::{keyboard, mem, print, program, sbi, storage, task, trap};

const CTRL_C: u8 = 3;
const LOAD_FAILED: &str = "yüklenemedi: dosya bozuk ya da bellek dolu\n";

const HELP: &str = "\
ls, cat <ad>, write <ad> <yazı>, rm <ad>
<program> [&], ps, kill <no>, Ctrl-C
echo <yazı>, mem, uptime, shutdown
";

pub fn run() -> ! {
    let mut buf = [0; 128];
    loop {
        print!("> ");
        execute(read_line(&mut buf).trim_ascii());
    }
}

// One list to search is much smaller than comparing with each name in code.
// execute and file_command use the positions in it.
const COMMANDS: &[u8] = b"help echo uptime mem ps run kill shutdown ls cat write rm";

fn execute(line: &[u8]) {
    let (command, args) = split(line);
    if command.is_empty() {
        return;
    }
    #[cfg(feature = "selftest")]
    if command == b"crash" {
        crate::selftest::crash(args);
    }
    match COMMANDS.split(|&byte| byte == b' ').position(|name| name == command) {
        // help
        Some(0) => print!(HELP),
        // echo
        Some(1) => print!(args, "\n"),
        // uptime
        Some(2) => print!((trap::now() / trap::TICKS_PER_MS / 1000) as usize, " saniyedir açık\n"),
        // mem
        Some(3) => print!(mem::free_kb(), " KB boş\n"),
        // ps
        Some(4) => task::list(),
        // run
        Some(5) => start_program(args),
        // kill
        Some(6) => {
            // kill refuses 0, the shell itself.
            let digit = |byte: u8| byte.is_ascii_digit().then(|| (byte - b'0') as usize);
            let id = args.iter().try_fold(0, |id, &byte| Some(id * 10 + digit(byte)?)).unwrap_or(0);
            if !task::kill(id) {
                print!("durdurulamaz\n");
            } else {
                while task::is_alive(id) {
                    task::sleep_ms(1);
                }
            }
        }
        // shutdown
        Some(7) => sbi::shutdown(),
        Some(command) => {
            if let Err(error) = file_command(command, args) {
                print!(error.text(), "\n");
            }
        }
        None => start_program(line),
    }
}

/// Splits off the first word.
fn split(line: &[u8]) -> (&[u8], &[u8]) {
    let end = line.iter().position(|&byte| byte == b' ').unwrap_or(line.len());
    let (word, rest) = line.split_at(end);
    (word, rest.trim_ascii())
}

fn file_command(command: usize, args: &[u8]) -> Result<(), Error> {
    storage::with(|fs, file| match command {
        // ls
        8 => fs.list(|name, size| print!(size, "\t", name, "\n")),
        // cat
        9 => {
            let size = fs.read(args, file)?;
            let text = &file[..size];
            if text.iter().any(|&byte| byte == 0) {
                print!("metin değil\n");
            } else {
                print!(text);
            }
            Ok(())
        }
        // write
        10 => {
            let (name, text) = split(args);
            file[..text.len()].copy_from_slice(text);
            file[text.len()] = b'\n';
            fs.write(name, &file[..=text.len()])
        }
        // rm
        _ => fs.remove(args),
    })
}

fn start_program(line: &[u8]) {
    let (line, background) = match line {
        [rest @ .., b'&'] => (rest.trim_ascii(), true),
        _ => (line, false),
    };
    let (name, args) = split(line);
    let loaded = storage::with(|fs, file| {
        let size = fs.read(name, file)?;
        Ok(program::load(&file[..size], args))
    });
    let (space, entry) = match loaded {
        Ok(Some(program)) => program,
        Ok(None) => return print!(LOAD_FAILED),
        Err(Error::NotFound) => return print!("bilinmeyen komut: ", name, " (help yaz)\n"),
        Err(error) => return print!(error.text(), "\n"),
    };
    match task::spawn_user(name, space, entry, args.len()) {
        Some(id) if background => print!("görev ", id, " başladı\n"),
        Some(id) => {
            task::set_foreground(Some(id));
            wait(id);
        }
        None => print!(LOAD_FAILED),
    }
}

/// Passes keys to a foreground program until it ends.
fn wait(id: usize) {
    while task::is_alive(id) {
        while let Some(byte) = sbi::poll_byte() {
            if byte == CTRL_C {
                task::kill(id);
                while keyboard::pop().is_some() {}
                print!("\x1b[?1049l\ndurduruldu\n"); // also leaves the full-screen mode edit uses
                break;
            }
            keyboard::push(byte);
            if keyboard::is_crowded() {
                break;
            }
        }
        // Slow down for a busy program, but keep looking for Ctrl-C.
        task::sleep_ms(if keyboard::is_crowded() { 100 } else { 1 });
    }
    task::set_foreground(None);
}

fn get_byte() -> u8 {
    loop {
        if let Some(byte) = keyboard::pop().or_else(sbi::poll_byte) {
            return byte;
        }
        task::sleep_ms(1);
    }
}

/// Reads one line with echo and backspace; input beyond the buffer is dropped.
fn read_line(buf: &mut [u8]) -> &[u8] {
    let mut len = 0;
    loop {
        match get_byte() {
            b'\r' | b'\n' => {
                print!("\n");
                return &buf[..len];
            }
            0x08 | 0x7f if len > 0 => {
                len -= 1;
                // Turkish letters take several bytes; remove the whole character.
                while len > 0 && buf[len] & 0xc0 == 0x80 {
                    len -= 1;
                }
                print!("\x08 \x08");
            }
            byte if byte >= b' ' && byte != 0x7f && len < buf.len() => {
                buf[len] = byte;
                len += 1;
                sbi::put_byte(byte);
            }
            _ => {}
        }
    }
}
