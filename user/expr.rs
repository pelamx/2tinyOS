//! Calculates with whole numbers: expr 2 * (3 + 4). Comparisons such as 2 < 3 give 1 or 0.
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    if args.is_empty() || args == "--help" {
        return eprintln!("kullanım: expr <işlem>, örneğin 2 * (3 + 4); işlemler: + - * / % < <= = != >= >");
    }
    // Quotes and backslashes keep the shell from taking * ( < and > for itself.
    let args = sys::words(args).join(" ");
    let mut rest = Rest(args.as_bytes());
    match (rest.comparison(), rest.peek()) {
        (Some(value), None) => {
            println!("{value}");
            // As everywhere: if expr ... takes 0 for no.
            sys::set_status((value == 0) as usize);
        }
        _ => eprintln!("hesaplanamadı"),
    }
}

/// What is still to be read. The methods return None for bad input, division by zero and overflow.
struct Rest<'a>(&'a [u8]);

impl Rest<'_> {
    /// The next byte that is not a space.
    fn peek(&mut self) -> Option<u8> {
        self.0 = self.0.trim_ascii_start();
        self.0.first().copied()
    }

    fn skip(&mut self) {
        self.0 = &self.0[1..];
    }

    fn comparison(&mut self) -> Option<i64> {
        let value = self.sum()?;
        let Some(sign @ (b'<' | b'>' | b'=' | b'!')) = self.peek() else { return Some(value) };
        self.skip();
        let has_equal = self.0.starts_with(b"=");
        if has_equal {
            self.skip();
        }
        let order = value.cmp(&self.sum()?);
        Some(match sign {
            b'=' => order.is_eq(),
            b'!' if has_equal => order.is_ne(),
            b'<' if has_equal => order.is_le(),
            b'>' if has_equal => order.is_ge(),
            b'<' => order.is_lt(),
            b'>' => order.is_gt(),
            _ => return None,
        } as i64)
    }

    fn sum(&mut self) -> Option<i64> {
        let mut value = self.product()?;
        while let Some(sign @ (b'+' | b'-')) = self.peek() {
            self.skip();
            let other = self.product()?;
            value = if sign == b'+' { value.checked_add(other)? } else { value.checked_sub(other)? };
        }
        Some(value)
    }

    fn product(&mut self) -> Option<i64> {
        let mut value = self.atom()?;
        while let Some(sign @ (b'*' | b'/' | b'%')) = self.peek() {
            self.skip();
            let other = self.atom()?;
            value = match sign {
                b'*' => value.checked_mul(other)?,
                b'/' => value.checked_div(other)?,
                _ => value.checked_rem(other)?,
            };
        }
        Some(value)
    }

    fn atom(&mut self) -> Option<i64> {
        match self.peek()? {
            b'-' => {
                self.skip();
                self.atom()?.checked_neg()
            }
            b'(' => {
                self.skip();
                let value = self.sum()?;
                (self.peek()? == b')').then(|| self.skip())?;
                Some(value)
            }
            _ => {
                let len = self.0.iter().take_while(|byte| byte.is_ascii_digit()).count();
                let (digits, rest) = self.0.split_at(len);
                self.0 = rest;
                str::from_utf8(digits).ok()?.parse().ok()
            }
        }
    }
}
