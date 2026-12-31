//! Takes the text of commands apart. Words keep their quotes and variables; the shell expands them later.

use crate::sys::alloc::{format, rc::Rc, string::String, vec::Vec};

pub enum Mistake {
    /// More text can still make it right.
    Unfinished,
    At(String),
}

type Result<T> = core::result::Result<T, Mistake>;

/// Commands joined by && and ||.
pub struct Item {
    pub pipelines: Vec<(When, Pipeline)>,
    pub in_background: bool,
    /// The same as text.
    pub source: String,
}

/// After which status of the one before a pipeline runs.
#[derive(Clone, Copy)]
pub enum When {
    Always,
    Success,
    Failure,
}

pub struct Pipeline {
    pub commands: Vec<Command>,
    pub is_negated: bool,
}

pub struct Command {
    pub kind: Kind,
    pub redirects: Vec<Redirect>,
}

pub struct Redirect {
    /// <, >, >>, 2> or 2>>; also >&2 and 2>&1, which have no name, and <<, whose name is the text itself
    pub sign: &'static str,
    pub name: String,
}

pub enum Kind {
    Simple(Vec<String>),
    Group(Vec<Item>),
    /// Conditions with their commands, and the commands after else.
    If(Vec<(Vec<Item>, Vec<Item>)>, Vec<Item>),
    While { condition: Vec<Item>, items: Vec<Item>, is_until: bool },
    /// Without words it goes through $1, $2 and so on.
    For(String, Option<Vec<String>>, Vec<Item>),
    Case(String, Vec<(Vec<String>, Vec<Item>)>),
    Function(String, Rc<Command>),
}

pub fn parse(text: &str) -> Result<Vec<Item>> {
    let text: Vec<char> = text.chars().collect();
    let tokens = split(&text)?;
    Parser { text, tokens, at: 0 }.list(&[])
}

