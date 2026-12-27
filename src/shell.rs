//! The command line. It works on bytes, because checking UTF-8 would only add code.

use crate::fs::Error;
use crate::{keyboard, mem, print, program, sbi, storage, task, trap};

const CTRL_C: u8 = 3;
const LOAD_FAILED: &str = "yüklenemedi: dosya bozuk ya da bellek dolu\n";

const HELP: &str = "\
ls, cat <ad>, write <ad> <yazı>, rm <ad>, mv <ad> <yeni ad>
<program> [&], ps, kill <no>, Ctrl-C
echo <yazı>, mem, uptime, shutdown
diskte: cp head grep wc hex sleep clear edit web
";

pub fn run() -> ! {
    let mut buf = [0; mem::PAGE_SIZE];
    loop {
        print!("> ");
        execute(read_line(&mut buf).trim_ascii());
    }
}

// One list to search is much smaller than comparing with each name in code.
// execute and file_command use the positions in it.
const COMMANDS: &[u8] = b"help echo uptime mem ps run kill shutdown ls cat write rm mv";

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
    storage::with(|fs| match command {
        // ls
        8 => fs.list(|name, size| print!(size, "\t", name, "\n")),
        // cat
        9 => {
            let file = fs.open(args)?;
            let mut done = 0;
            while done < file.size {
                let text = fs.data(file, done)?;
                if text.contains(&0) {
                    print!("metin değil\n");
                    break;
                }
                print!(text);
                done += text.len();
            }
            Ok(())
        }
        // write
        10 => {
            let (name, text) = split(args);
            // The byte after the text becomes the end of the line.
            fs.write(name, text.len() + 1, |offset, data| {
                for (i, byte) in data.iter_mut().enumerate() {
                    *byte = *text.get(offset + i).unwrap_or(&b'\n');
                }
                Some(())
            })
        }
        // rm
        11 => fs.remove(args),
        // mv
        _ => {
            let (old, new) = split(args);
            fs.rename(old, new)
        }
    })
}

fn start_program(line: &[u8]) {
    let (line, background) = match line {
        [rest @ .., b'&'] => (rest.trim_ascii(), true),
        _ => (line, false),
    };
    let (name, args) = split(line);
    let loaded = storage::with(|fs| {
        let file = fs.open(name)?;
        Ok(program::load(fs, file, args))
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
            task::set_foreground(id);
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
    task::set_foreground(0);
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
