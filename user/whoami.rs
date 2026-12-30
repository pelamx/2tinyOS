//! Prints the name of the user.
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;


fn main(_: &str) {
    println!("{}", accounts::name_of(&accounts::all(), sys::users().0));
}