pub fn is_name(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(|c: char| c.is_ascii_digit())
        && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

#[derive(Clone, PartialEq)]
enum What {
    Word(String),
    Sign(&'static str),
    End,
}

struct Token {
    what: What,
    start: usize,
    end: usize,
    /// Where the lines after << are.
    lines: Option<(usize, usize)>,
}

/// Longer ones first.
const SIGNS: [&str; 13] = ["&&", "||", ";;", ">>", "<<", "|", "&", ";", "(", ")", "<", ">", "\n"];

fn split(text: &[char]) -> Result<Vec<Token>> {
    let mut tokens: Vec<Token> = Vec::new();
    // Tokens whose text starts in the next line, with the line that ends it and whether tabs go away.
    let mut waiting: Vec<(usize, String, bool)> = Vec::new();
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        if matches!(c, ' ' | '\t' | '\r') {
            i += 1;
        } else if c == '\\' && text.get(i + 1) == Some(&'\n') {
            i += 2;
        } else if c == '#' {
            i += text[i..].iter().take_while(|c| **c != '\n').count();
        } else if let Some(sign) = SIGNS.into_iter().find(|sign| starts_with(&text[i..], sign)) {
            let mut end = i + sign.len();
            if sign == "<<" {
                let has_tabs = text.get(end) == Some(&'-');
                end += has_tabs as usize;
                end += text[end..].iter().take_while(|c| matches!(c, ' ' | '\t')).count();
                let stop = word_end(text, end).ok_or(Mistake::Unfinished)?;
                if stop == end {
                    return Err(Mistake::At(sign.into()));
                }
                tokens.push(Token { what: What::Sign(sign), start: i, end, lines: None });
                waiting.push((tokens.len(), text[end..stop].iter().collect(), has_tabs));
                tokens.push(Token { what: What::Word(String::new()), start: end, end: stop, lines: None });
                i = stop;
                continue;
            }
            let (mut sign, mut start) = (sign, i);
            if sign.starts_with('>') {
                // A number right before it says what to redirect: 1 is the output and 2 are messages.
                let number = tokens.pop_if(|last| {
                    last.end == i && matches!(&last.what, What::Word(word) if word.bytes().all(|byte| byte.is_ascii_digit()))
                });
                start = number.map_or(i, |token| token.start);
                // The same place as the other one.
                if text.get(end) == Some(&'&') {
                    end = word_end(text, end + 1).ok_or(Mistake::Unfinished)?;
                }
                let whole: String = text[start..end].iter().collect();
                sign = match whole.as_str() {
                    ">" | "1>" => ">",
                    ">>" | "1>>" => ">>",
                    "2>" => "2>",
                    "2>>" => "2>>",
                    ">&2" | "1>&2" => ">&2",
                    "2>&1" => "2>&1",
                    _ => return Err(Mistake::At(whole)),
                };
            }
            tokens.push(Token { what: What::Sign(sign), start, end, lines: None });
            i = end;
            if sign == "\n" {
                for (at, mark, has_tabs) in waiting.drain(..) {
                    let start = i;
                    let lines = lines_until(text, &mut i, &mark, has_tabs)?;
                    tokens[at].what = What::Word(lines);
                    tokens[at].lines = Some((start, i));
                }
            }
        } else {
            let end = word_end(text, i).ok_or(Mistake::Unfinished)?;
            tokens.push(Token { what: What::Word(text[i..end].iter().collect()), start: i, end, lines: None });
            i = end;
        }
    }
    if !waiting.is_empty() {
        return Err(Mistake::Unfinished);
    }
    tokens.push(Token { what: What::End, start: text.len(), end: text.len(), lines: None });
    Ok(tokens)
}

/// Reads the lines after << up to the mark, and goes past it. The result is one word in quotes, which the
/// shell expands like any other.
fn lines_until(text: &[char], i: &mut usize, mark: &str, has_tabs: bool) -> Result<String> {
    // Any quotes in the mark mean that the text stays as it is.
    let end: String = mark.chars().filter(|c| !matches!(c, '\'' | '"' | '\\')).collect();
    let mut lines: Vec<char> = Vec::new();
    loop {
        if *i >= text.len() {
            return Err(Mistake::Unfinished);
        }
        let len = text[*i..].iter().take_while(|c| **c != '\n').count();
        let mut line = &text[*i..*i + len];
        *i = (*i + len + 1).min(text.len());
        while has_tabs && let Some(rest) = line.strip_prefix(&['\t']) {
            line = rest;
        }
        if line.iter().copied().eq(end.chars()) {
            break;
        }
        lines.extend(line);
        lines.push('\n');
    }
    if end != mark {
        return Ok(format!("'{}'", lines.iter().collect::<String>().replace('\'', "'\\''")));
    }
    let mut word = String::from('"');
    let mut at = 0;
    while let Some(&c) = lines.get(at) {
        let next = if matches!(c, '$' | '`') { skip(&lines, at).ok_or(Mistake::At("<<".into()))? } else { at + 1 };
        match c {
            '"' => word.push_str("\\\""),
            // Before a quote, it is a character like any other here.
            '\\' if lines.get(at + 1) == Some(&'"') => word.push_str("\\\\"),
            '\\' => {
                word.push(c);
                word.extend(lines.get(at + 1));
                at += 2;
                continue;
            }
            _ => word.extend(&lines[at..next]),
        }
        at = next;
    }
    word.push('"');
    Ok(word)
}

fn starts_with(text: &[char], sign: &str) -> bool {
    sign.chars().enumerate().all(|(i, c)| text.get(i) == Some(&c))
}

/// None if a quote or parenthesis is still open.
fn word_end(text: &[char], mut i: usize) -> Option<usize> {
    while let Some(&c) = text.get(i) {
        if matches!(c, ' ' | '\t' | '\r' | '\n' | '|' | '&' | ';' | '(' | ')' | '<' | '>') {
            break;
        }
        i = skip(text, i)?;
    }
    Some(i)
}

/// Goes past one character, or past everything that quotes or a $ hold together.
fn skip(text: &[char], i: usize) -> Option<usize> {
    let after = |c: char| Some(i + 2 + text[i + 1..].iter().position(|&other| other == c)?);
    match text[i] {
        '\\' => (i + 1 < text.len()).then_some(i + 2),
        '\'' => after('\''),
        '`' => after('`'),
        '$' if text.get(i + 1) == Some(&'(') => Some(i + 1 + closing(&text[i + 1..])?),
        '$' if text.get(i + 1) == Some(&'{') => after('}'),
        '"' => {
            let mut i = i + 1;
            while *text.get(i)? != '"' {
                // In here, a ' is a character like any other.
                i = if text[i] == '\'' { i + 1 } else { skip(text, i)? };
            }
            Some(i + 1)
        }
        _ => Some(i + 1),
    }
}

/// The length of a part in parentheses; the text starts with the first one.
pub fn closing(text: &[char]) -> Option<usize> {
    let mut depth = 0;
    let mut i = 0;
    loop {
        match text.get(i)? {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(i + 1),
            ')' => depth -= 1,
            _ => {
                i = skip(text, i)?;
                continue;
            }
        }
        i += 1;
    }
}

struct Parser {
    text: Vec<char>,
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn what(&self) -> &What {
        &self.tokens[self.at].what
    }

    /// Goes past the token if it is this sign or word.
    fn take(&mut self, wanted: &str) -> bool {
        let found = self.is(wanted);
        self.at += found as usize;
        found
    }

    fn is(&self, wanted: &str) -> bool {
        match self.what() {
            What::Word(word) => word == wanted,
            What::Sign(sign) => *sign == wanted,
            What::End => false,
        }
    }

    fn mistake(&self) -> Mistake {
        match self.what() {
            What::Word(word) => Mistake::At(word.clone()),
            What::Sign("\n") => Mistake::At("satır sonu".into()),
            What::Sign(sign) => Mistake::At((*sign).into()),
            What::End => Mistake::Unfinished,
        }
    }

    fn need(&mut self, wanted: &str) -> Result<()> {
        if self.take(wanted) { Ok(()) } else { Err(self.mistake()) }
    }

    fn word(&mut self) -> Result<String> {
        let What::Word(word) = self.what() else { return Err(self.mistake()) };
        let word = word.clone();
        self.at += 1;
        Ok(word)
    }

    fn name(&mut self) -> Result<String> {
        let mistake = self.mistake();
        self.word().and_then(|word| if is_name(&word) { Ok(word) } else { Err(mistake) })
    }

    fn skip_lines(&mut self) {
        while self.take("\n") {}
    }

    /// Reads commands up to one of the words in `ends`, or up to the end of the text if there are none.
    fn list(&mut self, ends: &[&str]) -> Result<Vec<Item>> {
        let mut items = Vec::new();
        loop {
            self.skip_lines();
            if ends.iter().any(|end| self.is(end)) {
                return Ok(items);
            }
            if *self.what() == What::End {
                return if ends.is_empty() { Ok(items) } else { Err(Mistake::Unfinished) };
            }
            let mut item = self.item()?;
            item.in_background = self.take("&");
            items.push(item);
            let is_separated = items.last().is_some_and(|item| item.in_background) || self.take(";") || self.is("\n");
            let is_end = *self.what() == What::End || ends.iter().any(|end| self.is(end) && matches!(*end, ";;" | ")"));
            if !is_separated && !is_end {
                return Err(self.mistake());
            }
        }
    }

    fn item(&mut self) -> Result<Item> {
        let start = self.tokens[self.at].start;
        let mut pipelines = Vec::new();
        let mut when = When::Always;
        loop {
            pipelines.push((when, self.pipeline()?));
            when = if self.take("&&") {
                When::Success
            } else if self.take("||") {
                When::Failure
            } else {
                break;
            };
            self.skip_lines();
        }
        let end = self.tokens[self.at - 1].end;
        let mut source: String = self.text[start..end].iter().collect();
        // Lines after << may come later than the end of the command.
        for (from, to) in self.tokens[..self.at].iter().filter_map(|token| token.lines) {
            if from >= end {
                source.push('\n');
                source.extend(&self.text[from..to]);
            }
        }
        Ok(Item { pipelines, in_background: false, source })
    }

    fn pipeline(&mut self) -> Result<Pipeline> {
        let is_negated = self.take("!");
        let mut commands = Vec::from([self.command()?]);
        while self.take("|") {
            self.skip_lines();
            commands.push(self.command()?);
        }
        Ok(Pipeline { commands, is_negated })
    }

    fn command(&mut self) -> Result<Command> {
        let mut redirects = Vec::new();
        let first = match self.what() {
            What::Word(word) => word.clone(),
            _ => String::new(),
        };
        if matches!(first.as_str(), "then" | "elif" | "else" | "fi" | "do" | "done" | "esac" | "}") {
            return Err(self.mistake());
        }
        let is_compound = matches!(first.as_str(), "if" | "while" | "until" | "for" | "case" | "{");
        let kind = if is_compound {
            self.at += 1;
            self.compound(&first)?
        } else {
            let mut words: Vec<String> = Vec::new();
            loop {
                if self.redirect(&mut redirects)? {
                    continue;
                }
                if words.len() == 1 && is_name(&words[0]) && self.take("(") {
                    self.need(")")?;
                    self.skip_lines();
                    let body = Rc::new(self.command()?);
                    return Ok(Command { kind: Kind::Function(words.remove(0), body), redirects });
                }
                match self.what() {
                    What::Word(word) => words.push(word.clone()),
                    _ => break,
                }
                self.at += 1;
            }
            if words.is_empty() && redirects.is_empty() {
                return Err(self.mistake());
            }
            Kind::Simple(words)
        };
        while is_compound && self.redirect(&mut redirects)? {}
        Ok(Command { kind, redirects })
    }

    /// Returns whether there was one.
    fn redirect(&mut self, redirects: &mut Vec<Redirect>) -> Result<bool> {
        let Some(sign) = ["<", ">", ">>", "2>", "2>>", ">&2", "2>&1", "<<"].into_iter().find(|sign| self.is(sign)) else { return Ok(false) };
        // A word like "<" in quotes keeps its quotes, so this is the sign.
        self.at += 1;
        if sign.contains('&') {
            redirects.push(Redirect { sign, name: String::new() });
            return Ok(true);
        }
        // A line that ends here is wrong, not unfinished.
        if *self.what() == What::End {
            return Err(Mistake::At(sign.into()));
        }
        redirects.push(Redirect { sign, name: self.word()? });
        Ok(true)
    }

    /// The word that starts it has been read.
    fn compound(&mut self, first: &str) -> Result<Kind> {
        Ok(match first {
            "if" => {
                let mut branches = Vec::new();
                loop {
                    let condition = self.list(&["then"])?;
                    self.need("then")?;
                    branches.push((condition, self.list(&["elif", "else", "fi"])?));
                    if !self.take("elif") {
                        break;
                    }
                }
                let other = if self.take("else") { self.list(&["fi"])? } else { Vec::new() };
                self.need("fi")?;
                Kind::If(branches, other)
            }
            "while" | "until" => {
                let condition = self.list(&["do"])?;
                Kind::While { condition, items: self.loop_items()?, is_until: first == "until" }
            }
            "for" => {
                let name = self.name()?;
                self.skip_lines();
                let words = if self.take("in") {
                    let mut words = Vec::new();
                    while let What::Word(word) = self.what() {
                        words.push(word.clone());
                        self.at += 1;
                    }
                    Some(words)
                } else {
                    None
                };
                self.take(";");
                self.skip_lines();
                Kind::For(name, words, self.loop_items()?)
            }
            "case" => {
                let word = self.word()?;
                self.skip_lines();
                self.need("in")?;
                let mut branches = Vec::new();
                loop {
                    self.skip_lines();
                    if self.take("esac") {
                        break;
                    }
                    self.take("(");
                    let mut patterns = Vec::from([self.word()?]);
                    while self.take("|") {
                        patterns.push(self.word()?);
                    }
                    self.need(")")?;
                    branches.push((patterns, self.list(&[";;", "esac"])?));
                    self.take(";;");
                }
                Kind::Case(word, branches)
            }
            _ => {
                let items = self.list(&["}"])?;
                self.need("}")?;
                Kind::Group(items)
            }
        })
    }

    fn loop_items(&mut self) -> Result<Vec<Item>> {
        self.need("do")?;
        let items = self.list(&["done"])?;
        self.need("done")?;
        Ok(items)
    }
}
