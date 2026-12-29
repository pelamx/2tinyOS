//! The game 2048: equal tiles that meet become one.
// about: 2048 oyunu: ok tuşlarıyla aynı sayıları birleştir
#![no_std]
#![no_main]

#[path = "../../user/sys.rs"]
mod sys;

const SIZE: usize = 4;

type Board = [[u32; SIZE]; SIZE];

fn main(_args: &str) {
    let mut board = Board::default();
    let mut score = 0;
    add_tile(&mut board);
    add_tile(&mut board);
    loop {
        draw(&board, score);
        // Turning the board a few times makes every direction a move to the left.
        if (0..4).all(|turns| moved(board, turns).0 == board) {
            return println!("Oyun bitti.");
        }
        let turns = loop {
            match sys::read_key() {
                None | Some(b'q') => return,
                Some(b'a' | b'D') => break 0,
                Some(b's' | b'B') => break 1,
                Some(b'd' | b'C') => break 2,
                Some(b'w' | b'A') => break 3,
                // An arrow key sends ESC [ and one of the capital letters.
                Some(_) => {}
            }
        };
        let (new, points) = moved(board, turns);
        if new != board {
            board = new;
            score += points;
            add_tile(&mut board);
        }
    }
}

fn turn(board: Board) -> Board {
    core::array::from_fn(|row| core::array::from_fn(|column| board[SIZE - 1 - column][row]))
}

/// The board after a move, and the points for it.
fn moved(mut board: Board, turns: usize) -> (Board, u32) {
    (0..turns).for_each(|_| board = turn(board));
    let mut points = 0;
    for row in &mut board {
        let mut new = [0; SIZE];
        let mut len = 0;
        let mut can_join = false;
        for &tile in row.iter().filter(|&&tile| tile != 0) {
            if can_join && new[len - 1] == tile {
                new[len - 1] *= 2;
                points += tile * 2;
                can_join = false;
            } else {
                new[len] = tile;
                len += 1;
                can_join = true;
            }
        }
        *row = new;
    }
    (turns..4).for_each(|_| board = turn(board));
    (board, points)
}

fn add_tile(board: &mut Board) {
    let mut random = [0; 2];
    let _ = sys::random(&mut random);
    let free = board.iter().flatten().filter(|&&tile| tile == 0).count();
    let mut places = board.iter_mut().flatten().filter(|tile| **tile == 0);
    if let Some(place) = places.nth(random[0] as usize % free.max(1)) {
        *place = if random[1] < 26 { 4 } else { 2 };
    }
}

fn draw(board: &Board, score: u32) {
    print!("\x1b[2J\x1b[H2048   puan: {score}\n\n");
    for row in board {
        for tile in row {
            if *tile == 0 { print!("     .") } else { print!("{tile:6}") }
        }
        print!("\n\n");
    }
    println!("oklar ya da w a s d: kaydır   q: çık");
}
