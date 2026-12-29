//! Creates folders: mkdir [-pv] NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::fs::Error;

fn main(args: &str) {
    let options = Options::new(args, "pv", 1, "mkdir [-p üst klasörleri de] [-v yazar] <klasör>...");
    for name in &options.names {
        let name = if name.len() > 1 { name.trim_end_matches('/') } else { name };
        let has_parents = options.has('p');
        let ends = name.match_indices('/').map(|(end, _)| end).filter(|&end| has_parents && end > 0);
        for part in ends.chain([name.len()]).map(|end| &name[..end]) {
            match sys::make_folder(part) {
                Ok(()) if options.has('v') => println!("oluştu: {part}"),
                Ok(()) => {}
                Err(Error::IsFolder) if has_parents => {}
                Err(Error::IsFolder) => eprintln!("{name}: klasör zaten var"),
                Err(error) => {
                    sys::complain(part, error);
                    break;
                }
            }
        }
    }
}
