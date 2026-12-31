//! The shell: sh, sh SCRIPT [ARGUMENT...] or sh -c COMMANDS. Its language is the usual one of Unix shells.
#![no_std]
#![no_main]

mod accounts;
mod editor;
mod parser;
mod sha256;
mod sys;

use editor::Editor;
use parser::{Command, Item, Kind, Mistake, Pipeline, Redirect, When};
use sys::alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec, vec::Vec};
use sys::fs::Error;
use sys::{INPUT, INTERRUPTED, OUTPUT};

/// How much a program may be ahead of the one that reads its output.
const PIPE_SIZE: usize = 64 << 10;
/// Functions that call themselves too deep would use up the memory.
const MAX_DEPTH: usize = 200;

pub const BUILTINS: [&str; 17] = [
    ".", ":", "[", "break", "cd", "continue", "exit", "false", "pwd", "read", "return", "set", "shift", "test", "true",
    "unset", "write",
];

/// Why the commands after this one do not run.
#[derive(Clone, Copy, PartialEq)]
enum Jump {
    /// Out of this many loops.
    Break(usize),
    Continue(usize),
    Return,
    Exit,
    /// After Ctrl-C.
    Stop,
}

/// Where a command reads and writes: ends of pipes.
#[derive(Clone, Copy)]
struct Io {
    input: usize,
    output: usize,
}

/// A character, and whether quotes took away its special meaning.
type Char = (char, bool);

struct Shell {
    variables: BTreeMap<String, String>,
    functions: BTreeMap<String, Rc<Command>>,
    /// $0, $1 and so on.
    args: Vec<String>,
    status: usize,
    jump: Option<Jump>,
    is_interactive: bool,
    depth: usize,
    /// After set -e.
    stops_on_error: bool,
    /// How many conditions the command is in; there, a failure is an answer and not an error.
    conditions: usize,
    /// Whether $(...) ran, whose status then counts for an assignment.
    has_result: bool,
}

fn main(args: &str) {
    let mut words = sys::words(args);
    let mut shell = Shell {
        variables: BTreeMap::new(),
        functions: BTreeMap::new(),
        args: vec!["sh".into()],
        status: 0,
        jump: None,
        is_interactive: false,
        depth: 0,
        stops_on_error: false,
        conditions: 0,
        has_result: false,
    };
    // A shell that started this one gives it variables this way: X=5 sh SCRIPT.
    while words.first().is_some_and(|word| is_assignment(word)) {
        shell.assign(&words.remove(0));
    }
    let own = sys::users().0;
    if let Some(account) = accounts::all().into_iter().find(|account| account.id == own) {
        shell.variables.extend([("USER".into(), account.name), ("HOME".into(), account.home)]);
    }
    let text = match words.first().map(String::as_str) {
        None if !sys::has_input() => {
            shell.is_interactive = true;
            shell.talk();
            return sys::set_status(shell.status);
        }
        None => sys::read("-").map(Vec::from),
        Some("-c") if words.len() > 1 => {
            let text = words.remove(1);
            if words.len() > 1 {
                shell.args = words.split_off(1);
            }
            Ok(text.into_bytes())
        }
        Some("-c" | "--help") => return eprintln!("kullanım: sh [betik [parametre...]] | sh -c <komutlar>"),
        Some(name) => {
            let text = sys::read_vec(name);
            shell.args = words.clone();
            text
        }
    };
    match text {
        Ok(text) => shell.run_text(&text),
        Err(error) => {
            sys::complain(&shell.args[0], error);
            shell.status = 127;
        }
    }
    sys::set_status(shell.status);
}

impl Shell {
    /// Reads commands from the keyboard.
    fn talk(&mut self) {
        sys::start_session();
        let mut editor = Editor::default();
        let user = self.variable("USER").filter(|_| sys::users().0 != 0).map_or(String::new(), |user| user + " ");
        while self.jump != Some(Jump::Exit) {
            self.jump = None;
            let prompt = format!("{user}{}> ", &sys::folder()[1..]);
            let Some(mut text) = editor.read_line(&prompt) else { continue };
            // Its text may contain anything, also | and >.
            let line = text.trim();
            if line == "write" || line.starts_with("write ") {
                let (name, text) = line[5..].trim_start().split_once(' ').unwrap_or((line[5..].trim(), ""));
                self.status = self.write(name, text.trim());
                continue;
            }
            // An open quote, if or loop goes on in the next line.
            let commands = loop {
                match parser::parse(&text) {
                    Err(Mistake::Unfinished) => match editor.read_line("... ") {
                        Some(more) => text = format!("{text}\n{more}"),
                        None => break None,
                    },
                    Err(Mistake::At(what)) => {
                        eprintln!("{what} yanlış yerde");
                        self.status = 2;
                        break None;
                    }
                    Ok(commands) => break Some(commands),
                }
            };
            if let Some(commands) = commands {
                self.run(&commands, Io { input: INPUT, output: OUTPUT });
            }
        }
    }

