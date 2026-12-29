//! Regular expressions for grep, sed and find. All possible matches advance together, so no pattern is
//! slow. The first match in a line wins, and the longest one that starts there.
#![allow(dead_code)]

use crate::sys::alloc::vec;
use crate::sys::alloc::vec::Vec;

#[derive(Clone)]
enum Op {
    Char(char),
    Any,
    /// Ranges, and whether the character must be outside them.
    Set(Vec<(char, char)>, bool),
    /// Jumps are relative, so parts can be moved and copied.
    Split(isize, isize),
    Jump(isize),
    /// Remembers the place: 2n is where group n starts and 2n+1 is where it ends.
    Save(usize),
    LineStart,
    LineEnd,
    /// Whether there must be a word before this place, and after it. None: a word on just one side.
    Word(Option<(bool, bool)>),
    Done,
}

const NOWHERE: usize = usize::MAX;
/// Where the whole match and up to nine groups start and end.
pub type Places = [usize; 20];

pub struct Regex {
    ops: Vec<Op>,
    ignore_case: bool,
    now: Vec<(usize, Places)>,
    next: Vec<(usize, Places)>,
    /// The last step in which each op was reached.
    seen: Vec<usize>,
    step: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Plain text
    Fixed,
    /// Groups and + ? | {} need a backslash.
    Basic,
    Extended,
}

impl Regex {
    /// None means a mistake in the pattern.
    pub fn new(pattern: &str, kind: Kind, ignore_case: bool) -> Option<Regex> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut ops = if kind == Kind::Fixed {
            chars.into_iter().map(Op::Char).collect()
        } else {
            let mut parser = Parser { chars, at: 0, is_extended: kind == Kind::Extended, groups: 0 };
            let ops = parser.choice()?;
            if parser.at < parser.chars.len() {
                return None;
            }
            ops
        };
        ops.push(Op::Done);
        let seen = vec![0; ops.len()];
        Some(Regex { ops, ignore_case, now: Vec::new(), next: Vec::new(), seen, step: 0 })
    }

    /// Accepts only whole lines.
    pub fn whole_line(&mut self) {
        self.surround(Op::LineStart, Op::LineEnd);
    }

    /// Accepts only whole words.
    pub fn whole_word(&mut self) {
        self.surround(Op::Word(None), Op::Word(None));
    }

    fn surround(&mut self, start: Op, end: Op) {
        self.ops.insert(0, start);
        self.ops.insert(self.ops.len() - 1, end);
        self.seen = vec![0; self.ops.len()];
    }

    /// Finds the first match that starts at `from` or later.
    pub fn find(&mut self, text: &[u8], from: usize) -> Option<Places> {
        let mut best: Option<Places> = None;
        let mut at = from;
        self.now.clear();
        loop {
            // The places reached now were noted in the previous round; new attempts come after them.
            if best.is_none() {
                if self.now.is_empty() {
                    self.step += 1;
                }
                let mut places = [NOWHERE; 20];
                places[0] = at;
                let mut now = core::mem::take(&mut self.now);
                self.reach(0, places, text, at, &mut now);
                self.now = now;
            }
            let next_char = char_at(text, at);
            self.step += 1;
            let now = core::mem::take(&mut self.now);
            let mut next = core::mem::take(&mut self.next);
            for &(op, mut places) in &now {
                if best.is_some_and(|best| places[0] > best[0]) {
                    continue;
                }
                if let Op::Done = self.ops[op] {
                    if best.is_none_or(|best| places[0] < best[0] || at > best[1]) {
                        places[1] = at;
                        best = Some(places);
                    }
                } else if let Some((c, len)) = next_char
                    && self.accepts(op, c)
                {
                    self.reach(op + 1, places, text, at + len, &mut next);
                }
            }
            self.now = next;
            self.next = now;
            self.next.clear();
            match next_char {
                Some((_, len)) if best.is_none() || !self.now.is_empty() => at += len,
                _ => return best,
            }
        }
    }

    fn accepts(&self, op: usize, c: char) -> bool {
        let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
        match &self.ops[op] {
            Op::Char(wanted) => *wanted == c || self.ignore_case && lower(*wanted) == lower(c),
            Op::Any => true,
            Op::Set(ranges, is_outside) => {
                let has = |c| ranges.iter().any(|&(first, last)| (first..=last).contains(&c));
                let upper = c.to_uppercase().next().unwrap_or(c);
                (has(c) || self.ignore_case && (has(lower(c)) || has(upper))) != *is_outside
            }
            _ => false,
        }
    }

    /// Notes every op that waits for a character and can be reached from this one without any.
    fn reach(&mut self, op: usize, mut places: Places, text: &[u8], at: usize, list: &mut Vec<(usize, Places)>) {
        if self.seen[op] == self.step {
            return;
        }
        self.seen[op] = self.step;
        let is_met = match self.ops[op] {
            Op::Split(first, second) => {
                self.reach(op.wrapping_add_signed(first), places, text, at, list);
                return self.reach(op.wrapping_add_signed(second), places, text, at, list);
            }
            Op::Jump(by) => return self.reach(op.wrapping_add_signed(by), places, text, at, list),
            Op::Save(place) => {
                places[place] = at;
                true
            }
            Op::LineStart => at == 0,
            Op::LineEnd => at == text.len(),
            Op::Word(wanted) => {
                let is_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte >= 0x80;
                let before = at > 0 && is_word(&text[at - 1]);
                let after = text.get(at).is_some_and(is_word);
                wanted.map_or(before != after, |wanted| wanted == (before, after))
            }
            _ => return list.push((op, places)),
        };
        if is_met {
            self.reach(op + 1, places, text, at, list);
        }
    }
}

