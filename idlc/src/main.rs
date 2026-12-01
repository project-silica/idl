//! `silica-idlc` command line.
//!
//! `silica-idlc check <file.idl>...` parses and checks the files as one set;
//! prints one `ERROR:` line per diagnostic and exits 1 on any, 0 otherwise.
//! `silica-idlc rust <out-dir> <file.idl>...` also writes one Rust module per
//! protocol to `<out-dir>/<a>_<b>_<name>.rs` (`spec/IDL.md` section 6).
//! `silica-idlc docs <out-dir> <file.idl>...` writes one reference page per
//! protocol to `<out-dir>/<full.Name>.md`, generated from the same source.
//! `silica-idlc schema [--format json] <file.idl>...` prints a machine-readable
//! JSON schema of the compiled protocols to stdout.
//! `silica-idlc check-compat <old.idl> <new.idl>` checks that the new version
//! of a protocol only adds to the old one (`spec/IDL.md` section 4); one
//! `ERROR:` line per violation and exit 1 on any, 0 otherwise.
//! Usage errors exit 2.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn report(errs: Vec<idlc::Diagnostic>) -> ExitCode {
    for e in errs {
        eprintln!("ERROR: {e}");
    }
    ExitCode::from(1)
}

fn rust(out: &Path, paths: &[PathBuf]) -> ExitCode {
    let ps = match idlc::load(paths) {
        Ok(ps) => ps,
        Err(errs) => return report(errs),
    };
    for p in &ps {
        let code = match idlc::rustgen::rust(p) {
            Ok(c) => c,
            Err(errs) => return report(errs),
        };
        let file = out.join(idlc::rustgen::file_name(p));
        if let Err(e) = std::fs::write(&file, code) {
            eprintln!("ERROR: {}: cannot write: {e}", file.display());
            return ExitCode::from(1);
        }
    }
    println!("silica-idlc: {} module(s) written", ps.len());
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => {
            let paths: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
            match idlc::load(&paths) {
                Ok(ps) => {
                    println!("silica-idlc: {} protocol(s) ok", ps.len());
                    ExitCode::SUCCESS
                }
                Err(errs) => report(errs),
            }
        }
        Some("rust") if args.len() > 2 => {
            let paths: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
            rust(Path::new(&args[1]), &paths)
        }
        Some("docs") if args.len() > 2 => {
            let paths: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
            let ps = match idlc::load(&paths) {
                Ok(ps) => ps,
                Err(errs) => return report(errs),
            };
            for p in &ps {
                let file = Path::new(&args[1]).join(format!("{}.md", p.name));
                if let Err(e) = std::fs::write(&file, idlc::docgen::markdown(p)) {
                    eprintln!("ERROR: {}: cannot write: {e}", file.display());
                    return ExitCode::from(1);
                }
            }
            println!("silica-idlc: {} page(s) written", ps.len());
            ExitCode::SUCCESS
        }
        Some("schema") => {
            let mut rest = &args[1..];
            if rest.first().is_some_and(|a| a == "--format") {
                match rest.get(1).map(String::as_str) {
                    Some("json") => rest = &rest[2..],
                    _ => {
                        eprintln!("ERROR: usage: silica-idlc schema [--format json] <file.idl>...");
                        return ExitCode::from(2);
                    }
                }
            }
            if rest.is_empty() || rest.iter().any(|f| f.starts_with("--")) {
                eprintln!("ERROR: usage: silica-idlc schema [--format json] <file.idl>...");
                return ExitCode::from(2);
            }
            let paths: Vec<PathBuf> = rest.iter().map(PathBuf::from).collect();
            match idlc::load(&paths) {
                Ok(ps) => {
                    print!("{}", idlc::schemagen::json(&ps));
                    ExitCode::SUCCESS
                }
                Err(errs) => report(errs),
            }
        }
        // Two files, optionally after `--retire`; any other option, or a
        // file named like one, is a usage error (`--retire old.idl` alone
        // compared a file named `--retire`).
        Some("check-compat")
            if {
                let retire = args.get(1).is_some_and(|a| a == "--retire");
                let files = &args[1 + usize::from(retire)..];
                files.len() == 2 && !files.iter().any(|f| f.starts_with("--"))
            } =>
        {
            let (old, new) = (
                Path::new(&args[args.len() - 2]),
                Path::new(&args[args.len() - 1]),
            );
            let checked = if args.len() == 4 {
                idlc::check_retirement_files(old, new)
            } else {
                idlc::check_compat_files(old, new)
            };
            match checked {
                Ok(()) => {
                    println!("silica-idlc: compatible");
                    ExitCode::SUCCESS
                }
                Err(errs) => report(errs),
            }
        }
        _ => {
            eprintln!(
                "ERROR: usage: silica-idlc check <file.idl>... | silica-idlc rust <out-dir> <file.idl>... | silica-idlc docs <out-dir> <file.idl>... | silica-idlc schema [--format json] <file.idl>... | silica-idlc check-compat [--retire] <old.idl> <new.idl>"
            );
            ExitCode::from(2)
        }
    }
}
