//! Edits lines: sed [-nEi] SCRIPT FILE..., for example sed s/old/new/g FILE
#![no_std]
#![no_main]

mod sys;

mod regex;

use regex::{Kind, Regex, group};
use sys::alloc::string::String;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

const USAGE: &str = "sed [-n yalnızca p yazar] [-E genişletilmiş desen] [-i dosyayı değiştirir] <komutlar> <ad>...
  komutlar: s/desen/yeni/[g][i][p][n]  d  p  q  =  a<yazı>  i<yazı>  c<yazı>, aralarında ; olur
  önüne satır gelebilir: 3d  2,5d  $d  /desen/d  /baş/,/son/d  3!d";

enum Address {
    Line(usize),
    Last,
    Match(Regex),
}

enum Action {
    Replace { regex: Regex, new: Vec<char>, number: usize, all: bool, print: bool },
    Delete,
    Print,
    Quit,
    Number,
    Before(String),
    After(String),
    Instead(String),
}

struct Command {
    from: Option<Address>,
    to: Option<Address>,
    is_inverted: bool,
    /// The range has started and not ended yet.
    is_inside: bool,
    action: Action,
}

fn main(args: &str) {
    let mut options = Options::new(args, "nEie:", 1, USAGE);
    let script = match options.value('e') {
        Some(script) => script.into(),
        None => options.names.remove(0),
    };
    if options.names.is_empty() {
        if !sys::has_input() || options.has('i') {
            options.fail();
        }
        options.names.push("-".into());
    }
    let kind = if options.has('E') { Kind::Extended } else { Kind::Basic };
    let chars: Vec<char> = script.chars().collect();
    let Some(mut commands) = (Script { chars: &chars, kind }).commands() else {
        eprintln!("komut hatalı: {script}");
        options.fail()
    };

    let is_silent = options.has('n');
    if !options.has('i') {
        return stream(&mut commands, &options.names, is_silent);
    }
    for (name, data) in options.files() {
        commands.iter_mut().for_each(|command| command.is_inside = false);
        let mut result = Vec::new();
        let mut lines = sys::lines(data).enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            // After q the rest is dropped, as in other seds.
            if !run(&mut commands, line, i + 1, lines.peek().is_none(), is_silent, &mut result) {
                break;
            }
        }
        if let Err(error) = sys::write_file(name, &result) {
            sys::complain(name, error);
        }
    }
}

/// Prints the result for the files, which count as one.
fn stream(commands: &mut [Command], names: &[String], is_silent: bool) {
    // Only the next line tells whether one is the last, so with a $ everything comes one line later.
    let waits = commands.iter().any(|command| {
        [&command.from, &command.to].into_iter().any(|address| matches!(address, Some(Address::Last)))
    });
    let mut out = Out::default();
    let mut waiting: Option<Vec<u8>> = None;
    let mut number = 0;
    let mut goes_on = true;
    let mut edit = |out: &mut Out, line: &[u8], is_last: bool| {
        number += 1;
        let mut result = Vec::new();
        let goes_on = run(commands, line, number, is_last, is_silent, &mut result);
        out.put(&result);
        goes_on
    };
    for name in names {
        sys::each_line(name, &mut out, |out, line| {
            goes_on = if !waits {
                edit(out, line, false)
            } else {
                waiting.replace(line.into()).is_none_or(|line| edit(out, &line, false))
            };
            goes_on
        });
        if !goes_on {
            return;
        }
    }
    if let Some(line) = waiting {
        edit(&mut out, &line, true);
    }
}

