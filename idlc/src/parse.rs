use std::path::Path;

use super::Diagnostic;
use super::ast::{
    Deprecation, Enum, Field, Ident, Int, Item, Method, ObjType, PName, Protocol, Reserved, Scope,
    ScopeExpr, Scopes, Span, Struct, Type, TypeKind, Variant, Width,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Int(u64),
    Str(String),
    Punct(char),
    Arrow,
    Eof,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Int(v) => format!("integer `{v}`"),
            Tok::Str(s) => format!("string \"{s}\""),
            Tok::Punct(c) => format!("`{c}`"),
            Tok::Arrow => "`->`".to_string(),
            Tok::Eof => "end of file".to_string(),
        }
    }
}

struct Token {
    tok: Tok,
    span: Span,
}

type PResult<T> = Result<T, (Span, String)>;

fn lex(src: &str, published: bool) -> PResult<Vec<Token>> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    while i < chars.len() {
        let c = chars[i];
        let span = Span { line, col };
        let start = i;
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            let mut end = i;
            while end < chars.len() && chars[end] != '\n' {
                end += 1;
            }

            if !published {
                return Err((span, "an interface has no comments".to_string()));
            }
            col += (end - i) as u32;
            i = end;
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            out.push(Token {
                tok: Tok::Ident(s),
                span,
            });
        } else if c.is_ascii_digit() {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            let parsed = match s.strip_prefix("0x") {
                Some(hex) if !hex.is_empty() && hex.chars().all(|d| d.is_ascii_hexdigit()) => {
                    u64::from_str_radix(hex, 16).map_err(|_| "integer does not fit in 64 bits")
                }
                Some(_) => Err("invalid hexadecimal integer"),
                None if s.chars().all(|d| d.is_ascii_digit()) => s
                    .parse::<u64>()
                    .map_err(|_| "integer does not fit in 64 bits"),
                None => Err("invalid integer"),
            };
            match parsed {
                Ok(v) => out.push(Token {
                    tok: Tok::Int(v),
                    span,
                }),
                Err(e) => return Err((span, format!("{e}: `{s}`"))),
            }
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                match chars[i] {
                    '"' => {
                        i += 1;
                        closed = true;
                        break;
                    }
                    '\\' => {
                        i += 1;
                        if i >= chars.len() {
                            return Err((span, "unterminated string literal".into()));
                        }
                        match chars[i] {
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            other => {
                                return Err((
                                    span,
                                    format!("unsupported escape `\\{other}` in string literal"),
                                ));
                            }
                        }
                        i += 1;
                    }
                    '\n' => return Err((span, "unterminated string literal".into())),
                    other => {
                        s.push(other);
                        i += 1;
                    }
                }
            }
            if !closed {
                return Err((span, "unterminated string literal".into()));
            }
            out.push(Token {
                tok: Tok::Str(s),
                span,
            });
        } else if c == '-' && chars.get(i + 1) == Some(&'>') {
            i += 2;
            out.push(Token {
                tok: Tok::Arrow,
                span,
            });
        } else if "{}()<>@:;,=.|&".contains(c) {
            i += 1;
            out.push(Token {
                tok: Tok::Punct(c),
                span,
            });
        } else {
            return Err((span, format!("unexpected character {c:?}")));
        }
        col += (i - start) as u32;
    }
    out.push(Token {
        tok: Tok::Eof,
        span: Span { line, col },
    });
    Ok(out)
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let i = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[i].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos].span
    }

    fn bump(&mut self) -> &Token {
        let t = &self.toks[self.pos];
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn unexpected<T>(&self, what: &str) -> PResult<T> {
        Err((
            self.span(),
            format!("expected {what}, found {}", self.peek().describe()),
        ))
    }

    fn is_punct(&self, c: char) -> bool {
        *self.peek() == Tok::Punct(c)
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == w)
    }

    fn punct(&mut self, c: char) -> PResult<()> {
        if self.is_punct(c) {
            self.bump();
            Ok(())
        } else {
            self.unexpected(&format!("`{c}`"))
        }
    }

    fn word(&mut self, w: &str) -> PResult<Span> {
        if self.is_word(w) {
            Ok(self.bump().span)
        } else {
            self.unexpected(&format!("`{w}`"))
        }
    }

    fn ident(&mut self) -> PResult<Ident> {
        match self.peek().clone() {
            Tok::Ident(name) => {
                let span = self.bump().span;
                Ok(Ident { name, span })
            }
            _ => self.unexpected("an identifier"),
        }
    }

    fn int(&mut self) -> PResult<Int> {
        match *self.peek() {
            Tok::Int(value) => {
                let span = self.bump().span;
                Ok(Int { value, span })
            }
            _ => self.unexpected("an integer"),
        }
    }

    fn pname(&mut self) -> PResult<PName> {
        let mut segments = vec![self.ident()?];
        while self.is_punct('.') {
            self.bump();
            segments.push(self.ident()?);
        }
        Ok(PName { segments })
    }

    fn file(&mut self, file: &Path) -> PResult<Protocol> {
        self.word("protocol")?;
        let name = self.pname()?;
        self.word("version")?;
        let version = self.int()?;
        self.punct('{')?;
        let mut items = Vec::new();
        loop {
            if self.is_punct('}') {
                break;
            }
            items.push(self.item()?);
        }
        self.punct('}')?;
        if *self.peek() != Tok::Eof {
            return self.unexpected("end of file (one protocol per file)");
        }
        Ok(Protocol {
            file: file.to_path_buf(),
            name,
            version,
            items,
        })
    }

    fn item(&mut self) -> PResult<Item> {
        let reserved_form = self.is_word("reserved")
            && *self.peek_at(1) == Tok::Punct('@')
            && matches!(self.peek_at(2), Tok::Int(_))
            && *self.peek_at(3) == Tok::Punct(';');
        if reserved_form {
            self.bump();
            self.punct('@')?;
            let ordinal = self.int()?;
            self.punct(';')?;
            return Ok(Item::Reserved(Reserved { ordinal }));
        }
        if self.is_word("struct") {
            self.bump();
            let name = self.ident()?;
            self.punct('{')?;
            let fields = self.fields('}')?;
            self.punct('}')?;
            return Ok(Item::Struct(Struct { name, fields }));
        }
        if self.is_word("enum") {
            self.bump();
            let name = self.ident()?;
            self.punct(':')?;
            let width_span = self.span();
            let width = match self.peek() {
                Tok::Ident(s) if s == "u8" => Width::U8,
                Tok::Ident(s) if s == "u16" => Width::U16,
                Tok::Ident(s) if s == "u32" => Width::U32,
                _ => return self.unexpected("`u8`, `u16` or `u32`"),
            };
            self.bump();
            self.punct('{')?;
            let mut variants = vec![self.variant()?];
            while self.is_punct(',') {
                self.bump();
                if self.is_punct('}') {
                    break;
                }
                variants.push(self.variant()?);
            }
            self.punct('}')?;
            return Ok(Item::Enum(Enum {
                name,
                width,
                width_span,
                variants,
            }));
        }
        let scopes_form = self.is_word("scopes") && *self.peek_at(1) == Tok::Punct('{');
        if scopes_form {
            let span = self.bump().span;
            self.punct('{')?;
            let mut entries = Vec::new();
            while !self.is_punct('}') {
                let name = self.ident()?;
                self.punct('=')?;
                let bit = self.int()?;
                entries.push(Scope { name, bit });
                if !self.is_punct(',') {
                    break;
                }
                self.bump();
            }
            self.punct('}')?;
            return Ok(Item::Scopes(Scopes { span, entries }));
        }
        if !matches!(self.peek(), Tok::Ident(_)) {
            return self.unexpected("a method, `reserved`, `scopes`, `struct` or `enum`");
        }
        let name = self.ident()?;
        self.punct('@')?;
        let ordinal = self.int()?;
        self.punct('(')?;
        let params = self.fields(')')?;
        self.punct(')')?;
        if *self.peek() != Tok::Arrow {
            return self.unexpected("`->`");
        }
        self.bump();
        self.punct('(')?;
        let results = self.fields(')')?;
        self.punct(')')?;
        let error = if self.is_word("error") {
            self.bump();
            Some(self.ident()?)
        } else {
            None
        };
        let requires = if self.is_word("requires") {
            let span = self.bump().span;
            let mut any_of = vec![self.scope_conjunction()?];
            while self.is_punct('|') {
                self.bump();
                any_of.push(self.scope_conjunction()?);
            }
            Some(ScopeExpr { span, any_of })
        } else {
            None
        };
        let deprecated = if self.is_word("deprecated") {
            let span = self.bump().span;
            let reason = match self.peek().clone() {
                Tok::Str(s) => {
                    self.bump();
                    Some(s)
                }
                _ => None,
            };
            Some(Deprecation { span, reason })
        } else {
            None
        };
        self.punct(';')?;
        Ok(Item::Method(Method {
            name,
            ordinal,
            params,
            results,
            error,
            requires,
            deprecated,
        }))
    }

    fn scope_conjunction(&mut self) -> PResult<Vec<Ident>> {
        let mut all = vec![self.ident()?];
        while self.is_punct('&') {
            self.bump();
            all.push(self.ident()?);
        }
        Ok(all)
    }

    fn fields(&mut self, close: char) -> PResult<Vec<Field>> {
        let mut fields = Vec::new();
        while !self.is_punct(close) {
            let name = self.ident()?;
            self.punct(':')?;
            let ty = self.ty()?;
            fields.push(Field { name, ty });
            if !self.is_punct(',') {
                break;
            }
            self.bump();
        }
        Ok(fields)
    }

    fn variant(&mut self) -> PResult<Variant> {
        let name = self.ident()?;
        self.punct('=')?;
        let value = self.int()?;
        Ok(Variant { name, value })
    }

    fn ty(&mut self) -> PResult<Type> {
        let span = self.span();
        let Tok::Ident(word) = self.peek().clone() else {
            return self.unexpected("a type");
        };
        self.bump();
        let kind = match word.as_str() {
            "u8" => TypeKind::U8,
            "u16" => TypeKind::U16,
            "u32" => TypeKind::U32,
            "u64" => TypeKind::U64,
            "i8" => TypeKind::I8,
            "i16" => TypeKind::I16,
            "i32" => TypeKind::I32,
            "i64" => TypeKind::I64,
            "bool" => TypeKind::Bool,
            "string" => TypeKind::String,
            "bytes" => TypeKind::Bytes,
            "array" | "option" => {
                self.punct('<')?;
                let inner = Box::new(self.ty()?);
                self.punct('>')?;
                if word == "array" {
                    TypeKind::Array(inner)
                } else {
                    TypeKind::Option(inner)
                }
            }
            "cap" => {
                if self.is_punct('<') {
                    self.bump();
                    let obj = match self.peek() {
                        Tok::Ident(s) => ObjType::from_name(s),
                        _ => None,
                    };
                    let Some(obj) = obj else {
                        let names: Vec<_> = ObjType::ALL.iter().map(|o| o.as_str()).collect();
                        return self.unexpected(&format!("an object type ({})", names.join(", ")));
                    };
                    self.bump();
                    self.punct('>')?;
                    TypeKind::Cap(Some(obj))
                } else {
                    TypeKind::Cap(None)
                }
            }
            "endpoint" => {
                self.punct('<')?;
                let p = self.pname()?;
                self.punct('>')?;
                TypeKind::Endpoint(p)
            }
            _ => TypeKind::Named(Ident { name: word, span }),
        };
        Ok(Type { kind, span })
    }
}

pub fn parse_syntax(file: &Path, src: &str, published: bool) -> Result<Protocol, Diagnostic> {
    let to_diag = |(span, message): (Span, String)| Diagnostic {
        file: file.to_path_buf(),
        span,
        message,
    };
    let toks = lex(src, published).map_err(to_diag)?;
    Parser { toks, pos: 0 }.file(file).map_err(to_diag)
}