    fn run_text(&mut self, text: &[u8]) {
        let Ok(text) = str::from_utf8(text) else {
            eprintln!("{}: metin değil", self.args[0]);
            self.status = 126;
            return;
        };
        match parser::parse(text) {
            Ok(commands) => self.run(&commands, Io { input: INPUT, output: OUTPUT }),
            Err(mistake) => {
                match mistake {
                    Mistake::Unfinished => eprintln!("{}: sonu eksik", self.args[0]),
                    Mistake::At(what) => eprintln!("{}: {what} yanlış yerde", self.args[0]),
                }
                self.status = 2;
            }
        }
    }

    fn run(&mut self, items: &[Item], io: Io) {
        for item in items {
            for (i, (when, pipeline)) in item.pipelines.iter().enumerate() {
                let is_due = match when {
                    When::Always => true,
                    When::Success => self.status == 0,
                    When::Failure => self.status != 0,
                };
                if is_due {
                    if item.in_background {
                        self.start_in_background(item, io);
                        break;
                    }
                    // Before && and || and after ! it is a condition.
                    let is_condition = i + 1 < item.pipelines.len() || pipeline.is_negated;
                    self.conditions += is_condition as usize;
                    self.run_pipeline(pipeline, io);
                    self.conditions -= is_condition as usize;
                    // The commands inside an if or a loop have been looked at already.
                    let is_simple = pipeline.commands.len() > 1 || matches!(pipeline.commands[0].kind, Kind::Simple(_));
                    // At the keyboard, a mistake must not end the session.
                    if self.stops_on_error
                        && !self.is_interactive
                        && self.conditions == 0
                        && !is_condition
                        && is_simple
                        && self.status != 0
                        && self.jump.is_none()
                    {
                        self.jump = Some(Jump::Exit);
                    }
                }
                if self.jump.is_some() {
                    return;
                }
            }
        }
    }

    /// Runs the condition of an if or a loop.
    fn run_condition(&mut self, items: &[Item], io: Io) {
        self.conditions += 1;
        self.run(items, io);
        self.conditions -= 1;
    }

    /// A shell of its own runs the commands; it gets a copy of the variables.
    fn start_in_background(&mut self, item: &Item, io: Io) {
        let mut text = String::new();
        for (name, value) in &self.variables {
            text += &format!("{name}={}\n", quoted(value));
        }
        if self.stops_on_error {
            text += "set -e\n";
        }
        // A single program needs no shell around it.
        let single = match item.pipelines.as_slice() {
            [(_, pipeline)] if !pipeline.is_negated => match pipeline.commands.as_slice() {
                [Command { kind: Kind::Simple(words), redirects }] if redirects.is_empty() => self.expand_all(words),
                _ => None,
            },
            _ => None,
        };
        let words = match single {
            Some(words) if !words.is_empty() && !self.is_own(&words[0]) && !is_assignment(&words[0]) => words,
            _ => {
                let mut words: Vec<String> = ["sh".into(), "-c".into(), text + &item.source].into();
                words.extend(self.args.iter().cloned());
                words
            }
        };
        match self.spawn(&[], &words, io, 0) {
            Some(id) => {
                self.status = 0;
                if self.is_interactive {
                    println!("görev {id} başladı");
                }
            }
            None => self.status = 127,
        }
    }

