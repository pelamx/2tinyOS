#![no_std]
#![no_main]

mod sys;

fn main(_args: &str) {
    println!("merhaba, ben bir kullanıcı programıyım");
    for i in 1..=3 {
        sys::sleep_ms(500);
        println!("sayıyorum: {i}");
    }
}
