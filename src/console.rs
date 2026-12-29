//! Task 0. It keeps the shell running, which is a program, and passes the keyboard on.

use core::ptr;

use crate::fs::Name;
use crate::{keyboard, print, program, sbi, task};

const CTRL_C: u8 = 3;

pub fn run() -> ! {
    let mut shell = 0;
    loop {
        // The first time there is none yet: this task itself is number 0.
        if shell == 0 || !task::is_alive(shell) {
            match program::start(&Name::ROOT, b"/bin/sh", b"", [ptr::null_mut(); 2], 0) {
                Ok(id) => shell = id,
                Err(error) => {
                    print!("/bin/sh: ", error.text(), "\n");
                    sbi::shutdown()
                }
            }
            task::set_shell(shell);
        }
        #[cfg(feature = "selftest")]
        crate::selftest::run();
        while let Some(byte) = sbi::poll_byte() {
            // Without a program in the foreground, the shell gets Ctrl-C like any other key.
            if byte == CTRL_C && task::interrupt() {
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
}
