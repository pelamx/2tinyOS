//! Shows folders as a tree: tree [-ad] [-L DEPTH] [FOLDER...]
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let mut options = Options::new(args, "adL:", 0, "tree [-a gizliler de] [-d yalnızca klasörler] [-L <derinlik>] [klasör...]");
    if options.names.is_empty() {
        options.names.push(".".into());
    }
    let depth = options.number('L').unwrap_or(usize::MAX);
    let mut out = Out::default();
    for folder in &options.names {
        let entries = match sys::list(folder) {
            Ok(entries) => entries,
            Err(error) => {
                sys::complain(folder, error);
                continue;
            }
        };
        let names: Vec<&str> = entries
            .iter()
            .map(|entry| entry.name.as_str())
            .filter(|name| options.has('a') || !name.split('/').any(|part| part.starts_with('.')))
            .filter(|name| !options.has('d') || name.ends_with('/'))
            .filter(|name| name.trim_end_matches('/').split('/').count() <= depth)
            .collect();
        out.line(folder.as_bytes());
        for (i, name) in names.iter().enumerate() {
            let path = name.trim_end_matches('/');
            // For each folder on the way: does something else follow in it?
            let ends = path.match_indices('/').map(|(end, _)| end).chain([path.len()]);
            for end in ends {
                let start = path[..end].rfind('/').map_or(0, |slash| slash + 1);
                let own = &path[..end];
                let has_next = names[i + 1..].iter().any(|other| {
                    let is_inside = other.strip_prefix(own).is_some_and(|rest| rest.starts_with('/'));
                    other.starts_with(&path[..start]) && !is_inside
                });
                out.put(match (end == path.len(), has_next) {
                    (true, true) => "├── ",
                    (true, false) => "└── ",
                    (false, true) => "│   ",
                    (false, false) => "    ",
                }.as_bytes());
            }
            out.line(sys::split_path(name).1.as_bytes());
        }
        let folders = names.iter().filter(|name| name.ends_with('/')).count();
        let _ = writeln!(out, "\n{folders} klasör, {} dosya", names.len() - folders);
    }
}