/// Runs the commands for one line; returns whether to go on with the next.
fn run(
    commands: &mut [Command],
    line: &[u8],
    number: usize,
    is_last: bool,
    is_silent: bool,
    out: &mut Vec<u8>,
) -> bool {
    let mut put = |line: &[u8]| {
        out.extend_from_slice(line);
        out.push(b'\n');
    };
    let mut line = Vec::from(line);
    let mut after = Vec::new();
    let (mut is_deleted, mut is_quitting) = (false, false);
    for command in commands.iter_mut() {
        if command.applies(&line, number, is_last) == command.is_inverted {
            continue;
        }
        let ends_range = command.is_inverted || !command.is_inside;
        match &mut command.action {
            Action::Replace { regex, new, number, all, print } => {
                if let Some(changed) = replace(&line, regex, new, *number, *all) {
                    line = changed;
                    if *print {
                        put(&line);
                    }
                }
            }
            Action::Delete => is_deleted = true,
            Action::Print => put(&line),
            Action::Quit => is_quitting = true,
            Action::Number => put(sys::alloc::format!("{number}").as_bytes()),
            Action::Before(text) => put(text.as_bytes()),
            Action::After(text) => after.push(text.clone()),
            Action::Instead(text) => {
                if ends_range {
                    put(text.as_bytes());
                }
                is_deleted = true;
            }
        }
        if is_deleted || is_quitting {
            break;
        }
    }
    if !is_deleted && !is_silent {
        put(&line);
    }
    after.iter().for_each(|text| put(text.as_bytes()));
    !is_quitting
}

impl Command {
    /// Whether the line is one of those the command is for, before a ! is looked at.
    fn applies(&mut self, line: &[u8], number: usize, is_last: bool) -> bool {
        let fits = |address: &mut Address| match address {
            Address::Line(wanted) => *wanted == number,
            Address::Last => is_last,
            Address::Match(regex) => regex.find(line, 0).is_some(),
        };
        let Some(from) = &mut self.from else { return true };
        let Some(to) = &mut self.to else { return fits(from) };
        if self.is_inside {
            self.is_inside = match to {
                Address::Line(last) => *last > number,
                to => !fits(to),
            };
            return true;
        }
        if !fits(from) {
            return false;
        }
        self.is_inside = match to {
            Address::Line(last) => *last > number,
            Address::Last => !is_last,
            Address::Match(_) => true,
        };
        true
    }
}

/// Replaces match `number` and, if `all` is set, those after it. None means there was none.
fn replace(line: &[u8], regex: &mut Regex, new: &[char], number: usize, all: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // Everything before `done` is in out.
    let (mut at, mut done, mut count) = (0, 0, 0);
    let mut is_changed = false;
    while at <= line.len()
        && let Some(places) = regex.find(line, at)
    {
        let (start, end) = (places[0], places[1]);
        // An empty match right after another one does not count.
        let counts = end > start || start > done || done == 0;
        count += counts as usize;
        if counts && (count == number || all && count > number) {
            out.extend_from_slice(&line[done..start]);
            let mut chars = new.iter();
            while let Some(&c) = chars.next() {
                match c {
                    '&' => out.extend_from_slice(group(line, &places, 0)),
                    '\\' => match chars.next() {
                        Some('n') => out.push(b'\n'),
                        Some('t') => out.push(b'\t'),
                        Some(c) => match c.to_digit(10) {
                            Some(number) => out.extend_from_slice(group(line, &places, number as usize)),
                            None => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                        },
                        None => {}
                    },
                    _ => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                }
            }
            done = end;
            is_changed = true;
            if !all {
                break;
            }
        }
        at = if end > start { end } else { end + 1 };
    }
    out.extend_from_slice(&line[done..]);
    is_changed.then_some(out)
}

/// The rest of the commands. The methods return None for mistakes.
struct Script<'a> {
    chars: &'a [char],
    kind: Kind,
}

