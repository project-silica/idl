use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::Diagnostic;
use super::ast::{Deprecation, Field, Item, Method, Protocol, ScopeExpr, Span, Type, TypeKind};
use super::check::to_snake_case;

const RT: &str = "::silica_idl_rt";

pub const RESERVED_TYPE_NAMES: &[&str] = &[
    "BorrowedClient",
    "C",
    "CallerServer",
    "Client",
    "Protocol",
    "S",
    "Server",
    "T",
    "TypedEndpoint",
];

pub fn module_name(p: &Protocol) -> String {
    let last = p.name.segments.last().map_or("", |s| s.name.as_str());
    to_snake_case(last)
}

pub fn file_name(p: &Protocol) -> String {
    let segs: Vec<String> = p
        .name
        .segments
        .iter()
        .map(|s| to_snake_case(&s.name))
        .collect();
    format!("{}.rs", segs.join("_"))
}

pub fn camel(snake: &str) -> String {
    snake
        .split('_')
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(c) => c.to_ascii_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Needs {
    lt: bool,
    cap: bool,
}

impl Needs {
    fn or(self, o: Needs) -> Needs {
        Needs {
            lt: self.lt || o.lt,
            cap: self.cap || o.cap,
        }
    }

    fn decl(self) -> String {
        match (self.lt, self.cap) {
            (false, false) => String::new(),
            (true, false) => "<'a>".into(),
            (false, true) => format!("<C: {RT}::Capability>"),
            (true, true) => format!("<'a, C: {RT}::Capability>"),
        }
    }

    fn args(self, lt: &str) -> String {
        match (self.lt, self.cap) {
            (false, false) => String::new(),
            (true, false) => format!("<{lt}>"),
            (false, true) => "<C>".into(),
            (true, true) => format!("<{lt}, C>"),
        }
    }
}

struct Gen<'p> {
    p: &'p Protocol,
    structs: BTreeMap<String, Needs>,
    out: String,
}

pub fn rust(p: &Protocol) -> Result<String, Vec<Diagnostic>> {
    let mut errs = check_names(p);
    errs.sort_by_key(|d| (d.span.line, d.span.col));
    if !errs.is_empty() {
        return Err(errs);
    }
    let mut g = Gen {
        p,
        structs: BTreeMap::new(),
        out: String::new(),
    };
    for s in p.structs() {
        let n = g.needs_struct(&s.name.name);
        g.structs.insert(s.name.name.clone(), n);
    }
    g.module();
    Ok(g.out)
}

fn check_names(p: &Protocol) -> Vec<Diagnostic> {
    let mut errs = Vec::new();
    let mut err = |span: Span, message: String| {
        errs.push(Diagnostic {
            file: p.file.clone(),
            span,
            message,
        })
    };
    let mut types: BTreeMap<String, Span> = BTreeMap::new();
    for item in &p.items {
        if let Item::Struct(_) | Item::Enum(_) = item
            && let Some(n) = item.name()
        {
            if RESERVED_TYPE_NAMES.contains(&n.name.as_str()) {
                err(
                    n.span,
                    format!("`{}` is reserved by the generated Rust module", n.name),
                );
            }
            types.insert(n.name.clone(), n.span);
        }
    }
    for m in p.methods() {
        if m.name.name == "from" {
            err(
                m.name.span,
                format!(
                    "method name `{}` is reserved by the generated Rust module",
                    m.name.name
                ),
            );
        }
        for suffix in ["Request", "Reply"] {
            let t = format!("{}{suffix}", camel(&m.name.name));
            if let Some(prev) = types.insert(t.clone(), m.name.span) {
                err(
                    m.name.span,
                    format!(
                        "generated type `{t}` of method `{}` collides with the name at {}:{}",
                        m.name.name, prev.line, prev.col
                    ),
                );
            }
        }
    }
    for e in p.enums() {
        let mut seen: BTreeMap<String, Span> = BTreeMap::new();
        seen.insert("Unknown".into(), e.name.span);
        for v in &e.variants {
            let r = camel(&v.name.name);
            if seen.insert(r.clone(), v.name.span).is_some() {
                err(
                    v.name.span,
                    format!(
                        "variant `{}` becomes Rust variant `{r}`, which is already taken",
                        v.name.name
                    ),
                );
            }
        }
    }
    errs
}

fn carries_cap(p: &Protocol, ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Cap(_) | TypeKind::Endpoint(_) => true,
        TypeKind::Option(t) | TypeKind::Array(t) => carries_cap(p, t),
        TypeKind::Named(n) => match p.item(&n.name) {
            Some(Item::Struct(s)) => s.fields.iter().any(|f| carries_cap(p, &f.ty)),
            _ => false,
        },
        _ => false,
    }
}

