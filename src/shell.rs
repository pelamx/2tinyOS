//! The command line. It works on bytes, because checking UTF-8 would only add code.

use core::ptr;

use crate::fs::{Error, Name};
use crate::pipe::{self, Pipe};
use crate::{keyboard, mem, print, program, sbi, storage, task, trap};

const CTRL_C: u8 = 3;
/// How much a program may be ahead of the one that reads its output.
const PIPE_SIZE: usize = 64 << 10;
const LOAD_FAILED: &str = "yüklenemedi: dosya bozuk ya da bellek dolu\n";

static mut HISTORY: History = History { bytes: [0; mem::PAGE_SIZE], len: 0 };

pub fn run() -> ! {
    let mut buf = [0; mem::PAGE_SIZE];
    let mut folder = Name::ROOT;
    // SAFETY: the shell alone uses it, and run is called once.
    let history = unsafe { &mut *&raw mut HISTORY };
    loop {
        print!(folder.file(), "> ");
        let line = read_line(&mut buf, history).trim_ascii();
        history.add(line);
        execute(line, &mut folder);
    }
}

// One list to search is much smaller than comparing with each name in code.
// builtin and file_command use the positions in it.
const COMMANDS: &[u8] = b"uptime mem ps kill shutdown write cd pwd";

fn execute(line: &[u8], folder: &mut Name) {
    #[cfg(feature = "selftest")]
    if let (b"crash", args) = split(line) {
        crate::selftest::crash(args);
    }
    match split(line).0 {
        b"" => {}
        // Its text may contain anything, also | and >.
        b"write" => {
            builtin(line, folder);
        }
        _ => pipeline(line, folder),
    }
}

/// Runs a command of the shell itself; returns whether it is one.
fn builtin(line: &[u8], folder: &mut Name) -> bool {
    let (command, args) = split(line);
    match COMMANDS.split(|&byte| byte == b' ').position(|name| name == command) {
        // uptime
        Some(0) => print!((trap::now() / trap::TICKS_PER_MS / 1000) as usize, " saniyedir açık\n"),
        // mem
        Some(1) => print!(mem::free_kb(), " KB boş\n"),
        // ps
        Some(2) => task::list(),
        // kill
        Some(3) => {
            // kill refuses 0, the shell itself.
            let digit = |byte: u8| byte.is_ascii_digit().then(|| (byte - b'0') as usize);
            let id = args.iter().try_fold(0, |id, &byte| Some(id * 10 + digit(byte)?)).unwrap_or(0);
            if !task::kill(id) {
                print!("durdurulamaz\n");
            } else {
                // Nothing more to print, and other tasks may print while this sleeps.
                pipe::capture(ptr::null_mut());
                while task::is_alive(id) {
                    task::sleep_ms(1);
                }
            }
        }
        // shutdown
        Some(4) => sbi::shutdown(),
        Some(command) => {
            if let Err(error) = file_command(command, args, folder) {
                print!(error.text(), "\n");
            }
        }
        None => return false,
    }
    true
}

/// A line of commands that is being started.
struct Pipeline<'a> {
    /// The reader's end of the pipe from the previous command; null for none.
    input: *mut Pipe,
    /// Both ends of the pipe for the next command's output; null for none.
    output: *mut Pipe,
    /// The file that gets the output.
    target: Option<&'a [u8]>,
    /// The programs have the numbers from first to last; 0 for none.
    first: usize,
    last: usize,
    in_background: bool,
}