impl Script<'_> {
    fn next(&mut self) -> Option<char> {
        let (&first, rest) = self.chars.split_first()?;
        self.chars = rest;
        Some(first)
    }

    fn eat(&mut self, c: char) -> bool {
        let is_next = self.chars.first() == Some(&c);
        if is_next {
            self.chars = &self.chars[1..];
        }
        is_next
    }

    fn skip(&mut self, chars: &[char]) {
        while self.chars.first().is_some_and(|c| chars.contains(c)) {
            self.chars = &self.chars[1..];
        }
    }

    fn number(&mut self) -> Option<usize> {
        let len = self.chars.iter().take_while(|c| c.is_ascii_digit()).count();
        let (digits, rest) = self.chars.split_at(len);
        let number = digits.iter().collect::<String>().parse().ok()?;
        self.chars = rest;
        Some(number)
    }

    /// Everything up to the separator. A backslash before the separator is dropped.
    fn until(&mut self, separator: char) -> Option<Vec<char>> {
        let mut text = Vec::new();
        let mut in_set = false;
        loop {
            match self.next()? {
                c if c == separator && !in_set => return Some(text),
                '\\' => {
                    let c = self.next()?;
                    if c != separator {
                        text.push('\\');
                    }
                    text.push(c);
                }
                c => {
                    in_set = c == '[' && self.chars.contains(&']') && separator != '[' || in_set && c != ']';
                    text.push(c);
                }
            }
        }
    }

    fn regex(&mut self, separator: char, ignore_case: bool) -> Option<Regex> {
        let pattern: String = self.until(separator)?.iter().collect();
        Regex::new(&pattern, self.kind, ignore_case)
    }

    fn address(&mut self) -> Option<Option<Address>> {
        Some(match self.chars.first() {
            Some('0'..='9') => Some(Address::Line(self.number()?)),
            Some('$') => {
                self.next();
                Some(Address::Last)
            }
            Some('/') => {
                self.next();
                Some(Address::Match(self.regex('/', false)?))
            }
            _ => None,
        })
    }

    fn commands(&mut self) -> Option<Vec<Command>> {
        let mut commands = Vec::new();
        loop {
            self.skip(&[' ', ';', '\n']);
            if self.chars.is_empty() {
                return Some(commands);
            }
            let from = self.address()?;
            let to = if from.is_some() && self.eat(',') { Some(self.address()??) } else { None };
            self.skip(&[' ']);
            let is_inverted = self.eat('!');
            let action = match self.next()? {
                's' => self.replacement()?,
                'd' => Action::Delete,
                'p' => Action::Print,
                'q' => Action::Quit,
                '=' => Action::Number,
                c @ ('a' | 'i' | 'c') => {
                    // The text goes on to the end of the script.
                    self.skip(&[' ', '\\']);
                    let text = core::mem::take(&mut self.chars).iter().collect();
                    match c {
                        'a' => Action::After(text),
                        'i' => Action::Before(text),
                        _ => Action::Instead(text),
                    }
                }
                _ => return None,
            };
            self.skip(&[' ']);
            if !matches!(self.chars.first(), None | Some(';' | '\n')) {
                return None;
            }
            commands.push(Command { from, to, is_inverted, is_inside: false, action });
        }
    }

    /// What follows the s.
    fn replacement(&mut self) -> Option<Action> {
        let separator = self.next()?;
        let pattern: String = self.until(separator)?.iter().collect();
        let mut new = Vec::new();
        loop {
            match self.next()? {
                c if c == separator => break,
                '\\' => {
                    let c = self.next()?;
                    if c != separator || c == '&' {
                        new.push('\\');
                    }
                    new.push(c);
                }
                c => new.push(c),
            }
        }
        let (mut all, mut print, mut ignore_case, mut number) = (false, false, false, 1);
        loop {
            match self.chars.first() {
                Some('g') => all = true,
                Some('p') => print = true,
                Some('i' | 'I') => ignore_case = true,
                Some('1'..='9') => {
                    number = self.number()?;
                    continue;
                }
                _ => break,
            }
            self.next();
        }
        let regex = Regex::new(&pattern, self.kind, ignore_case)?;
        Some(Action::Replace { regex, new, number, all, print })
    }
}