/// The part of the text a group matched; empty if it took no part.
pub fn group<'a>(text: &'a [u8], places: &Places, number: usize) -> &'a [u8] {
    text.get(places[2 * number]..places[2 * number + 1]).unwrap_or(&[])
}

/// The character at this place and its length. A broken one counts as one byte.
fn char_at(text: &[u8], at: usize) -> Option<(char, usize)> {
    let first = *text.get(at)?;
    if first < 0x80 {
        return Some((first as char, 1));
    }
    let part = &text[at..text.len().min(at + 4)];
    let c = part.utf8_chunks().next().and_then(|chunk| chunk.valid().chars().next());
    Some(c.map_or((char::REPLACEMENT_CHARACTER, 1), |c| (c, c.len_utf8())))
}

/// The ranges of a class such as digit.
pub fn class(name: &str) -> Option<&'static [(char, char)]> {
    Some(match name {
        "digit" => &[('0', '9')],
        "lower" => &[('a', 'z')],
        "upper" => &[('A', 'Z')],
        "alpha" => &[('a', 'z'), ('A', 'Z')],
        "alnum" => &[('a', 'z'), ('A', 'Z'), ('0', '9')],
        "space" => &[(' ', ' '), ('\t', '\r')],
        "blank" => &[(' ', ' '), ('\t', '\t')],
        "punct" => &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')],
        "xdigit" => &[('0', '9'), ('a', 'f'), ('A', 'F')],
        _ => return None,
    })
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    is_extended: bool,
    groups: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let is_next = self.peek() == Some(c);
        self.at += is_next as usize;
        is_next
    }

    /// Whether an operator that basic patterns write with a backslash comes next.
    fn sees(&self, operator: char) -> bool {
        if self.is_extended {
            return self.peek() == Some(operator);
        }
        self.peek() == Some('\\') && self.chars.get(self.at + 1) == Some(&operator)
    }

    fn eat_operator(&mut self, operator: char) -> bool {
        let is_next = self.sees(operator);
        if is_next {
            self.at += if self.is_extended { 1 } else { 2 };
        }
        is_next
    }

    fn choice(&mut self) -> Option<Vec<Op>> {
        let left = self.sequence()?;
        if !self.eat_operator('|') {
            return Some(left);
        }
        let right = self.choice()?;
        let mut ops = vec![Op::Split(1, left.len() as isize + 2)];
        ops.extend(left);
        ops.push(Op::Jump(right.len() as isize + 1));
        ops.extend(right);
        Some(ops)
    }

    fn sequence(&mut self) -> Option<Vec<Op>> {
        let mut ops = Vec::new();
        let mut is_start = true;
        while self.peek().is_some() && !self.sees('|') && !(self.sees(')')) {
            let part = self.atom(is_start)?;
            is_start = false;
            ops.extend(self.repeat(part)?);
        }
        Some(ops)
    }

    fn atom(&mut self, is_start: bool) -> Option<Vec<Op>> {
        if self.eat_operator('(') {
            self.groups += 1;
            let group = self.groups;
            let inner = self.choice()?;
            if !self.eat_operator(')') {
                return None;
            }
            if group > 9 {
                return Some(inner);
            }
            let mut ops = vec![Op::Save(2 * group)];
            ops.extend(inner);
            ops.push(Op::Save(2 * group + 1));
            return Some(ops);
        }
        let c = self.next()?;
        let is_end = self.peek().is_none() || self.sees(')') || self.sees('|');
        Some(vec![match c {
            '.' => Op::Any,
            '[' => self.set()?,
            '^' if self.is_extended || is_start => Op::LineStart,
            '$' if self.is_extended || is_end => Op::LineEnd,
            '*' | '+' | '?' if self.is_extended => return None,
            '\\' => match self.next()? {
                'n' => Op::Char('\n'),
                't' => Op::Char('\t'),
                'b' => Op::Word(None),
                '<' => Op::Word(Some((false, true))),
                '>' => Op::Word(Some((true, false))),
                'd' => Op::Set(class("digit")?.into(), false),
                'D' => Op::Set(class("digit")?.into(), true),
                's' => Op::Set(class("space")?.into(), false),
                'S' => Op::Set(class("space")?.into(), true),
                c @ ('w' | 'W') => {
                    let mut ranges: Vec<_> = class("alnum")?.into();
                    ranges.extend([('_', '_'), ('\u{80}', char::MAX)]);
                    Op::Set(ranges, c == 'W')
                }
                // A group's text again is not possible with this way of searching.
                '1'..='9' => return None,
                c => Op::Char(c),
            },
            c => Op::Char(c),
        }])
    }

    /// What follows the [ of a set.
    fn set(&mut self) -> Option<Op> {
        let is_outside = self.eat('^');
        let mut ranges = Vec::new();
        loop {
            let first = self.next()?;
            match first {
                ']' if !ranges.is_empty() => return Some(Op::Set(ranges, is_outside)),
                '[' if self.eat(':') => {
                    let len = self.chars[self.at..].iter().position(|&c| c == ':')?;
                    let name: crate::sys::alloc::string::String = self.chars[self.at..self.at + len].iter().collect();
                    ranges.extend(class(&name)?);
                    self.at += len + 1;
                    if !self.eat(']') {
                        return None;
                    }
                }
                _ => {
                    let is_range = self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|&c| c != ']');
                    self.at += is_range as usize;
                    ranges.push((first, if is_range { self.next()? } else { first }));
                }
            }
        }
    }

    /// Applies the * + ? {} that follow a part.
    fn repeat(&mut self, mut part: Vec<Op>) -> Option<Vec<Op>> {
        loop {
            let (least, most) = if self.eat('*') {
                (0, None)
            } else if self.eat_operator('+') {
                (1, None)
            } else if self.eat_operator('?') {
                (0, Some(1))
            } else if self.eat_operator('{') {
                let least = self.number();
                let most = if self.eat(',') { self.number() } else { least };
                if !self.eat_operator('}') {
                    return None;
                }
                (least.unwrap_or(0), most)
            } else {
                return Some(part);
            };
            if least > 255 || most.is_some_and(|most| most > 255 || most < least) || part.len() > 10_000 {
                return None;
            }
            let len = part.len() as isize;
            let mut ops = Vec::new();
            (0..least).for_each(|_| ops.extend_from_slice(&part));
            match most {
                None => {
                    ops.push(Op::Split(1, len + 2));
                    ops.extend(part);
                    ops.push(Op::Jump(-len - 1));
                }
                Some(most) => {
                    for _ in least..most {
                        ops.push(Op::Split(1, len + 1));
                        ops.extend_from_slice(&part);
                    }
                }
            }
            part = ops;
        }
    }

    fn number(&mut self) -> Option<usize> {
        let mut number = None;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            self.at += 1;
            number = Some(number.unwrap_or(0usize).saturating_mul(10).saturating_add(digit as usize));
        }
        number
    }
}