    fn run_pipeline(&mut self, pipeline: &Pipeline, io: Io) {
        // Programs that are running, the first one's number, and files to write at the end.
        let mut ids = Vec::new();
        let mut job = 0;
        let mut files = Vec::new();
        let mut input = io.input;
        let mut uses_last = false;
        let last = pipeline.commands.len() - 1;
        for (i, command) in pipeline.commands.iter().enumerate() {
            let mut assignments = Vec::new();
            self.has_result = false;
            let words = match &command.kind {
                Kind::Simple(words) => match self.expand_all(words) {
                    Some(mut expanded) => {
                        // Before a command, they are only for that command.
                        let count = words.iter().take_while(|word| is_assignment(word)).count();
                        if expanded.len() > count {
                            assignments.extend(expanded.drain(..count));
                        }
                        expanded
                    }
                    None => {
                        self.status = 1;
                        break;
                    }
                },
                _ => Vec::new(),
            };
            let is_program = !words.is_empty() && !self.is_own(&words[0]) && !is_assignment(&words[0]);
            // shortcut: what the shell does itself is finished before the reader starts, so an endless loop
            // before a | never shows anything; run that part with sh -c when someone needs it
            let next = if i == last { None } else { self.pipe(if is_program { PIPE_SIZE } else { 0 }) };
            if i != last && next.is_none() {
                break;
            }
            let output = next.map_or(io.output, |(_, writer)| writer);
            let mut is_running = false;
            let mut own = Io { input, output };
            // Ends of pipes to close when the command has them.
            let mut open = Vec::new();
            let messages = sys::messages();
            if i > 0 {
                open.push(input);
            }
            open.extend(next.map(|(_, writer)| writer));
            if self.redirect(&command.redirects, &mut own, &mut open, &mut files) {
                if is_program {
                    match self.spawn(&assignments, &words, own, job) {
                        Some(id) => {
                            job = if job == 0 { id } else { job };
                            ids.push(id);
                            is_running = true;
                            sys::set_foreground(id);
                        }
                        None => self.status = 127,
                    }
                } else {
                    let old: Vec<_> = assignments.iter().filter_map(|word| self.assign(word)).collect();
                    self.run_command(command, words, own);
                    for (name, value) in old.into_iter().rev() {
                        match value {
                            Some(value) => self.variables.insert(name, value),
                            None => self.variables.remove(&name),
                        };
                    }
                    // As in other shells, a part of a pipe cannot end what is around it.
                    if last > 0 && self.jump != Some(Jump::Stop) {
                        self.jump = None;
                    }
                }
            } else {
                self.status = 1;
            }
            sys::set_messages(messages);
            open.into_iter().for_each(sys::close);
            input = next.map_or(INPUT, |(reader, _)| reader);
            if i == last && is_running {
                uses_last = true;
            }
        }
        if input != io.input && input != INPUT {
            sys::close(input);
        }
        // The last program's status counts, unless the shell did that part itself.
        let statuses: Vec<usize> = ids.iter().map(|&id| sys::wait(id)).collect();
        if let Some(&status) = statuses.last().filter(|_| uses_last) {
            self.status = status;
        }
        if !ids.is_empty() {
            sys::set_foreground(0);
        }
        let was_stopped = statuses.contains(&INTERRUPTED);
        if was_stopped {
            self.status = INTERRUPTED;
            self.jump = Some(Jump::Stop);
        }
        for (reader, name, is_messages) in files {
            // Half a result must not replace a good file, but messages matter most when something went wrong.
            if (is_messages || statuses.iter().all(|&status| status < 128))
                && !name.is_empty()
                && let Err(error) = sys::save(reader, &name)
            {
                sys::complain(&name, error);
                self.status = 1;
            }
            sys::close(reader);
        }
        if pipeline.is_negated && !was_stopped {
            self.status = (self.status == 0) as usize;
        }
    }

    fn pipe(&mut self, limit: usize) -> Option<(usize, usize)> {
        let pipe = sys::make_pipe(limit);
        if let Err(error) = pipe {
            eprintln!("boru açılamadı: {}", error.text());
            self.status = 1;
        }
        pipe.ok()
    }

    /// Returns whether everything could be opened; if not, it has said why. The caller sets back where
    /// messages go.
    fn redirect(
        &mut self,
        redirects: &[Redirect],
        io: &mut Io,
        open: &mut Vec<usize>,
        files: &mut Vec<(usize, String, bool)>,
    ) -> bool {
        for redirect in redirects {
            match redirect.sign {
                "2>&1" => {
                    sys::set_messages(io.output);
                    continue;
                }
                ">&2" => {
                    io.output = sys::messages();
                    continue;
                }
                "<<" => {
                    let Some(text) = self.expand_text(&redirect.name) else { return false };
                    let Some((reader, writer)) = self.pipe(0) else { return false };
                    let _ = sys::write_to(writer, text.as_bytes());
                    sys::close(writer);
                    open.push(reader);
                    io.input = reader;
                    continue;
                }
                _ => {}
            }
            let Some(names) = self.expand(&redirect.name) else { return false };
            let [name] = names.as_slice() else {
                eprintln!("{}: tek bir dosya adı olmalı", redirect.name);
                return false;
            };
            let Some((reader, writer)) = self.pipe(0) else { return false };
            let result = if matches!(redirect.sign, ">" | "2>") || name == "/dev/null" { Ok(()) } else { sys::fill(writer, name) };
            let is_new = redirect.sign.ends_with(">>") && result == Err(Error::NotFound);
            if let Err(error) = result
                && !is_new
            {
                sys::complain(name, error);
                sys::close(reader);
                sys::close(writer);
                return false;
            }
            if redirect.sign == "<" {
                sys::close(writer);
                open.push(reader);
                io.input = reader;
            } else {
                open.push(writer);
                let is_messages = redirect.sign.starts_with('2');
                if is_messages {
                    sys::set_messages(writer);
                } else {
                    io.output = writer;
                }
                let file = if name == "/dev/null" {
                    // The writer must not notice, so the other end stays until the command has ended.
                    // shortcut: the text waits in memory until then; needs a real /dev/null for endless output
                    String::new()
                } else {
                    name.clone()
                };
                files.push((reader, file, is_messages));
            }
        }
        true
    }

    fn is_own(&self, name: &str) -> bool {
        BUILTINS.contains(&name) || self.functions.contains_key(name)
    }

