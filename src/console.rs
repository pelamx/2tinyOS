//! Task 0. It keeps the login or the shell running, which are programs, and passes the keyboard on.

use core::ptr;

use crate::fs::{Error, Name};
use crate::{keyboard, print, program, sbi, storage, task};

const CTRL_C: u8 = 3;

pub fn run() -> ! {
    let mut shell = 0;
    loop {
        // The first time there is none yet: this task itself is number 0.
        if shell == 0 || !task::is_alive(shell) {
            task::end_sessions();
            // The shell starts right away as long as there are no users.
            let users = Name::new(&Name::ROOT, b"/etc/users");
            let name: &[u8] = match users.and_then(|users| storage::with(|fs| fs.open(&users, 0))) {
                Err(Error::NotFound) => b"/bin/sh",
                _ => b"/bin/login",
            };
            match program::start(&Name::ROOT, name, b"", [ptr::null_mut(); 4], 0) {
                Ok(id) => shell = id,
                Err(error) => {
                    print!(name, ": ", error.text(), "\n");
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