fn pipeline(line: &[u8], folder: &mut Name) {
    let (line, in_background) = match line {
        [rest @ .., b'&'] => (rest.trim_ascii(), true),
        _ => (line, false),
    };
    let null = ptr::null_mut();
    let mut state = Pipeline { input: null, output: null, target: None, first: 0, last: 0, in_background };
    let result = state.start(line, folder);
    let ids = state.first.max(1)..state.last + 1;
    match result {
        Ok(()) if in_background && state.last > 0 => print!("görev ", state.last, " başladı\n"),
        Ok(()) => {
            task::set_foreground(state.last);
            let is_done = wait(ids);
            // SAFETY: this still has the reader's end.
            if let (Some(name), Some(pipe), true) = (state.target, unsafe { state.input.as_mut() }, is_done)
                && !pipe.is_broken
            {
                let write = |fs: &mut crate::fs::Fs<_>| {
                    fs.write(&Name::new(folder, name)?, pipe.len, |_, data| {
                        data.iter_mut().try_for_each(|byte| pipe.take().map(|next| *byte = next))
                    })
                };
                if let Err(error) = storage::with(write) {
                    print!(name, ": ", error.text(), "\n");
                }
            }
        }
        Err(message) => {
            print!(message);
            ids.for_each(|id| {
                task::kill(id);
            });
        }
    }
    pipe::close(state.input, true, false);
    pipe::close(state.output, true, true);
}

const MISPLACED: &str = "| < ya da > yanlış yerde\n";

