//! Lists the running programs.
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

fn main(_: &str) {
    let accounts = accounts::all();
    for task in sys::tasks().unwrap_or_default() {
        let user = if task.user == 0 { "".into() } else { sys::alloc::format!("\t{}", accounts::name_of(&accounts, task.user)) };
        println!("{} {}\t{} ms işlemci{user}", task.id, task.name, task.cpu_ms);
    }
}
