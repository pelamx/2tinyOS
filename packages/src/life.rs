//! Conway's Game of Life on a random field: life [GENERATIONS]
// about: Yaşam Oyunu: hücreler doğar ve ölür, Ctrl-C ile durur
#![no_std]
#![no_main]

#[path = "../../user/sys.rs"]
mod sys;

use sys::alloc::string::String;

const ROWS: usize = 22;
const COLUMNS: usize = 78;

fn main(args: &str) {
    let generations = match args {
        "" => usize::MAX,
        _ => match args.parse() {
            Ok(number) => number,
            Err(_) => return eprintln!("kullanım: life [tur sayısı]"),
        },
    };
    let mut random = [[0; COLUMNS]; ROWS];
    let _ = sys::random(random.as_flattened_mut());
    let mut field = random.map(|row| row.map(|byte| byte < 64));
    print!("\x1b[2J");
    for generation in 1..=generations {
        let mut text = String::from("\x1b[H");
        for row in &field {
            text.extend(row.iter().map(|&alive| if alive { 'o' } else { ' ' }));
            text.push('\n');
        }
        let _ = sys::write(text.as_bytes());
        println!("tur {generation}");
        field = core::array::from_fn(|row| core::array::from_fn(|column| lives(&field, row, column)));
        sys::sleep_ms(100);
    }
}

/// The edges are joined, so the field has no end.
fn lives(field: &[[bool; COLUMNS]; ROWS], row: usize, column: usize) -> bool {
    let near = |i: usize, len: usize| [(i + len - 1) % len, i, (i + 1) % len];
    let alive = near(row, ROWS)
        .iter()
        .flat_map(|&r| near(column, COLUMNS).map(|c| field[r][c] as u32))
        .sum::<u32>();
    alive == 3 || (alive == 4 && field[row][column])
}