    /// Starts a program or a script; None after a message. Only shells have variables to assign to.
    fn spawn(&mut self, assignments: &[String], words: &[String], io: Io, job: usize) -> Option<usize> {
        let mut result = if matches!(words[0].as_str(), "sh" | "/bin/sh") {
            sys::spawn(&[&words[..1], assignments, &words[1..]].concat(), io.input, io.output, job)
        } else {
            sys::spawn(words, io.input, io.output, job)
        };
        if result == Err(Error::NotProgram) && sys::read_vec(&words[0]).is_ok_and(|text| str::from_utf8(&text).is_ok()) {
            let words = [&["sh".into()], assignments, words].concat();
            result = sys::spawn(&words, io.input, io.output, job);
        }
        match result {
            Ok(id) => return Some(id),
            Err(Error::Denied) if sys::is_readable(&words[0]) => {
                eprintln!("{}: çalıştırma izni yok, vermek için: chmod +x {}", words[0], words[0])
            }
            Err(Error::NotFound) => eprintln!("bilinmeyen komut: {} (help yaz)", words[0]),
            Err(error) => sys::complain(&words[0], error),
        }
        None
    }

    /// Runs everything that is not a program.
    fn run_command(&mut self, command: &Command, words: Vec<String>, io: Io) {
        if self.depth == MAX_DEPTH {
            eprintln!("iç içe çok fazla komut var");
            (self.status, self.jump) = (1, Some(Jump::Stop));
            return;
        }
        self.depth += 1;
        match &command.kind {
            Kind::Simple(_) => self.run_own(words, io),
            Kind::Group(items) => self.run(items, io),
            Kind::If(branches, other) => {
                let mut rest = branches.iter();
                loop {
                    let Some((condition, items)) = rest.next() else {
                        self.status = 0;
                        self.run(other, io);
                        break;
                    };
                    self.run_condition(condition, io);
                    if self.jump.is_some() {
                        break;
                    }
                    if self.status == 0 {
                        self.run(items, io);
                        break;
                    }
                }
            }
            Kind::While { condition, items, is_until } => {
                let mut status = 0;
                loop {
                    self.run_condition(condition, io);
                    if self.jump.is_some() || (self.status == 0) == *is_until {
                        break;
                    }
                    self.run(items, io);
                    status = self.status;
                    if self.leaves_loop() {
                        break;
                    }
                }
                if self.jump.is_none() {
                    self.status = status;
                }
            }
            Kind::For(name, words, items) => {
                let values = match words {
                    Some(words) => self.expand_list(words),
                    None => Some(self.args[1..].to_vec()),
                };
                self.status = values.is_none() as usize;
                for value in values.unwrap_or_default() {
                    self.variables.insert(name.clone(), value);
                    self.run(items, io);
                    if self.leaves_loop() {
                        break;
                    }
                }
            }
            Kind::Case(word, branches) => {
                let value: Vec<char> = self.expand_text(word).unwrap_or_default().chars().collect();
                self.status = 0;
                'found: for (patterns, items) in branches {
                    for pattern in patterns {
                        let Some(pattern) = self.expand_fields(pattern, false) else { continue };
                        if fits(&pattern.concat(), &value) {
                            self.run(items, io);
                            break 'found;
                        }
                    }
                }
            }
            Kind::Function(name, body) => {
                self.functions.insert(name.clone(), body.clone());
                self.status = 0;
            }
        }
        self.depth -= 1;
    }

    /// Whether the loop that just ran its commands must end; also after Ctrl-C.
    fn leaves_loop(&mut self) -> bool {
        // Nothing else looks at the keyboard while the shell is busy.
        if self.is_interactive && self.jump.is_none() && sys::was_pressed(editor::CTRL_C) {
            println!("durduruldu");
            (self.status, self.jump) = (INTERRUPTED, Some(Jump::Stop));
        }
        match self.jump {
            None => false,
            Some(Jump::Break(count)) => {
                self.jump = (count > 1).then(|| Jump::Break(count - 1));
                true
            }
            Some(Jump::Continue(count)) => {
                self.jump = (count > 1).then(|| Jump::Continue(count - 1));
                count > 1
            }
            Some(_) => true,
        }
    }

    /// Runs assignments, functions and the shell's own commands.
    fn run_own(&mut self, words: Vec<String>, io: Io) {
        // Without a command, only the status of a $(...) stays.
        if !self.has_result && words.first().is_none_or(|word| is_assignment(word)) {
            self.status = 0;
        }
        let Some(name) = words.first() else { return };
        if is_assignment(name) {
            for word in &words {
                if self.assign(word).is_none() {
                    eprintln!("{word}: atamadan sonra komut yazılamaz, ayrı satıra yaz");
                    self.status = 1;
                    return;
                }
            }
            return;
        }
        if let Some(body) = self.functions.get(name).cloned() {
            let mut args = words;
            args[0] = self.args[0].clone();
            let old = core::mem::replace(&mut self.args, args);
            self.run_command(&body, Vec::new(), io);
            self.args = old;
            if self.jump == Some(Jump::Return) {
                self.jump = None;
            }
            return;
        }
        let args = &words[1..];
        let first = args.first().map(String::as_str);
        let number = first.and_then(|word| word.parse::<usize>().ok());
        self.status = match name.as_str() {
            "cd" => {
                let home = self.variable("HOME").unwrap_or("/".into());
                let folder = first.unwrap_or(&home);
                match sys::change_folder(folder) {
                    Ok(()) => 0,
                    Err(error) => {
                        sys::complain(folder, error);
                        1
                    }
                }
            }
            "pwd" => print(io, &format!("{}\n", sys::folder())),
            "write" => self.write(first.unwrap_or(""), &args.get(1..).unwrap_or(&[]).join(" ")),
            "true" | ":" => 0,
            "false" => 1,
            "break" => {
                self.jump = Some(Jump::Break(number.unwrap_or(1).max(1)));
                0
            }
            "continue" => {
                self.jump = Some(Jump::Continue(number.unwrap_or(1).max(1)));
                0
            }
            "return" | "exit" => {
                self.jump = Some(if name == "exit" { Jump::Exit } else { Jump::Return });
                number.unwrap_or(self.status)
            }
            "shift" => {
                let count = number.unwrap_or(1);
                let is_possible = count < self.args.len();
                if is_possible {
                    self.args.drain(1..=count);
                }
                !is_possible as usize
            }
            "set" if args.is_empty() => {
                let text: String =
                    self.variables.iter().map(|(name, value)| format!("{name}={}\n", quoted(value))).collect();
                print(io, &text)
            }
            "set" => {
                let mut args = args;
                while let Some(sign @ ("-e" | "+e")) = args.first().map(String::as_str) {
                    self.stops_on_error = sign == "-e";
                    args = &args[1..];
                }
                match args.first().map(String::as_str) {
                    None => 0,
                    Some(word) if word != "--" && word.starts_with(['-', '+']) => {
                        eprintln!("set {word}: yalnızca set -e ve set +e var");
                        2
                    }
                    Some(word) => {
                        let args = args[(word == "--") as usize..].to_vec();
                        self.args.truncate(1);
                        self.args.extend(args);
                        0
                    }
                }
            }
            "unset" => {
                for name in args {
                    self.variables.remove(name);
                    self.functions.remove(name);
                }
                0
            }
            "read" => self.read(args, io.input),
            "." => match sys::read_vec(first.unwrap_or("")) {
                Ok(text) => {
                    self.run_text(&text);
                    self.status
                }
                Err(error) => {
                    sys::complain(first.unwrap_or("."), error);
                    1
                }
            },
            // test and [
            _ => {
                let args = match args {
                    [args @ .., end] if name == "[" && end == "]" => Some(args),
                    _ if name == "[" => None,
                    _ => Some(args),
                };
                match args.and_then(test) {
                    Some(is_true) => !is_true as usize,
                    None => {
                        eprintln!("{name}: koşul anlaşılmadı");
                        2
                    }
                }
            }
        };
    }

    /// Returns the variable's name and its old value; None if the word is no assignment.
    fn assign(&mut self, word: &str) -> Option<(String, Option<String>)> {
        let (name, value) = word.split_once('=').filter(|(name, _)| parser::is_name(name))?;
        Some((name.into(), self.variables.insert(name.into(), value.into())))
    }

    fn write(&self, name: &str, text: &str) -> usize {
        match sys::write_file(name, format!("{text}\n").as_bytes()) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{}", error.text());
                1
            }
        }
    }

    /// Reads a line into variables; the last one gets the rest of the line.
    fn read(&mut self, names: &[String], input: usize) -> usize {
        let mut line = Vec::new();
        let mut is_complete = false;
        if input != INPUT || sys::has_input() {
            let mut byte = [0];
            while !is_complete && sys::read_from(input, &mut byte) == Ok(1) {
                is_complete = byte == [b'\n'];
                if !is_complete {
                    line.push(byte[0]);
                }
            }
        } else if let Some(text) = Editor::default().read_line("") {
            (line, is_complete) = (text.into_bytes(), true);
        } else {
            self.jump = Some(Jump::Stop);
        }
        let line = String::from_utf8_lossy(&line);
        let mut rest = line.trim_matches([' ', '\t']);
        let names = names.iter().filter(|name| *name != "-r").collect::<Vec<_>>();
        for (i, name) in names.iter().enumerate() {
            let (value, after) = if i + 1 == names.len() {
                (rest, "")
            } else {
                rest.split_once([' ', '\t']).unwrap_or((rest, ""))
            };
            self.variables.insert((*name).clone(), value.into());
            rest = after.trim_start_matches([' ', '\t']);
        }
        !is_complete as usize
    }

    /// The words of a simple command.
    fn expand_all(&mut self, words: &[String]) -> Option<Vec<String>> {
        // Values of assignments stay in one piece.
        let count = words.iter().take_while(|word| is_assignment(word)).count();
        let mut result = Vec::new();
        for word in &words[..count] {
            result.push(self.expand_text(word)?);
        }
        result.extend(self.expand_list(&words[count..])?);
        Some(result)
    }

    fn expand_list(&mut self, words: &[String]) -> Option<Vec<String>> {
        let mut result = Vec::new();
        for word in words {
            result.extend(self.expand(word)?);
        }
        Some(result)
    }

    /// Fills in variables, takes away quotes and looks for files that fit * ? and [...].
    fn expand(&mut self, word: &str) -> Option<Vec<String>> {
        let fields = self.expand_fields(word, true)?;
        Some(fields.into_iter().flat_map(find_files).collect())
    }

    /// Like expand, but always one word and without files.
    fn expand_text(&mut self, word: &str) -> Option<String> {
        Some(self.expand_fields(word, false)?.concat().into_iter().map(|(c, _)| c).collect())
    }

    /// None after a message about something that cannot be expanded.
    fn expand_fields(&mut self, word: &str, splits: bool) -> Option<Vec<Vec<Char>>> {
        let text: Vec<char> = word.chars().collect();
        let mut fields = Vec::new();
        let mut field: Option<Vec<Char>> = None;
        let mut in_quotes = false;
        let mut i = 0;
        if text.first() == Some(&'~') && matches!(text.get(1), None | Some('/')) {
            let home = self.variable("HOME").unwrap_or_default();
            field = Some(home.trim_end_matches('/').chars().map(|c| (c, true)).collect());
            // The root's own name is only a slash.
            if home == "/" && text.len() == 1 {
                field = Some(vec![('/', true)]);
            }
            i = 1;
        }
        while i < text.len() {
            let c = text[i];
            i += 1;
            match c {
                '\'' if !in_quotes => {
                    let field = field.get_or_insert_default();
                    while let Some(&c) = text.get(i).filter(|c| **c != '\'') {
                        field.push((c, true));
                        i += 1;
                    }
                    i += 1;
                }
                '"' => {
                    in_quotes = !in_quotes;
                    // "$@" without arguments is nothing, but "" is an empty word.
                    if in_quotes && !(text[i..].starts_with(&['$', '@', '"']) && self.args.len() == 1) {
                        field.get_or_insert_default();
                    }
                }
                '\\' => {
                    let next = text.get(i).copied();
                    let is_special = !in_quotes || next.is_some_and(|c| "$`\"\\\n".contains(c));
                    if !is_special {
                        field.get_or_insert_default().push((c, true));
                    } else {
                        i += 1;
                        // At the end of a line it joins this line with the next.
                        if next != Some('\n') {
                            field.get_or_insert_default().extend(next.map(|c| (c, true)));
                        }
                    }
                }
                '`' => {
                    let len = text[i..].iter().position(|&c| c == '`')?;
                    let command: String = text[i..i + len].iter().collect();
                    i += len + 1;
                    let value = self.output_of(&command)?;
                    self.add(value, in_quotes, splits, &mut fields, &mut field);
                }
                '$' => {
                    let rest = &text[i..];
                    if rest.starts_with(&['@']) || rest.starts_with(&['*']) {
                        i += 1;
                        let args = self.args[1..].to_vec();
                        if in_quotes && (!splits || rest[0] == '*') {
                            self.add(args.join(" "), true, splits, &mut fields, &mut field);
                            continue;
                        }
                        for (n, arg) in args.into_iter().enumerate() {
                            if n > 0 && splits {
                                fields.extend(field.take());
                            }
                            if in_quotes {
                                field.get_or_insert_default();
                            }
                            self.add(arg, in_quotes, splits, &mut fields, &mut field);
                        }
                        continue;
                    }
                    let (len, value) = self.value(rest)?;
                    i += len;
                    self.add(value, in_quotes, splits, &mut fields, &mut field);
                }
                _ => field.get_or_insert_default().push((c, in_quotes)),
            }
        }
        fields.extend(field);
        Some(fields)
    }

    /// Adds a value to the word; outside of quotes its spaces make new words.
    fn add(&self, value: String, quoted: bool, splits: bool, fields: &mut Vec<Vec<Char>>, field: &mut Option<Vec<Char>>) {
        for c in value.chars() {
            if splits && !quoted && matches!(c, ' ' | '\t' | '\n') {
                fields.extend(field.take());
            } else {
                field.get_or_insert_default().push((c, quoted));
            }
        }
    }

    /// The value of what comes after a $, and how long that is.
    fn value(&mut self, text: &[char]) -> Option<(usize, String)> {
        let take = |from: usize, to: usize| text[from..to].iter().collect::<String>();
        Some(match text.first() {
            Some('(') => {
                let len = parser::closing(text)?;
                if text.get(1) == Some(&'(') && text[len - 2] == ')' {
                    (len, self.calculate(&take(2, len - 2))?)
                } else {
                    (len, self.output_of(&take(1, len - 1))?)
                }
            }
            Some('{') => {
                let len = text.iter().position(|&c| c == '}')? + 1;
                let inside = take(1, len - 1);
                let value = if let Some(name) = inside.strip_prefix('#').filter(|name| !name.is_empty()) {
                    format!("{}", self.variable(name).unwrap_or_default().chars().count())
                } else if let Some((name, other)) = inside.split_once(":-") {
                    match self.variable(name).filter(|value| !value.is_empty()) {
                        Some(value) => value,
                        None => self.expand_text(other)?,
                    }
                } else if !inside.is_empty() && inside.chars().all(|c| c.is_alphanumeric() || "_#?@*".contains(c)) {
                    self.variable(&inside).unwrap_or_default()
                } else {
                    eprintln!("${{{inside}}}: anlaşılmadı");
                    return None;
                };
                (len, value)
            }
            Some(c) if c.is_ascii_digit() || matches!(c, '#' | '?') => {
                (1, self.variable(&take(0, 1)).unwrap_or_default())
            }
            _ => {
                let len = text.iter().take_while(|c| c.is_alphanumeric() || **c == '_').count();
                (len, if len == 0 { "$".into() } else { self.variable(&take(0, len)).unwrap_or_default() })
            }
        })
    }

    fn variable(&self, name: &str) -> Option<String> {
        match name {
            "#" => Some(format!("{}", self.args.len() - 1)),
            "?" => Some(format!("{}", self.status)),
            "@" | "*" => Some(self.args[1..].join(" ")),
            _ => match name.parse::<usize>() {
                Ok(number) => self.args.get(number).cloned(),
                Err(_) => self.variables.get(name).cloned(),
            },
        }
    }

    /// $((...)); the program expr knows how to calculate.
    fn calculate(&mut self, text: &str) -> Option<String> {
        let text = self.expand_text(text)?;
        let mut line = String::from("expr ");
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if !c.is_alphabetic() && c != '_' {
                line.push(c);
                // Numbers may contain letters no more than names start with digits.
                while c.is_ascii_digit() && let Some(digit) = chars.next_if(char::is_ascii_digit) {
                    line.push(digit);
                }
                continue;
            }
            let mut name = String::from(c);
            while let Some(c) = chars.next_if(|c| c.is_alphanumeric() || *c == '_') {
                name.push(c);
            }
            let value = self.variable(&name).filter(|value| !value.is_empty()).unwrap_or("0".into());
            // Without the parentheses, 5 - x with x = -3 would be 5 - -3.
            line += &format!("({value})");
        }
        let words = [String::from("expr"), line[5..].into()];
        let value = self.collect(|shell, io| {
            if let Some(id) = shell.spawn(&[], &words, io, 0) {
                sys::wait(id);
            }
        })?;
        (!value.is_empty()).then_some(value)
    }

    fn output_of(&mut self, commands: &str) -> Option<String> {
        let Ok(commands) = parser::parse(commands) else {
            eprintln!("$({commands}): anlaşılmadı");
            return None;
        };
        // As in other shells, what happens inside changes nothing outside.
        let (variables, functions, args) = (self.variables.clone(), self.functions.clone(), self.args.clone());
        let (folder, stops_on_error) = (sys::folder(), self.stops_on_error);
        self.status = 0;
        let result = self.collect(|shell, io| shell.run(&commands, io));
        (self.variables, self.functions, self.args) = (variables, functions, args);
        self.stops_on_error = stops_on_error;
        self.has_result = true;
        let _ = sys::change_folder(&folder);
        if self.jump != Some(Jump::Stop) {
            self.jump = None;
        }
        result
    }

    /// What the commands print, without line breaks at the end.
    fn collect(&mut self, run: impl FnOnce(&mut Shell, Io)) -> Option<String> {
        let (reader, writer) = self.pipe(0)?;
        run(self, Io { input: INPUT, output: writer });
        sys::close(writer);
        let mut text = Vec::new();
        let mut part = [0; 1024];
        while let Ok(len @ 1..) = sys::read_from(reader, &mut part) {
            text.extend_from_slice(&part[..len]);
        }
        sys::close(reader);
        Some(String::from_utf8_lossy(&text).trim_end_matches('\n').into())
    }
}

