//! Lists the running programs.
#![no_std]
#![no_main]

mod sys;

fn main(_: &str) {
    for task in sys::tasks().unwrap_or_default() {
        println!("{} {}\t{} ms işlemci", task.id, task.name, task.cpu_ms);
    }
}
