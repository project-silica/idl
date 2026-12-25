use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Int {
    pub value: u64,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PName {
    pub segments: Vec<Ident>,
}

impl PName {
    pub fn span(&self) -> Span {
        self.segments[0].span
    }
}

impl fmt::Display for PName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.segments.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            f.write_str(&s.name)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protocol {
    pub file: PathBuf,
    pub name: PName,
    pub version: Int,
    pub items: Vec<Item>,
}

impl Protocol {
    pub fn item(&self, name: &str) -> Option<&Item> {
        self.items
            .iter()
            .find(|i| i.name().is_some_and(|n| n.name == name))
    }

    pub fn methods(&self) -> impl Iterator<Item = &Method> {
        self.items.iter().filter_map(|i| match i {
            Item::Method(m) => Some(m),
            _ => None,
        })
    }

    pub fn structs(&self) -> impl Iterator<Item = &Struct> {
        self.items.iter().filter_map(|i| match i {
            Item::Struct(s) => Some(s),
            _ => None,
        })
    }

    pub fn enums(&self) -> impl Iterator<Item = &Enum> {
        self.items.iter().filter_map(|i| match i {
            Item::Enum(e) => Some(e),
            _ => None,
        })
    }

    pub fn reserved(&self) -> impl Iterator<Item = &Reserved> {
        self.items.iter().filter_map(|i| match i {
            Item::Reserved(r) => Some(r),
            _ => None,
        })
    }

    pub fn scopes(&self) -> impl Iterator<Item = &Scopes> {
        self.items.iter().filter_map(|i| match i {
            Item::Scopes(s) => Some(s),
            _ => None,
        })
    }

    pub fn scope_entries(&self) -> impl Iterator<Item = &Scope> {
        self.scopes().flat_map(|s| s.entries.iter())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Method(Method),
    Reserved(Reserved),
    Struct(Struct),
    Enum(Enum),
    Scopes(Scopes),
}

impl Item {
    pub fn name(&self) -> Option<&Ident> {
        match self {
            Item::Method(m) => Some(&m.name),
            Item::Reserved(_) | Item::Scopes(_) => None,
            Item::Struct(s) => Some(&s.name),
            Item::Enum(e) => Some(&e.name),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scopes {
    pub span: Span,
    pub entries: Vec<Scope>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub name: Ident,
    pub bit: Int,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeExpr {
    pub span: Span,
    pub any_of: Vec<Vec<Ident>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deprecation {
    pub span: Span,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Method {
    pub name: Ident,
    pub ordinal: Int,
    pub params: Vec<Field>,
    pub results: Vec<Field>,
    pub error: Option<Ident>,
    pub requires: Option<ScopeExpr>,
    pub deprecated: Option<Deprecation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reserved {
    pub ordinal: Int,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Struct {
    pub name: Ident,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enum {
    pub name: Ident,
    pub width: Width,
    pub width_span: Span,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    U8,
    U16,
    U32,
}

impl Width {
    pub fn max(self) -> u64 {
        match self {
            Width::U8 => u8::MAX.into(),
            Width::U16 => u16::MAX.into(),
            Width::U32 => u32::MAX.into(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Width::U8 => "u8",
            Width::U16 => "u16",
            Width::U32 => "u32",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: Ident,
    pub value: Int,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: Ident,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKind {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    Bool,
    String,
    Bytes,
    Array(Box<Type>),
    Option(Box<Type>),
    Cap(Option<ObjType>),
    Endpoint(PName),
    Named(Ident),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjType {
    Untyped,
    CapSpace,
    Thread,
    AddressSpace,
    Frame,
    Endpoint,
    Notification,
    SchedContext,
    Hw,
    Vcpu,
}

impl ObjType {
    pub const ALL: [ObjType; 10] = [
        ObjType::Untyped,
        ObjType::CapSpace,
        ObjType::Thread,
        ObjType::AddressSpace,
        ObjType::Frame,
        ObjType::Endpoint,
        ObjType::Notification,
        ObjType::SchedContext,
        ObjType::Hw,
        ObjType::Vcpu,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ObjType::Untyped => "Untyped",
            ObjType::CapSpace => "CapSpace",
            ObjType::Thread => "Thread",
            ObjType::AddressSpace => "AddressSpace",
            ObjType::Frame => "Frame",
            ObjType::Endpoint => "Endpoint",
            ObjType::Notification => "Notification",
            ObjType::SchedContext => "SchedContext",
            ObjType::Hw => "Hw",
            ObjType::Vcpu => "Vcpu",
        }
    }

    pub fn from_name(s: &str) -> Option<ObjType> {
        ObjType::ALL.into_iter().find(|o| o.as_str() == s)
    }
}