/// Returns the status.
fn print(io: Io, text: &str) -> usize {
    sys::write_to(io.output, text.as_bytes()).is_err() as usize
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| parser::is_name(name))
}

/// Text that the shell reads as this one word.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The conditions of test; None means a mistake.
fn test(args: &[String]) -> Option<bool> {
    // -a and -o join conditions; -o goes last.
    for sign in ["-o", "-a"] {
        if args.len() > 3
            && let Some(at) = args.iter().position(|arg| arg == sign)
        {
            let (left, right) = (test(&args[..at])?, test(&args[at + 1..])?);
            return Some(if sign == "-o" { left || right } else { left && right });
        }
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match args.as_slice() {
        [] => false,
        [word] => !word.is_empty(),
        ["!", ..] => !test(&args[1..].iter().map(|&arg| arg.into()).collect::<Vec<_>>())?,
        ["-n", word] => !word.is_empty(),
        ["-z", word] => word.is_empty(),
        ["-e", name] => sys::exists(name),
        ["-d", name] => sys::is_folder(name),
        ["-f", name] => sys::exists(name) && !sys::is_folder(name),
        [sign @ ("-r" | "-w" | "-x"), name] => {
            let wanted = match *sign {
                "-r" => sys::fs::READ,
                "-w" => sys::fs::WRITE,
                _ => sys::fs::ENTER,
            };
            sys::entry(name).is_some_and(|entry| entry.rights.allow(sys::users().0, wanted))
        }
        ["-s", name] => sys::read_file(name, &mut []) == Err(Error::TooBig),
        [a, "=" | "==", b] => a == b,
        [a, "!=", b] => a != b,
        [a, sign, b] => {
            let (a, b) = (a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?);
            match *sign {
                "-eq" => a == b,
                "-ne" => a != b,
                "-lt" => a < b,
                "-le" => a <= b,
                "-gt" => a > b,
                "-ge" => a >= b,
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// The files whose names fit the pattern, or the pattern itself if there are none.
fn find_files(pattern: Vec<Char>) -> Vec<String> {
    let literal: String = pattern.iter().map(|&(c, _)| c).collect();
    let is_special = |part: &[Char]| part.iter().any(|&(c, quoted)| !quoted && matches!(c, '*' | '?' | '['));
    if !is_special(&pattern) {
        return vec![literal];
    }
    let parts: Vec<&[Char]> = pattern.split(|&(c, _)| c == '/').collect();
    // The folder before the first special part; every list has everything below it.
    let fixed = parts.iter().take_while(|part| !is_special(part)).count();
    let mut start: String = parts[..fixed].iter().map(|part| part.iter().map(|&(c, _)| c).collect::<String>() + "/").collect();
    if start.is_empty() && literal.starts_with('/') {
        start.push('/');
    }
    let wants_folder = parts.last().is_some_and(|part| part.is_empty());
    let parts = &parts[fixed..parts.len() - wants_folder as usize];
    let mut found = Vec::new();
    for entry in sys::list(if start.is_empty() { "." } else { &start }).unwrap_or_default() {
        let name = entry.name.trim_end_matches('/');
        let fits_all = name.split('/').count() == parts.len()
            && (!wants_folder || entry.name.ends_with('/'))
            && name.split('/').zip(parts).all(|(name, part)| {
                let is_hidden = name.starts_with('.') && part.first().is_none_or(|&(c, _)| c != '.');
                !is_hidden && fits(part, &name.chars().collect::<Vec<_>>())
            });
        if fits_all {
            found.push(format!("{start}{name}{}", if wants_folder { "/" } else { "" }));
        }
    }
    found.sort();
    if found.is_empty() { vec![literal] } else { found }
}

/// Whether the whole text fits a pattern with * ? and [...].
fn fits(pattern: &[Char], text: &[char]) -> bool {
    // Where to go on when something after the last * does not fit.
    let mut retry = None;
    let (mut p, mut t) = (0, 0);
    loop {
        let step = match pattern.get(p) {
            Some(('*', false)) => {
                retry = Some((p, t));
                p += 1;
                continue;
            }
            Some(('?', false)) if t < text.len() => Some(1),
            Some(('[', false)) if t < text.len() => match in_class(&pattern[p + 1..], text[t]) {
                Some((len, true)) => Some(1 + len),
                Some(_) => None,
                None => (text[t] == '[').then_some(1),
            },
            Some((c, _)) => (text.get(t) == Some(c)).then_some(1),
            None if t == text.len() => return true,
            None => None,
        };
        match (step, retry) {
            (Some(len), _) => {
                p += len;
                t += 1;
            }
            (None, Some((star, from))) if from < text.len() => {
                retry = Some((star, from + 1));
                (p, t) = (star + 1, from + 1);
            }
            _ => return false,
        }
    }
}

/// Reads a class like a-z] and returns its length and whether it has the character; None if it never ends.
fn in_class(pattern: &[Char], wanted: char) -> Option<(usize, bool)> {
    let is_negated = matches!(pattern.first()?, ('!' | '^', false));
    let start = is_negated as usize;
    let len = pattern.iter().skip(start + 1).position(|&(c, quoted)| c == ']' && !quoted)? + start + 1;
    let class = &pattern[start..len];
    let mut has = false;
    let mut i = 0;
    while i < class.len() {
        if i + 2 < class.len() && class[i + 1] == ('-', false) {
            has |= (class[i].0..=class[i + 2].0).contains(&wanted);
            i += 3;
        } else {
            has |= class[i].0 == wanted;
            i += 1;
        }
    }
    Some((len + 1, has != is_negated))
}