impl<'a> Pipeline<'a> {
    /// An error is a message to print; an empty one was printed already.
    fn start(&mut self, mut rest: &'a [u8], folder: &mut Name) -> Result<(), &'static str> {
        loop {
            let (command, after) = rest.split_at(find_operator(rest));
            let command = command.trim_ascii();
            let command = if let (b"run", program) = split(command) { program } else { command };
            rest = after;
            while let [operator @ (b'<' | b'>'), after @ ..] = rest {
                let is_input = *operator == b'<';
                let (is_append, after) = match after {
                    [b'>', after @ ..] if !is_input => (true, after),
                    _ => (false, after),
                };
                let after = after.trim_ascii_start();
                let len = after.iter().position(|byte| b" |<>".contains(byte)).unwrap_or(after.len());
                let name = &after[..len];
                rest = after[len..].trim_ascii_start();
                let used = if is_input { self.input } else { self.output };
                if name.is_empty() || !used.is_null() || !is_input && self.in_background {
                    return Err(MISPLACED);
                }
                let pipe = pipe::new(usize::MAX).ok_or(LOAD_FAILED)?;
                if is_input {
                    self.input = pipe;
                } else {
                    (self.output, self.target) = (pipe, Some(name));
                }
                // SAFETY: this has the pipe's ends.
                let pipe = unsafe { &mut *if is_input { self.input } else { self.output } };
                let result = if is_input || is_append { fill(pipe, name, folder) } else { Ok(()) };
                if is_input {
                    pipe::close(pipe, false, true);
                }
                match result {
                    Err(Error::NotFound) if is_append => {}
                    Err(error) => {
                        print!(name, ": ", error.text(), "\n");
                        return Err("");
                    }
                    Ok(()) => {}
                }
            }
            let has_next = match rest {
                [] => false,
                [b'|', after @ ..] if self.target.is_none() => {
                    rest = after;
                    self.output = pipe::new(PIPE_SIZE).ok_or(LOAD_FAILED)?;
                    true
                }
                _ => return Err(MISPLACED),
            };
            if command.is_empty() {
                return Err(MISPLACED);
            }

            pipe::capture(self.output);
            let is_builtin = builtin(command, folder);
            pipe::capture(ptr::null_mut());
            if is_builtin {
                pipe::close(self.input, true, false);
                pipe::close(self.output, false, true);
            } else {
                self.last = start_program(command, folder, (self.input, self.output)).ok_or("")?;
                if self.first == 0 {
                    self.first = self.last;
                }
            }
            (self.input, self.output) = (self.output, ptr::null_mut());
            if !has_next {
                return Ok(());
            }
        }
    }
}

/// Finds the first | < or > that is not in quotes or after a backslash.
fn find_operator(line: &[u8]) -> usize {
    let mut quote = None;
    let mut is_escaped = false;
    for (i, &byte) in line.iter().enumerate() {
        match byte {
            _ if is_escaped => is_escaped = false,
            _ if quote == Some(byte) => quote = None,
            _ if quote.is_some() => {}
            b'\\' => is_escaped = true,
            b'\'' | b'"' => quote = Some(byte),
            b'|' | b'<' | b'>' => return i,
            _ => {}
        }
    }
    line.len()
}

/// Puts a file into a pipe.
fn fill(pipe: &mut Pipe, name: &[u8], folder: &Name) -> Result<(), Error> {
    storage::with(|fs| {
        let file = fs.open(&Name::new(folder, name)?)?;
        let mut done = 0;
        while done < file.size {
            let data = fs.data(file, done)?;
            if !data.iter().all(|&byte| pipe.put(byte)) {
                return Err(Error::NoMemory);
            }
            done += data.len();
        }
        Ok(())
    })
}

/// Splits off the first word.
fn split(line: &[u8]) -> (&[u8], &[u8]) {
    let end = line.iter().position(|&byte| byte == b' ').unwrap_or(line.len());
    let (word, rest) = line.split_at(end);
    (word, rest.trim_ascii())
}

fn file_command(command: usize, args: &[u8], folder: &mut Name) -> Result<(), Error> {
    storage::with(|fs| match command {
        // write
        5 => {
            let (name, text) = split(args);
            // The byte after the text becomes the end of the line.
            fs.write(&Name::new(folder, name)?, text.len() + 1, |offset, data| {
                for (i, byte) in data.iter_mut().enumerate() {
                    *byte = *text.get(offset + i).unwrap_or(&b'\n');
                }
                Some(())
            })
        }
        // cd
        6 => {
            let name = Name::new(folder, if args.is_empty() { b"/" } else { args })?;
            if !fs.has_folder(&name)? {
                return Err(Error::NoFolder);
            }
            *folder = name;
            Ok(())
        }
        // pwd
        _ => {
            print!("/", folder.file(), "\n");
            Ok(())
        }
    })
}

/// Looks for the program in the current folder and then in /bin. None means it did not start, and why
/// has been printed.
fn start_program(line: &[u8], folder: &Name, pipes: (*mut Pipe, *mut Pipe)) -> Option<usize> {
    let (name, args) = split(line);
    let loaded = storage::with(|fs| {
        let mut path = Name::new(folder, name)?;
        let file = match fs.open(&path) {
            Err(Error::NotFound | Error::IsFolder) if !name.contains(&b'/') => {
                path = Name::new(&Name::new(folder, b"/bin")?, name)?;
                fs.open(&path)
            }
            result => result,
        }?;
        Ok(program::load(fs, file, args).map(|program| (path, program)))
    });
    match loaded {
        Ok(program) => {
            let id = program.and_then(|(path, program)| task::spawn_user(&path, folder, program, args.len(), pipes));
            if id.is_none() {
                print!(LOAD_FAILED);
            }
            return id;
        }
        Err(Error::NotFound) => print!("bilinmeyen komut: ", name, " (help yaz)\n"),
        Err(error) => print!(error.text(), "\n"),
    }
    None
}

/// Passes keys to the foreground program until all of these have ended. Returns false after Ctrl-C.
fn wait(ids: core::ops::Range<usize>) -> bool {
    let mut is_done = true;
    while ids.clone().any(task::is_alive) {
        while let Some(byte) = sbi::poll_byte() {
            if byte == CTRL_C {
                ids.clone().for_each(|id| {
                    task::kill(id);
                });
                while keyboard::pop().is_some() {}
                print!("\x1b[?1049l\ndurduruldu\n"); // also leaves the full-screen mode edit uses
                is_done = false;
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
    is_done
}

fn get_byte() -> u8 {
    loop {
        if let Some(byte) = keyboard::pop().or_else(sbi::poll_byte) {
            return byte;
        }
        task::sleep_ms(1);
    }
}

// What the arrow keys and their neighbours become. In many shells Ctrl and a letter gives the same.
const HOME: u8 = 1;
const LEFT: u8 = 2;
const DELETE: u8 = 4;
const END: u8 = 5;
const RIGHT: u8 = 6;
const DOWN: u8 = 14;
const UP: u8 = 16;

fn get_key() -> u8 {
    match get_byte() {
        // Special keys arrive as ESC, [ or O, perhaps a number, and a last character.
        0x1b => {
            if !matches!(get_byte(), b'[' | b'O') {
                return 0;
            }
            let mut number = 0;
            loop {
                return match get_byte() {
                    byte @ (b'0'..=b'9' | b';') => {
                        number = byte;
                        continue;
                    }
                    b'A' => UP,
                    b'B' => DOWN,
                    b'C' => RIGHT,
                    b'D' => LEFT,
                    b'H' => HOME,
                    b'F' => END,
                    b'~' if number == b'3' => DELETE,
                    _ => 0,
                };
            }
        }
        byte => byte,
    }
}

/// The last lines, each with a line break after it; the oldest ones make room.
struct History {
    bytes: [u8; mem::PAGE_SIZE],
    len: usize,
}

impl History {
    fn add(&mut self, line: &[u8]) {
        if line.is_empty() || line.len() >= self.bytes.len() || self.get(1) == Some(line) {
            return;
        }
        while self.len + line.len() >= self.bytes.len() {
            let oldest = self.bytes.iter().position(|&byte| byte == b'\n').map_or(self.len, |end| end + 1);
            self.bytes.copy_within(oldest..self.len, 0);
            self.len -= oldest;
        }
        self.bytes[self.len..][..line.len()].copy_from_slice(line);
        self.len += line.len() + 1;
        self.bytes[self.len - 1] = b'\n';
    }

    /// The newest line has age 1; age 0 is the empty line after it.
    fn get(&self, age: usize) -> Option<&[u8]> {
        self.bytes[..self.len].rsplit(|&byte| byte == b'\n').nth(age)
    }
}

/// Moves the cursor back over this text. Turkish letters take several bytes but one place.
// shortcut: stops at the left edge, so a line longer than the screen looks wrong while it is changed
fn go_back(text: &[u8]) {
    text.iter().filter(|&&byte| byte & 0xc0 != 0x80).for_each(|_| sbi::put_byte(0x08));
}

/// Reads one line with echo; input beyond the buffer is dropped.
fn read_line<'a>(buf: &'a mut [u8], history: &History) -> &'a [u8] {
    let (mut len, mut cursor, mut age) = (0, 0usize, 0);
    loop {
        let key = get_key();
        let is_middle = |i: usize| i < len && buf[i] & 0xc0 == 0x80;
        let mut before = cursor.saturating_sub(1);
        while is_middle(before) {
            before -= 1;
        }
        let mut after = len.min(cursor + 1);
        while is_middle(after) {
            after += 1;
        }
        match key {
            b'\r' | b'\n' => {
                print!("\n");
                return &buf[..len];
            }
            UP | DOWN => {
                let new = if key == UP { age + 1 } else { age.max(1) - 1 };
                let Some(line) = history.get(new) else { continue };
                go_back(&buf[..cursor]);
                buf[..line.len()].copy_from_slice(line);
                (len, cursor, age) = (line.len(), line.len(), new);
                print!(line, "\x1b[J");
            }
            LEFT => {
                go_back(&buf[before..cursor]);
                cursor = before;
            }
            RIGHT => {
                print!(&buf[cursor..after]);
                cursor = after;
            }
            HOME => {
                go_back(&buf[..cursor]);
                cursor = 0;
            }
            END => {
                print!(&buf[cursor..len]);
                cursor = len;
            }
            0x08 | 0x7f | DELETE => {
                let (start, end) = if key == DELETE { (cursor, after) } else { (before, cursor) };
                go_back(&buf[start..cursor]);
                buf.copy_within(end..len, start);
                len -= end - start;
                cursor = start;
                print!(&buf[cursor..len], "\x1b[J");
                go_back(&buf[cursor..len]);
            }
            _ if key >= b' ' => {
                // The bytes of one character come together.
                let size = key.leading_ones().clamp(1, 4) as usize;
                let mut character = [key; 4];
                character[1..size].fill_with(get_byte);
                if len + size <= buf.len() {
                    buf.copy_within(cursor..len, cursor + size);
                    buf[cursor..][..size].copy_from_slice(&character[..size]);
                    len += size;
                    print!(&buf[cursor..len]);
                    cursor += size;
                    go_back(&buf[cursor..len]);
                }
            }
            _ => {}
        }
    }
}
