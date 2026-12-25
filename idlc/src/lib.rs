pub mod ast;
pub mod check;
pub mod compat;
pub mod docgen;
pub mod parse;
pub mod rustgen;
pub mod schemagen;

use std::fmt;
use std::path::{Path, PathBuf};

pub use ast::Protocol;

pub const PROTOCOL_DIR: &str = "protocols";

pub const EXTENSION: &str = "idl";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub span: ast::Span,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file.display(),
            self.span.line,
            self.span.col,
            self.message
        )
    }
}

fn sorted(mut d: Vec<Diagnostic>) -> Vec<Diagnostic> {
    d.sort_by(|a, b| {
        (&a.file, a.span)
            .cmp(&(&b.file, b.span))
            .then_with(|| a.message.cmp(&b.message))
    });
    d
}

pub fn parse(file: &Path, src: &str) -> Result<Protocol, Vec<Diagnostic>> {
    parse_as(file, src, false)
}

fn parse_as(file: &Path, src: &str, published: bool) -> Result<Protocol, Vec<Diagnostic>> {
    let p = parse::parse_syntax(file, src, published).map_err(|d| vec![d])?;
    let errs = check::check_protocol(&p);
    if errs.is_empty() {
        Ok(p)
    } else {
        Err(sorted(errs))
    }
}

pub fn compile(sources: &[(PathBuf, String)]) -> Result<Vec<Protocol>, Vec<Diagnostic>> {
    let mut protocols = Vec::new();
    let mut errs = Vec::new();
    for (file, src) in sources {
        match parse(file, src) {
            Ok(p) => protocols.push(p),
            Err(e) => errs.extend(e),
        }
    }
    if errs.is_empty() {
        errs.extend(check::check_set(&protocols));
    }
    if errs.is_empty() {
        Ok(protocols)
    } else {
        Err(sorted(errs))
    }
}

pub fn load(paths: &[PathBuf]) -> Result<Vec<Protocol>, Vec<Diagnostic>> {
    let mut sources = Vec::new();
    let mut errs = Vec::new();
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(s) => sources.push((path.clone(), s)),
            Err(e) => errs.push(Diagnostic {
                file: path.clone(),
                span: ast::Span { line: 1, col: 1 },
                message: format!("cannot read file: {e}"),
            }),
        }
    }
    match compile(&sources) {
        Ok(ps) => {
            errs.extend(ps.iter().filter_map(check::check_location));
            if errs.is_empty() {
                Ok(ps)
            } else {
                Err(sorted(errs))
            }
        }
        Err(e) => {
            errs.extend(e);
            Err(sorted(errs))
        }
    }
}

pub fn build(sources: &[(&str, &str)]) {
    println!("cargo::rerun-if-changed=build.rs");
    let sources: Vec<_> = sources
        .iter()
        .map(|(file, text)| (PathBuf::from(file), text.to_string()))
        .collect();
    let written = compile(&sources).and_then(|protocols| {
        let misplaced: Vec<_> = protocols.iter().filter_map(check::check_location).collect();
        if !misplaced.is_empty() {
            return Err(sorted(misplaced));
        }
        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("a build script has OUT_DIR"));
        for p in &protocols {
            std::fs::write(out.join(rustgen::file_name(p)), rustgen::rust(p)?)
                .expect("OUT_DIR can be written");
        }
        Ok(())
    });
    if let Err(errors) = written {
        for e in errors {
            println!("cargo::error={e}");
        }
        std::process::exit(1);
    }
}

pub fn check_compat_files(old: &Path, new: &Path) -> Result<(), Vec<Diagnostic>> {
    compare_files(old, new, false)
}

pub fn check_retirement_files(old: &Path, new: &Path) -> Result<(), Vec<Diagnostic>> {
    compare_files(old, new, true)
}

fn compare_files(old: &Path, new: &Path, retire: bool) -> Result<(), Vec<Diagnostic>> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|e| {
            vec![Diagnostic {
                file: path.to_path_buf(),
                span: ast::Span { line: 1, col: 1 },
                message: format!("cannot read file: {e}"),
            }]
        })
    };
    let (os, ns) = (read(old), read(new));
    let (os, ns) = match (os, ns) {
        (Ok(o), Ok(n)) => (o, n),
        (o, n) => {
            let mut errs = o.err().unwrap_or_default();
            errs.extend(n.err().unwrap_or_default());
            return Err(errs);
        }
    };
    let (op, np) = (parse_as(old, &os, true), parse(new, &ns));
    let (op, np) = match (op, np) {
        (Ok(o), Ok(n)) => (o, n),
        (o, n) => {
            let mut errs = o.err().unwrap_or_default();
            errs.extend(n.err().unwrap_or_default());
            return Err(sorted(errs));
        }
    };
    let errs = if retire {
        compat::check_retirement(&op, &np)
    } else {
        compat::check_compat(&op, &np)
    };
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}