fn object_type(ty: &TypeKind) -> String {
    match ty {
        TypeKind::Cap(Some(o)) => format!("::core::option::Option::Some(\"{}\")", o.as_str()),
        TypeKind::Endpoint(_) => "::core::option::Option::Some(\"Endpoint\")".into(),
        _ => "::core::option::Option::None".into(),
    }
}

fn cap_decode(ty: &Type) -> Option<String> {
    match &ty.kind {
        TypeKind::Cap(_) | TypeKind::Endpoint(_) => {
            Some(format!("d.cap({})", object_type(&ty.kind)))
        }
        TypeKind::Option(t) => cap_decode(t).map(|inner| format!("d.option(|d| {inner})")),
        _ => None,
    }
}

impl Gen<'_> {
    fn needs_struct(&self, name: &str) -> Needs {
        match self.p.item(name) {
            Some(Item::Struct(s)) => self.needs_fields(&s.fields),
            _ => Needs::default(),
        }
    }

    fn needs_fields(&self, fields: &[Field]) -> Needs {
        fields
            .iter()
            .fold(Needs::default(), |n, f| n.or(self.needs(&f.ty)))
    }

    fn needs(&self, ty: &Type) -> Needs {
        match &ty.kind {
            TypeKind::String | TypeKind::Bytes => Needs {
                lt: true,
                cap: false,
            },
            TypeKind::Array(_) => Needs {
                lt: true,
                cap: false,
            },
            TypeKind::Option(t) => self.needs(t),
            TypeKind::Cap(_) | TypeKind::Endpoint(_) => Needs {
                lt: false,
                cap: true,
            },
            TypeKind::Named(n) => match self.structs.get(&n.name) {
                Some(&k) => k,
                None => self.needs_struct(&n.name),
            },
            _ => Needs::default(),
        }
    }

    fn ty(&self, ty: &Type, lt: &str) -> String {
        match &ty.kind {
            TypeKind::U8 => "u8".into(),
            TypeKind::U16 => "u16".into(),
            TypeKind::U32 => "u32".into(),
            TypeKind::U64 => "u64".into(),
            TypeKind::I8 => "i8".into(),
            TypeKind::I16 => "i16".into(),
            TypeKind::I32 => "i32".into(),
            TypeKind::I64 => "i64".into(),
            TypeKind::Bool => "bool".into(),
            TypeKind::String => format!("&{lt} str"),
            TypeKind::Bytes => format!("&{lt} [u8]"),
            TypeKind::Array(t) => format!("{RT}::Array<{lt}, {}>", self.ty(t, lt)),
            TypeKind::Option(t) => format!("::core::option::Option<{}>", self.ty(t, lt)),
            TypeKind::Cap(_) | TypeKind::Endpoint(_) => "C".into(),
            TypeKind::Named(n) => match self.p.item(&n.name) {
                Some(Item::Struct(_)) => format!("{}{}", n.name, self.needs(ty).args(lt)),
                _ => n.name.clone(),
            },
        }
    }

    fn module(&mut self) {
        let p = self.p;
        let mut o = String::new();
        let _ = writeln!(
            o,
            "#[allow(dead_code, unreachable_code, clippy::clone_on_copy, clippy::needless_lifetimes, clippy::too_many_arguments)]"
        );
        let _ = writeln!(o, "pub mod {} {{", module_name(p));
        let _ = writeln!(o, "    pub const NAME: &str = \"{}\";", p.name);
        let _ = writeln!(o, "    pub const VERSION: u32 = {};", p.version.value);
        let _ = writeln!(o, "    #[derive(Clone, Copy, Debug, PartialEq, Eq)]");
        let _ = writeln!(o, "    pub struct Protocol;");
        let _ = writeln!(
            o,
            "    pub type TypedEndpoint<C> = {RT}::TypedEndpoint<Protocol, C>;"
        );
        if p.scope_entries().next().is_some() {
            let _ = writeln!(o);
            let _ = writeln!(o, "    pub mod scope {{");
            for s in p.scope_entries() {
                let _ = writeln!(
                    o,
                    "        pub const {}: u64 = 1u64 << {};",
                    s.name.name.to_ascii_uppercase(),
                    s.bit.value
                );
            }
            let _ = writeln!(o, "    }}");
        }
        self.out = o;
        for item in &p.items {
            match item {
                Item::Struct(s) => {
                    self.record(&s.name.name, &s.fields);
                }
                Item::Enum(_) => self.enumeration(item),
                Item::Method(_) | Item::Reserved(_) | Item::Scopes(_) => {}
            }
        }
        for m in p.methods() {
            let ord = m.ordinal.value;
            let req = format!("{}Request", camel(&m.name.name));
            let rep = format!("{}Reply", camel(&m.name.name));
            let err = self.error_type(m.error.as_ref().map(|e| e.name.as_str()));
            self.record(&req, &m.params);
            self.message_impl(&req, &m.params, ord, false, &err);
            self.record(&rep, &m.results);
            self.message_impl(&rep, &m.results, ord, true, &err);
        }
        self.client();
        self.server();
        self.dispatch();
        self.out.push_str("}\n");
    }

    fn error_type(&self, e: Option<&str>) -> String {
        e.map_or_else(|| "::core::convert::Infallible".into(), str::to_string)
    }

    fn record(&mut self, name: &str, fields: &[Field]) {
        let n = self.needs_fields(fields);
        let mut o = String::new();
        o.push('\n');
        let _ = writeln!(o, "    #[derive(Clone, Debug, PartialEq)]");
        let _ = writeln!(o, "    pub struct {name}{} {{", n.decl());
        for f in fields {
            let _ = writeln!(o, "        pub {}: {},", f.name.name, self.ty(&f.ty, "'a"));
        }
        let _ = writeln!(o, "    }}");
        let ty = format!("{name}{}", n.args("'a"));
        let enc_decl = if n.lt {
            format!("<'a, C: {RT}::Capability>")
        } else {
            format!("<C: {RT}::Capability>")
        };
        let _ = writeln!(o);
        let _ = writeln!(o, "    impl{enc_decl} {RT}::Encode<C> for {ty} {{");
        let _ = writeln!(
            o,
            "        fn encode(&self, e: &mut {RT}::Encoder<'_, C>) -> ::core::result::Result<(), {RT}::EncodeError> {{"
        );
        let _ = writeln!(o, "            let at = e.begin_list()?;");
        let keep = if fields.is_empty() {
            "let keep"
        } else {
            "let mut keep"
        };
        let _ = writeln!(o, "            {keep} = e.len();");
        for f in fields {
            let _ = writeln!(
                o,
                "            {RT}::Encode::<C>::encode(&self.{}, e)?;",
                f.name.name
            );
            let _ = writeln!(
                o,
                "            if !{RT}::Encode::<C>::is_default(&self.{}) {{ keep = e.len(); }}",
                f.name.name
            );
        }
        let _ = writeln!(o, "            e.truncate(keep);");
        let _ = writeln!(o, "            e.end_list(at)");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "        fn encoded_len(&self) -> usize {{");
        if fields.is_empty() {
            let _ = writeln!(o, "            4");
        } else {
            let _ = writeln!(o, "            let mut len = 4usize;");
            let _ = writeln!(o, "            let mut keep = 4usize;");
            for f in fields {
                let _ = writeln!(
                    o,
                    "            len += {RT}::Encode::<C>::encoded_len(&self.{});",
                    f.name.name
                );
                let _ = writeln!(
                    o,
                    "            if !{RT}::Encode::<C>::is_default(&self.{}) {{ keep = len; }}",
                    f.name.name
                );
            }
            let _ = writeln!(o, "            keep");
        }
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "        fn is_default(&self) -> bool {{");
        let all: Vec<String> = fields
            .iter()
            .map(|f| format!("{RT}::Encode::<C>::is_default(&self.{})", f.name.name))
            .collect();
        let all = if all.is_empty() {
            "true".to_string()
        } else {
            all.join(" && ")
        };
        let _ = writeln!(o, "            {all}");
        let _ = writeln!(o, "        }}");
        let moving: Vec<&Field> = fields
            .iter()
            .filter(|f| carries_cap(self.p, &f.ty))
            .collect();
        if !moving.is_empty() {
            let _ = writeln!(o);
            let _ = writeln!(
                o,
                "        fn move_caps(self, caps: &mut {RT}::CapList<C>) {{"
            );
            for f in moving {
                let _ = writeln!(
                    o,
                    "            {RT}::Encode::<C>::move_caps(self.{}, caps);",
                    f.name.name
                );
            }
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<'a, C: {RT}::Capability> {RT}::Decode<'a, C> for {ty} {{"
        );
        let _ = writeln!(
            o,
            "        fn decode(d: &mut {RT}::Decoder<'a, '_, C>) -> ::core::result::Result<Self, {RT}::DecodeError> {{"
        );
        let _ = writeln!(o, "            let saved = d.begin_list()?;");
        let _ = writeln!(o, "            let v = Self {{");
        for f in fields {
            match cap_decode(&f.ty) {
                Some(dec) => {
                    let missing = if matches!(f.ty.kind, TypeKind::Option(_)) {
                        "::core::option::Option::Some(::core::option::Option::None)"
                    } else {
                        "::core::option::Option::None"
                    };
                    let _ = writeln!(
                        o,
                        "                {}: d.field_with(|d| {dec}, {missing})?,",
                        f.name.name
                    );
                }
                None => {
                    let _ = writeln!(o, "                {}: d.field()?,", f.name.name);
                }
            }
        }
        let _ = writeln!(o, "            }};");
        let _ = writeln!(o, "            d.end_list(saved)?;");
        let _ = writeln!(o, "            ::core::result::Result::Ok(v)");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "        fn missing() -> ::core::option::Option<Self> {{");
        let _ = writeln!(o, "            ::core::option::Option::Some(Self {{");
        for f in fields {
            let _ = writeln!(
                o,
                "                {}: {RT}::missing::<'a, C, _>()?,",
                f.name.name
            );
        }
        let _ = writeln!(o, "            }})");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }

    fn message_impl(&mut self, name: &str, fields: &[Field], ord: u64, reply: bool, err: &str) {
        let n = self.needs_fields(fields);
        let mg = if n.cap {
            String::new()
        } else {
            format!("<C: {RT}::Capability>")
        };
        let lt = if n.lt { "'a" } else { "'_" };
        let mut o = String::new();
        let _ = writeln!(o);
        let _ = writeln!(o, "    impl{} {name}{} {{", n.decl(), n.args("'a"));
        let _ = writeln!(o, "        pub const ORDINAL: u32 = {ord};");
        let _ = writeln!(o);
        let cap_ty = if n.cap { "C" } else { "::silica_idl_rt::NoCap" };
        let _ = writeln!(o, "        pub fn encoded_len(&self) -> usize {{");
        let _ = writeln!(
            o,
            "            {RT}::HEADER_LEN + {RT}::Encode::<{cap_ty}>::encoded_len(self)"
        );
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "        pub fn encode_message{mg}(self, buf: &mut [u8], caps: &mut {RT}::CapList<C>) -> ::core::result::Result<usize, {RT}::EncodeError> {{"
        );
        let f = if reply {
            "encode_reply"
        } else {
            "encode_request"
        };
        let _ = writeln!(o, "            {RT}::{f}(buf, caps, {ord}, VERSION, self)");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        if reply {
            let _ = writeln!(
                o,
                "        pub fn decode_message{mg}(msg: &{lt} [u8], caps: {RT}::CapList<C>) -> ::core::result::Result<Self, {RT}::CallError<{err}>> {{"
            );
            let _ = writeln!(o, "            {RT}::decode_reply(msg, caps, {ord})");
        } else {
            let _ = writeln!(
                o,
                "        pub fn decode_message{mg}(msg: &{lt} [u8], caps: {RT}::CapList<C>) -> ::core::result::Result<Self, {RT}::DecodeError> {{"
            );
            let _ = writeln!(o, "            {RT}::decode_request(msg, caps, {ord})");
        }
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }

    fn enumeration(&mut self, item: &Item) {
        let Item::Enum(e) = item else { return };
        let w = e.width.as_str();
        let name = &e.name.name;
        let mut o = String::new();
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]");
        let _ = writeln!(o, "    pub enum {name} {{");
        for v in &e.variants {
            let _ = writeln!(o, "        {},", camel(&v.name.name));
        }
        let _ = writeln!(o, "        Unknown({w}),");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    impl {name} {{");
        let _ = writeln!(o, "        pub const fn from_raw(raw: {w}) -> Self {{");
        let _ = writeln!(o, "            match raw {{");
        for v in &e.variants {
            let _ = writeln!(
                o,
                "                {} => Self::{},",
                v.value.value,
                camel(&v.name.name)
            );
        }
        let _ = writeln!(o, "                other => Self::Unknown(other),");
        let _ = writeln!(o, "            }}");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "        pub const fn raw(self) -> {w} {{");
        let _ = writeln!(o, "            match self {{");
        for v in &e.variants {
            let _ = writeln!(
                o,
                "                Self::{} => {},",
                camel(&v.name.name),
                v.value.value
            );
        }
        let _ = writeln!(o, "                Self::Unknown(raw) => raw,");
        let _ = writeln!(o, "            }}");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<C: {RT}::Capability> {RT}::Encode<C> for {name} {{"
        );
        let _ = writeln!(
            o,
            "        fn encode(&self, e: &mut {RT}::Encoder<'_, C>) -> ::core::result::Result<(), {RT}::EncodeError> {{"
        );
        let _ = writeln!(o, "            {RT}::Encode::<C>::encode(&self.raw(), e)");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "        fn encoded_len(&self) -> usize {{");
        let _ = writeln!(o, "            ::core::mem::size_of::<{w}>()");
        let _ = writeln!(o, "        }}");
        if e.variants.iter().any(|v| v.value.value == 0) {
            let _ = writeln!(o);
            let _ = writeln!(o, "        fn is_default(&self) -> bool {{");
            let _ = writeln!(o, "            self.raw() == 0");
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<'a, C: {RT}::Capability> {RT}::Decode<'a, C> for {name} {{"
        );
        let _ = writeln!(
            o,
            "        fn decode(d: &mut {RT}::Decoder<'a, '_, C>) -> ::core::result::Result<Self, {RT}::DecodeError> {{"
        );
        let _ = writeln!(
            o,
            "            let v = Self::from_raw(<{w} as {RT}::Decode<'a, C>>::decode(d)?);"
        );
        let _ = writeln!(o, "            if let Self::Unknown(_) = v {{");
        let _ = writeln!(o, "                d.unknown_value()?;");
        let _ = writeln!(o, "            }}");
        let _ = writeln!(o, "            ::core::result::Result::Ok(v)");
        let _ = writeln!(o, "        }}");
        if e.variants.iter().any(|v| v.value.value == 0) {
            let _ = writeln!(o);
            let _ = writeln!(o, "        fn missing() -> ::core::option::Option<Self> {{");
            let _ = writeln!(
                o,
                "            ::core::option::Option::Some(Self::from_raw(0))"
            );
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }

    fn params(&self, fields: &[Field], lt: &str) -> String {
        fields
            .iter()
            .map(|f| format!(", {}: {}", f.name.name, self.ty(&f.ty, lt)))
            .collect()
    }

    fn client(&mut self) {
        let p = self.p;
        let mut o = String::new();
        let _ = writeln!(o);
        let _ = writeln!(o, "    pub struct Client<T: {RT}::Transport<C>, C> {{");
        let _ = writeln!(o, "        pub core: {RT}::ClientCore<T, C>,");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<T: {RT}::Transport<C>, C> ::core::convert::From<T> for Client<T, C> {{"
        );
        let _ = writeln!(o, "        fn from(transport: T) -> Self {{");
        let _ = writeln!(
            o,
            "            Self {{ core: {RT}::ClientCore::new(transport) }}"
        );
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<T: {RT}::Transport<C>, C: {RT}::Capability> Client<T, C> {{"
        );
        let mut first = true;
        for m in p.methods() {
            if !first {
                let _ = writeln!(o);
            }
            first = false;
            let rep = format!("{}Reply", camel(&m.name.name));
            let rn = self.needs_fields(&m.results);
            let err = self.error_type(m.error.as_ref().map(|e| e.name.as_str()));
            write_deprecated(&mut o, "        ", m.deprecated.as_ref());
            let _ = writeln!(
                o,
                "        pub fn {}<'s>(&'s mut self{}) -> ::core::result::Result<{rep}{}, {RT}::CallError<{err}>> {{",
                m.name.name,
                self.params(&m.params, "'_"),
                rn.args("'s")
            );
            let names: Vec<&str> = m.params.iter().map(|f| f.name.name.as_str()).collect();
            let _ = writeln!(
                o,
                "            self.core.call({}, VERSION, {}Request {{ {} }})",
                m.ordinal.value,
                camel(&m.name.name),
                names.join(", ")
            );
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    pub struct BorrowedClient<'b, T, C> {{");
        let _ = writeln!(o, "        pub core: {RT}::BorrowedClientCore<'b, T, C>,");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    impl<'b, T, C> BorrowedClient<'b, T, C> {{");
        let _ = writeln!(
            o,
            "        pub fn new(transport: T, buf: &'b mut [u8]) -> Self {{"
        );
        let _ = writeln!(
            o,
            "            Self {{ core: {RT}::BorrowedClientCore::new(transport, buf) }}"
        );
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "    impl<'b, T: {RT}::Transport<C>, C: {RT}::Capability> BorrowedClient<'b, T, C> {{"
        );
        let mut first = true;
        for m in p.methods() {
            if !first {
                let _ = writeln!(o);
            }
            first = false;
            let rep = format!("{}Reply", camel(&m.name.name));
            let rn = self.needs_fields(&m.results);
            let err = self.error_type(m.error.as_ref().map(|e| e.name.as_str()));
            write_deprecated(&mut o, "        ", m.deprecated.as_ref());
            let _ = writeln!(
                o,
                "        pub fn {}<'s>(&'s mut self{}) -> ::core::result::Result<{rep}{}, {RT}::CallError<{err}>> {{",
                m.name.name,
                self.params(&m.params, "'_"),
                rn.args("'s")
            );
            let names: Vec<&str> = m.params.iter().map(|f| f.name.name.as_str()).collect();
            let _ = writeln!(
                o,
                "            self.core.call({}, VERSION, {}Request {{ {} }})",
                m.ordinal.value,
                camel(&m.name.name),
                names.join(", ")
            );
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }

    fn server(&mut self) {
        let p = self.p;
        let mut o = String::new();
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[allow(deprecated)]");
        let _ = writeln!(o, "    pub trait Server<C: {RT}::Capability> {{");
        let mut first = true;
        for m in p.methods() {
            if !first {
                let _ = writeln!(o);
            }
            first = false;
            let rep = format!("{}Reply", camel(&m.name.name));
            let rn = self.needs_fields(&m.results);
            let ret = match &m.error {
                Some(e) => format!("::core::result::Result<{rep}{}, {}>", rn.args("'a"), e.name),
                None => format!("{rep}{}", rn.args("'a")),
            };
            let params = self.params(&m.params, "'a");
            let (decl, this) = if params.contains("'a") || ret.contains("'a") {
                ("<'a>", "&'a mut self")
            } else {
                ("", "&mut self")
            };
            let _ = writeln!(
                o,
                "        fn {}{decl}({this}{params}) -> {ret};",
                m.name.name
            );
        }
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[allow(deprecated)]");
        let _ = writeln!(o, "    pub trait CallerServer<C: {RT}::Capability> {{");
        let mut first = true;
        for m in p.methods() {
            if !first {
                let _ = writeln!(o);
            }
            first = false;
            let rep = format!("{}Reply", camel(&m.name.name));
            let rn = self.needs_fields(&m.results);
            let inner = match &m.error {
                Some(e) => format!("::core::result::Result<{rep}{}, {}>", rn.args("'a"), e.name),
                None => format!("{rep}{}", rn.args("'a")),
            };
            let ret = format!("{RT}::ReplyOrPark<{inner}>");
            let params = self.params(&m.params, "'a");
            let (decl, this) = if params.contains("'a") || inner.contains("'a") {
                ("<'a>", "&'a mut self")
            } else {
                ("", "&mut self")
            };
            let _ = writeln!(
                o,
                "        fn {}{decl}({this}, caller: {RT}::Caller{params}) -> {ret};",
                m.name.name
            );
        }
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }

    fn dispatch(&mut self) {
        let p = self.p;
        let mut o = String::new();
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[allow(deprecated)]");
        let _ = writeln!(
            o,
            "    pub fn dispatch<C: {RT}::Capability, S: Server<C> + ?Sized, R: {RT}::ReplyBuf + ?Sized>("
        );
        let _ = writeln!(o, "        server: &mut S,");
        let _ = writeln!(o, "        request: &[u8],");
        let _ = writeln!(o, "        caps: {RT}::CapList<C>,");
        let _ = writeln!(o, "        reply: &mut R,");
        let _ = writeln!(o, "        reply_caps: &mut {RT}::CapList<C>,");
        let _ = writeln!(o, "    ) -> usize {{");
        let _ = writeln!(
            o,
            "        dispatch_scoped(server, {RT}::Caller::new(u64::MAX), request, caps, reply, reply_caps)"
        );
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[allow(deprecated)]");
        let _ = writeln!(
            o,
            "    pub fn dispatch_scoped<C: {RT}::Capability, S: Server<C> + ?Sized, R: {RT}::ReplyBuf + ?Sized>("
        );
        let _ = writeln!(o, "        server: &mut S,");
        let _ = writeln!(o, "        caller: {RT}::Caller,");
        let _ = writeln!(o, "        request: &[u8],");
        let _ = writeln!(o, "        caps: {RT}::CapList<C>,");
        let _ = writeln!(o, "        reply: &mut R,");
        let _ = writeln!(o, "        reply_caps: &mut {RT}::CapList<C>,");
        let _ = writeln!(o, "    ) -> usize {{");
        let _ = writeln!(o, "        let _ = caller;");
        let _ = writeln!(
            o,
            "        let ordinal = match {RT}::request_ordinal(request) {{"
        );
        let _ = writeln!(
            o,
            "            ::core::result::Result::Ok(ordinal) => ordinal,"
        );
        let _ = writeln!(
            o,
            "            ::core::result::Result::Err(raw) => return {RT}::status_reply(reply.buf(), reply_caps, raw, VERSION, {RT}::Status::MalformedRequest),"
        );
        let _ = writeln!(o, "        }};");
        let _ = writeln!(
            o,
            "        let mut fail: ::core::option::Option<{RT}::Status> = ::core::option::Option::None;"
        );
        let has_errors = p.methods().any(|m| m.error.is_some());
        if has_errors {
            let _ = writeln!(
                o,
                "        let mut err_raw: ::core::option::Option<(u8, u64)> = ::core::option::Option::None;"
            );
        }
        let _ = writeln!(o, "        let mut out_len: usize = 0;");
        let _ = writeln!(o, "        match ordinal {{");
        for m in p.methods() {
            let ord = m.ordinal.value;
            let req = format!("{}Request", camel(&m.name.name));
            let args: Vec<String> = m
                .params
                .iter()
                .map(|f| format!("req.{}", f.name.name))
                .collect();
            let call = format!("server.{}({})", m.name.name, args.join(", "));
            let _ = writeln!(o, "            {ord} => {{");
            if let Some(cond) = scope_check_expr(m) {
                let _ = writeln!(o, "                if !({cond}) {{");
                let _ = writeln!(
                    o,
                    "                    fail = ::core::option::Option::Some({RT}::Status::PermissionDenied);"
                );
                let _ = writeln!(o, "                }} else {{");
            }
            let _ = writeln!(
                o,
                "                match {req}::decode_message(request, caps) {{"
            );
            let bind = if m.params.is_empty() { "_req" } else { "req" };
            let _ = writeln!(
                o,
                "                    ::core::result::Result::Ok({bind}) => {{"
            );
            if let Some(err_ident) = &m.error {
                let width: u8 = match self.p.item(&err_ident.name) {
                    Some(Item::Enum(en)) => match en.width.as_str() {
                        "u8" => 1,
                        "u16" => 2,
                        "u32" => 4,
                        _ => 8,
                    },
                    _ => 4,
                };
                let _ = writeln!(o, "                        match {call} {{");
                let _ = writeln!(
                    o,
                    "                            ::core::result::Result::Ok(rep) => match rep.encode_message(reply.buf(), reply_caps) {{ ::core::result::Result::Ok(n) => out_len = n, ::core::result::Result::Err(_) => fail = ::core::option::Option::Some({RT}::Status::ReplyTooLarge) }},"
                );
                let _ = writeln!(
                    o,
                    "                            ::core::result::Result::Err(err) => err_raw = ::core::option::Option::Some(({width}, err.raw() as u64)),"
                );
                let _ = writeln!(o, "                        }}");
            } else {
                let _ = writeln!(
                    o,
                    "                        match {call}.encode_message(reply.buf(), reply_caps) {{ ::core::result::Result::Ok(n) => out_len = n, ::core::result::Result::Err(_) => fail = ::core::option::Option::Some({RT}::Status::ReplyTooLarge) }}"
                );
            }
            let _ = writeln!(o, "                    }}");
            let _ = writeln!(
                o,
                "                    ::core::result::Result::Err(e) => fail = ::core::option::Option::Some({RT}::refusal(e)),"
            );
            let _ = writeln!(o, "                }}");
            if scope_check_expr(m).is_some() {
                let _ = writeln!(o, "                }}");
            }
            let _ = writeln!(o, "            }}");
        }
        let _ = writeln!(
            o,
            "            _ => fail = ::core::option::Option::Some({RT}::Status::UnknownMethod),"
        );
        let _ = writeln!(o, "        }}");
        if has_errors {
            let _ = writeln!(
                o,
                "        if let ::core::option::Option::Some((w, v)) = err_raw {{"
            );
            let _ = writeln!(
                o,
                "            return match {RT}::encode_error_reply_raw(reply.buf(), reply_caps, ordinal, VERSION, w, v) {{"
            );
            let _ = writeln!(o, "                ::core::result::Result::Ok(n) => n,");
            let _ = writeln!(
                o,
                "                ::core::result::Result::Err(_) => {RT}::status_reply(reply.buf(), reply_caps, ordinal, VERSION, {RT}::Status::ReplyTooLarge),"
            );
            let _ = writeln!(o, "            }};");
            let _ = writeln!(o, "        }}");
        }
        let _ = writeln!(
            o,
            "        if let ::core::option::Option::Some(st) = fail {{"
        );
        let _ = writeln!(
            o,
            "            {RT}::status_reply(reply.buf(), reply_caps, ordinal, VERSION, st)"
        );
        let _ = writeln!(o, "        }} else {{");
        let _ = writeln!(o, "            out_len");
        let _ = writeln!(o, "        }}");
        let _ = writeln!(o, "    }}");
        let _ = writeln!(o);
        let _ = writeln!(o, "    #[allow(deprecated)]");
        let _ = writeln!(
            o,
            "    pub fn dispatch_with_caller<C: {RT}::Capability, S: CallerServer<C> + ?Sized>("
        );
        let _ = writeln!(o, "        server: &mut S,");
        let _ = writeln!(o, "        caller: {RT}::Caller,");
        let _ = writeln!(o, "        request: &[u8],");
        let _ = writeln!(o, "        caps: {RT}::CapList<C>,");
        let _ = writeln!(o, "        reply: &mut [u8],");
        let _ = writeln!(o, "        reply_caps: &mut {RT}::CapList<C>,");
        let _ = writeln!(o, "    ) -> {RT}::DispatchResult {{");
        let _ = writeln!(
            o,
            "        let ordinal = match {RT}::request_ordinal(request) {{"
        );
        let _ = writeln!(
            o,
            "            ::core::result::Result::Ok(ordinal) => ordinal,"
        );
        let _ = writeln!(
            o,
            "            ::core::result::Result::Err(raw) => return {RT}::DispatchResult::Replied({RT}::status_reply(reply, reply_caps, raw, VERSION, {RT}::Status::MalformedRequest)),"
        );
        let _ = writeln!(o, "        }};");
        let _ = writeln!(
            o,
            "        let encoded: ::core::result::Result<usize, {RT}::EncodeError> = match ordinal {{"
        );
        for m in p.methods() {
            let ord = m.ordinal.value;
            let req = format!("{}Request", camel(&m.name.name));
            let mut args = vec!["caller".to_string()];
            args.extend(m.params.iter().map(|f| format!("req.{}", f.name.name)));
            let call = format!("server.{}({})", m.name.name, args.join(", "));
            let _ = writeln!(o, "            {ord} => {{");
            if let Some(cond) = scope_check_expr(m) {
                let _ = writeln!(o, "                if !({cond}) {{");
                let _ = writeln!(
                    o,
                    "                    return {RT}::DispatchResult::Replied({RT}::status_reply(reply, reply_caps, {ord}, VERSION, {RT}::Status::PermissionDenied));"
                );
                let _ = writeln!(o, "                }}");
            }
            let _ = writeln!(
                o,
                "                match {req}::decode_message(request, caps) {{"
            );
            let bind = if m.params.is_empty() { "_req" } else { "req" };
            let _ = writeln!(
                o,
                "                    ::core::result::Result::Ok({bind}) => match {call} {{"
            );
            let _ = writeln!(
                o,
                "                        {RT}::ReplyOrPark::Park => return {RT}::DispatchResult::Parked,"
            );
            if m.error.is_some() {
                let _ = writeln!(
                    o,
                    "                        {RT}::ReplyOrPark::Reply(::core::result::Result::Ok(rep)) => rep.encode_message(reply, reply_caps),"
                );
                let _ = writeln!(
                    o,
                    "                        {RT}::ReplyOrPark::Reply(::core::result::Result::Err(err)) => {RT}::encode_error_reply(reply, reply_caps, {ord}, VERSION, &err),"
                );
            } else {
                let _ = writeln!(
                    o,
                    "                        {RT}::ReplyOrPark::Reply(rep) => rep.encode_message(reply, reply_caps),"
                );
            }
            let _ = writeln!(o, "                    }},");
            let _ = writeln!(
                o,
                "                    ::core::result::Result::Err(e) => return {RT}::DispatchResult::Replied({RT}::status_reply(reply, reply_caps, {ord}, VERSION, {RT}::refusal(e))),"
            );
            let _ = writeln!(o, "                }}");
            let _ = writeln!(o, "            }}");
        }
        let _ = writeln!(
            o,
            "            _ => return {RT}::DispatchResult::Replied({RT}::status_reply(reply, reply_caps, ordinal, VERSION, {RT}::Status::UnknownMethod)),"
        );
        let _ = writeln!(o, "        }};");
        let _ = writeln!(o, "        {RT}::DispatchResult::Replied(match encoded {{");
        let _ = writeln!(o, "            ::core::result::Result::Ok(n) => n,");
        let _ = writeln!(
            o,
            "            ::core::result::Result::Err(_) => {RT}::status_reply(reply, reply_caps, ordinal, VERSION, {RT}::Status::ReplyTooLarge),"
        );
        let _ = writeln!(o, "        }})");
        let _ = writeln!(o, "    }}");
        self.out.push_str(&o);
    }
}

fn write_deprecated(out: &mut String, indent: &str, dep: Option<&Deprecation>) {
    let Some(dep) = dep else { return };
    match &dep.reason {
        Some(reason) => {
            let escaped = reason.replace('\\', "\\\\").replace('"', "\\\"");
            let _ = writeln!(out, "{indent}#[deprecated = \"{escaped}\"]");
        }
        None => {
            let _ = writeln!(out, "{indent}#[deprecated]");
        }
    }
}

fn scope_check_expr(m: &Method) -> Option<String> {
    let req: &ScopeExpr = m.requires.as_ref()?;
    let terms: Vec<String> = req
        .any_of
        .iter()
        .map(|conj| {
            let mask = conj
                .iter()
                .map(|id| format!("scope::{}", id.name.to_ascii_uppercase()))
                .collect::<Vec<_>>()
                .join(" | ");
            format!("caller.has({mask})")
        })
        .collect();
    Some(terms.join(" || "))
}
