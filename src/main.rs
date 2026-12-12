//! Command line compatible with d2p.exe:
//!
//! ```text
//! d2p e [-v] [-b MB] [-toc X.toc] [in [out]]
//! d2p d [-p0|-p1] [in [out]]
//! ```
//! `in`/`out` omitted or `-` mean stdin/stdout. The progress line of `d` and the diagnostics of
//! `-v` are not reproduced; the summary line of `e` is.

use std::io::{Read, Write};
use std::process::ExitCode;

const USAGE: &str = "D2P - The Darkness II Evolution Engine precompressor\n  d2p e [-v] [-b MB] [-toc X.toc] [in [out]]   unpack LZF blocks\n      -v: diagnostics; -b: superblock size in MB, default 32;\n      -toc: exact layout from the package's .toc (one .cache per run; \"d\" needs no toc)\n  d2p d [-p0|-p1] [in [out]]      rebuild the original; progress line on stderr when it is a console\n      (-p1 always, -p0 never; percent only when the input is a file, not a pipe)\n  in/out omitted or \"-\" = stdin/stdout, so  d2p e < in > out  works too\n";

/// atoi as the MSVC CRT does it: leading blanks, optional sign, digits.
fn atoi(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, d) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    for c in d.bytes() {
        if !c.is_ascii_digit() {
            break;
        }
        v = v.saturating_mul(10).saturating_add(i64::from(c - b'0'));
    }
    if neg {
        -v
    } else {
        v
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut pos: Vec<String> = Vec::new();
    let mut toc: Option<String> = None;
    let mut mb: usize = 32;
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with('-') && a.len() > 1 {
            match a.as_str() {
                "-v" | "-p0" | "-p1" => {}
                "-b" if i + 1 < args.len() => {
                    i += 1;
                    mb = atoi(&args[i]).clamp(1, 1024) as usize;
                }
                "-toc" if i + 1 < args.len() => {
                    i += 1;
                    toc = Some(args[i].clone());
                }
                "-h" | "-?" | "--help" => {
                    eprint!("{USAGE}");
                    return ExitCode::SUCCESS; // the only usage path that exits 0
                }
                _ => {
                    eprintln!("d2p: unknown option {a}");
                    eprint!("{USAGE}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            if pos.len() == 3 {
                eprintln!("d2p: too many arguments");
                eprint!("{USAGE}");
                return ExitCode::FAILURE;
            }
            pos.push(a.clone());
        }
        i += 1;
    }
    let mode = match pos.first().map(String::as_str) {
        Some("e") => 'e',
        Some("d") => 'd',
        _ => {
            eprint!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    if mode == 'd' && toc.is_some() {
        eprintln!("d2p: -toc is only for 'e' (decoding does not need the toc)");
        return ExitCode::FAILURE;
    }
    let mut input = Vec::new();
    let r = match pos.get(1).map(String::as_str) {
        None | Some("-") => std::io::stdin().lock().read_to_end(&mut input),
        Some(p) => match std::fs::File::open(p) {
            Ok(mut f) => f.read_to_end(&mut input),
            Err(_) => {
                eprintln!("d2p: cannot open input '{p}'");
                return ExitCode::FAILURE;
            }
        },
    };
    if r.is_err() {
        eprintln!("d2p: cannot read input");
        return ExitCode::FAILURE;
    }
    let mut out = Vec::new();
    let mut code = ExitCode::SUCCESS;
    let sb = mb << 20;
    match mode {
        'd' => {
            if let Err(e) = d2p::decode(&input, &mut out) {
                eprintln!("{e}");
                // d2p.exe: 2 bad format, 3 unexpected end, 4 bad control data
                code = ExitCode::from(match e {
                    d2p::DecodeError::BadFormat => 2,
                    d2p::DecodeError::UnexpectedEnd => 3,
                    d2p::DecodeError::BadControl => 4,
                });
            }
        }
        _ => {
            let (s, extra) = match &toc {
                None => (d2p::encode(&input, sb, &mut out), String::new()),
                Some(t) => {
                    let tb = match std::fs::read(t) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("d2p: cannot open toc '{t}'");
                            return ExitCode::FAILURE;
                        }
                    };
                    match d2p::toc::encode(&input, &tb, sb, &mut out) {
                        Ok((s, _)) => (s, " (toc mode)".to_string()),
                        Err(_) => {
                            eprintln!("d2p: '{t}' is not a .toc file");
                            return ExitCode::FAILURE;
                        }
                    }
                }
            };
            eprintln!(
                "d2p e: blocks {}, exact {}, patched {}, raw {}, other bytes {}, superblocks {}{}",
                s.blocks, s.exact, s.patched, s.raw, s.other_bytes, s.superblocks, extra
            );
        }
    }
    let w = match pos.get(2).map(String::as_str) {
        None | Some("-") => std::io::stdout().lock().write_all(&out),
        Some(p) => match std::fs::File::create(p) {
            Ok(mut f) => f.write_all(&out),
            Err(_) => {
                eprintln!("d2p: cannot create output '{p}'");
                return ExitCode::FAILURE;
            }
        },
    };
    if w.is_err() {
        eprintln!("d2p: write error");
        return ExitCode::FAILURE;
    }
    code
}
