//! Runs a command with the words of its input as arguments: xargs [-n NUMBER] COMMAND [ARGUMENT...]
#![no_std]
#![no_main]

mod sys;

use sys::alloc::{string::String, vec::Vec};
use sys::{INPUT, OUTPUT};

const USAGE: &str = "xargs [-n <kaçar kaçar>] <komut> [parametre...], örneğin: ls | xargs wc";
/// A command line holds 4 KB.
const MAX_BYTES: usize = 3500;

fn main(args: &str) {
    let mut command = sys::words(args);
    let mut most = usize::MAX;
    if command.first().is_some_and(|word| word == "-n") && command.len() > 1 {
        match command[1].parse() {
            Ok(number @ 1..) => most = number,
            _ => return eprintln!("kullanım: {USAGE}"),
        }
        command.drain(..2);
    }
    if command.is_empty() || command[0].starts_with('-') || !sys::has_input() {
        return eprintln!("kullanım: {USAGE}");
    }
    let input = String::from_utf8_lossy(sys::load("-"));
    let mut words = input.split_ascii_whitespace().peekable();
    while words.peek().is_some() {
        let mut line = command.clone();
        let mut len: usize = line.iter().map(|word| word.len() + 1).sum();
        let mut count = 0;
        while count < most
            && let Some(word) = words.next_if(|word| count == 0 || len + word.len() < MAX_BYTES)
        {
            len += word.len() + 1;
            count += 1;
            line.push(word.into());
        }
        if !run(&line) {
            return;
        }
    }
}

/// Returns whether to go on.
fn run(line: &Vec<String>) -> bool {
    match sys::spawn(line, INPUT, OUTPUT, 0) {
        Ok(id) => {
            let status = sys::wait(id);
            if status != 0 {
                sys::set_status(status);
            }
            status < 128
        }
        Err(error) => {
            sys::complain(&line[0], error);
            false
        }
    }
}
