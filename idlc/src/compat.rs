//! Evolution check between two versions of one protocol (`spec/IDL.md`
//! section 4): a new version may only
//! add. `silica-idlc check-compat <old> <new>` runs [`check_compat`].
//!
//! Rules, each a diagnostic with file, line and column:
//!
//! - The protocol name is unchanged. `version` never decreases and increases
//!   when anything other than doc comments changed.
//! - Every method, struct, enum and `reserved` ordinal of the old version is
//!   still there under the same name and kind, and the old items keep their
//!   relative order; new items may be inserted anywhere.
//! - A method keeps its ordinal and its `error`. A parameter list, result list
//!   or struct keeps its fields (name and type) as a prefix; appended fields
//!   need a default and may not carry a capability at any depth.
//! - An enum keeps its width and every variant's name and value, in the same
//!   relative order; new variants may be inserted anywhere.
//! - Doc comments may change freely.
//!
//! A retirement, the last step of a staged removal before the first `stable`
//! release (`silica-idlc check-compat --retire <old> <new>`, which runs
//! [`check_retirement`]), allows two things more: a method replaced by
//! `reserved` at its ordinal (a method removed without it is an error), and a
//! struct or enum removed. A protocol is retired whole by reserving every
//! method; its file stays, so its ordinals are never given to other methods
//! (`os/tools/check-protocols.sh` refuses a published file that is gone).

use std::path::Path;

use super::ast::{Enum, Field, Item, Protocol, ScopeExpr, Scopes, Span, Type, TypeKind};
use super::{Diagnostic, sorted};

struct Cx<'a> {
    old: &'a Protocol,
    new: &'a Protocol,
    /// A retirement ([`check_retirement`]): a method may be replaced by
    /// `reserved` at its ordinal, and a struct or enum removed.
    retire: bool,
    out: Vec<Diagnostic>,
}

impl Cx<'_> {
    /// A diagnostic about something present in the new file.
    fn at_new(&mut self, span: Span, message: String) {
        self.push(&self.new.file.clone(), span, message);
    }

    /// A diagnostic about something of the old file missing from the new.
    fn at_old(&mut self, span: Span, message: String) {
        let message = format!("{message} (in {})", self.new.file.display());
        self.push(&self.old.file.clone(), span, message);
    }

    fn push(&mut self, file: &Path, span: Span, message: String) {
        self.out.push(Diagnostic {
            file: file.to_path_buf(),
            span,
            message,
        });
    }
}

/// Every way `new` is not an additive evolution of `old`. Both must already
/// pass [`super::parse()`]. Empty means compatible. Sorted by file and position.
pub fn check_compat(old: &Protocol, new: &Protocol) -> Vec<Diagnostic> {
    compare(old, new, false)
}

/// [`check_compat`] for a retirement, the staged removal allowed before the
/// first stable release (`spec/ARCHITECTURE.md` section 4, `spec/IDL.md`
/// section 4): as well as additive changes, a method may be replaced by
/// `reserved` at its ordinal (it must be: the ordinal is never used again),
/// and a struct or enum no longer used may go. Everything else is checked
/// as in [`check_compat`], so nothing else changes unchecked beside it.
pub fn check_retirement(old: &Protocol, new: &Protocol) -> Vec<Diagnostic> {
    compare(old, new, true)
}

fn compare(old: &Protocol, new: &Protocol, retire: bool) -> Vec<Diagnostic> {
    let mut cx = Cx {
        old,
        new,
        retire,
        out: Vec::new(),
    };
    let (on, nn) = (old.name.to_string(), new.name.to_string());
    if on != nn {
        cx.at_new(
            new.name.span(),
            format!("protocol renamed from `{on}` to `{nn}`"),
        );
        return sorted(cx.out);
    }
    items(&mut cx);
    let (ov, nv) = (old.version.value, new.version.value);
    if nv < ov {
        cx.at_new(
            new.version.span,
            format!("version decreased from {ov} to {nv}"),
        );
    } else if nv == ov && !same_ignoring_docs(old, new) {
        cx.at_new(
            new.version.span,
            format!("additive change without a version increment (still {nv})"),
        );
    }
    sorted(cx.out)
}

/// Identity of an item across versions: kind and name, or the ordinal of a
/// `reserved` item.
#[derive(PartialEq, Eq)]
enum Key<'a> {
    Named(&'a str),
    Reserved(u64),
    Scopes,
}

fn key(i: &Item) -> Key<'_> {
    match i {
        Item::Reserved(r) => Key::Reserved(r.ordinal.value),
        Item::Scopes(_) => Key::Scopes,
        _ => Key::Named(&i.name().expect("named item").name),
    }
}

fn kind(i: &Item) -> &'static str {
    match i {
        Item::Method(_) => "method",
        Item::Reserved(_) => "reserved ordinal",
        Item::Struct(_) => "struct",
        Item::Enum(_) => "enum",
        Item::Scopes(_) => "scopes block",
    }
}

fn item_span(i: &Item) -> Span {
    match i {
        Item::Reserved(r) => r.ordinal.span,
        Item::Scopes(s) => s.span,
        _ => i.name().expect("named item").span,
    }
}

fn label(i: &Item) -> String {
    match i {
        Item::Reserved(r) => format!("reserved @{}", r.ordinal.value),
        Item::Scopes(_) => "scopes".into(),
        _ => format!("{} `{}`", kind(i), i.name().expect("named item").name),
    }
}

fn items(cx: &mut Cx<'_>) {
    let (old, new) = (cx.old, cx.new);
    let mut last: Option<(usize, &Item)> = None;
    for oi in &old.items {
        let Some((ni_idx, ni)) = new
            .items
            .iter()
            .enumerate()
            .find(|(_, n)| key(n) == key(oi))
        else {
            match oi {
                // Retired: its ordinal stays reserved, for good.
                Item::Method(m) if cx.retire => {
                    let o = m.ordinal.value;
                    if !new.reserved().any(|r| r.ordinal.value == o) {
                        cx.at_old(
                            item_span(oi),
                            format!(
                                "method `{}` retired without `reserved @{o};`: a retired method must reserve its ordinal",
                                m.name.name
                            ),
                        );
                    }
                }
                Item::Struct(_) | Item::Enum(_) if cx.retire => {}
                _ => cx.at_old(item_span(oi), format!("{} removed", label(oi))),
            }
            continue;
        };
        if std::mem::discriminant(oi) != std::mem::discriminant(ni) {
            cx.at_new(
                item_span(ni),
                format!("{} changed to a {}", label(oi), kind(ni)),
            );
            continue;
        }
        if let Some((prev_idx, prev)) = last
            && ni_idx < prev_idx
        {
            cx.at_new(
                item_span(ni),
                format!("{} moved before {}", label(ni), label(prev)),
            );
        }
        last = Some((ni_idx, ni));
        match (oi, ni) {
            (Item::Method(o), Item::Method(n)) => {
                if o.ordinal.value != n.ordinal.value {
                    cx.at_new(
                        n.ordinal.span,
                        format!(
                            "ordinal of method `{}` changed from {} to {}",
                            n.name.name, o.ordinal.value, n.ordinal.value
                        ),
                    );
                }
                let (oe, ne) = (
                    o.error.as_ref().map(|e| e.name.as_str()),
                    n.error.as_ref().map(|e| e.name.as_str()),
                );
                if oe != ne {
                    let span = n.error.as_ref().map_or(n.name.span, |e| e.span);
                    cx.at_new(
                        span,
                        format!(
                            "error of method `{}` changed from {} to {}",
                            n.name.name,
                            oe.map_or("none".into(), |e| format!("`{e}`")),
                            ne.map_or("none".into(), |e| format!("`{e}`")),
                        ),
                    );
                }
                if !same_requires(&o.requires, &n.requires) {
                    let span = n.requires.as_ref().map_or(n.name.span, |r| r.span);
                    cx.at_new(
                        span,
                        format!("required scopes of method `{}` changed", n.name.name),
                    );
                }
                let what = format!("parameters of method `{}`", n.name.name);
                fields(cx, &o.params, &n.params, &what, n.name.span);
                let what = format!("results of method `{}`", n.name.name);
                fields(cx, &o.results, &n.results, &what, n.name.span);
            }
            (Item::Struct(o), Item::Struct(n)) => {
                let what = format!("fields of struct `{}`", n.name.name);
                fields(cx, &o.fields, &n.fields, &what, n.name.span);
            }
            (Item::Enum(o), Item::Enum(n)) => enumeration(cx, o, n),
            (Item::Scopes(o), Item::Scopes(n)) => scopes(cx, o, n),
            _ => {}
        }
    }
}

fn fields(cx: &mut Cx<'_>, old: &[Field], new: &[Field], what: &str, owner: Span) {
    for (i, of) in old.iter().enumerate() {
        let Some(nf) = new.get(i) else {
            cx.at_new(owner, format!("{what}: field `{}` removed", of.name.name));
            continue;
        };
        if of.name.name != nf.name.name {
            let message = if let Some(j) = new.iter().position(|f| f.name.name == of.name.name) {
                format!(
                    "{what}: field `{}` moved from position {} to {}",
                    of.name.name,
                    i + 1,
                    j + 1
                )
            } else if old.iter().any(|f| f.name.name == nf.name.name) {
                format!(
                    "{what}: field `{}` at position {} replaced by `{}`",
                    of.name.name,
                    i + 1,
                    nf.name.name
                )
            } else {
                format!(
                    "{what}: field `{}` renamed to `{}`",
                    of.name.name, nf.name.name
                )
            };
            cx.at_new(nf.name.span, message);
        } else if !same_type(&of.ty, &nf.ty) {
            cx.at_new(
                nf.ty.span,
                format!(
                    "{what}: type of field `{}` changed from `{}` to `{}`",
                    nf.name.name,
                    type_str(&of.ty),
                    type_str(&nf.ty)
                ),
            );
        }
    }
    for nf in new.iter().skip(old.len()) {
        if carries_cap(cx.new, &nf.ty, 0) {
            cx.at_new(
                nf.ty.span,
                format!(
                    "{what}: appended field `{}` of type `{}` can carry a capability, which an older peer cannot skip (spec/IDL.md section 4)",
                    nf.name.name,
                    type_str(&nf.ty)
                ),
            );
        } else if !has_default(cx.new, &nf.ty, 0) {
            cx.at_new(
                nf.ty.span,
                format!(
                    "{what}: appended field `{}` of type `{}` has no default (spec/IDL.md section 4)",
                    nf.name.name,
                    type_str(&nf.ty)
                ),
            );
        }
    }
}

fn scopes(cx: &mut Cx<'_>, o: &Scopes, n: &Scopes) {
    for os in &o.entries {
        let Some(ns) = n.entries.iter().find(|s| s.name.name == os.name.name) else {
            cx.at_old(os.name.span, format!("scope `{}` removed", os.name.name));
            continue;
        };
        if os.bit.value != ns.bit.value {
            cx.at_new(
                ns.bit.span,
                format!(
                    "bit of scope `{}` changed from {} to {}",
                    ns.name.name, os.bit.value, ns.bit.value
                ),
            );
        }
    }
}

fn same_requires(a: &Option<ScopeExpr>, b: &Option<ScopeExpr>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.any_of.len() == y.any_of.len()
                && x.any_of.iter().zip(&y.any_of).all(|(xc, yc)| {
                    xc.len() == yc.len() && xc.iter().zip(yc).all(|(xi, yi)| xi.name == yi.name)
                })
        }
        _ => false,
    }
}

fn enumeration(cx: &mut Cx<'_>, o: &Enum, n: &Enum) {
    if o.width != n.width {
        cx.at_new(
            n.width_span,
            format!(
                "width of enum `{}` changed from {} to {}",
                n.name.name,
                o.width.as_str(),
                n.width.as_str()
            ),
        );
    }
    let mut last: Option<(usize, &str)> = None;
    for ov in &o.variants {
        let Some((idx, nv)) = n
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name.name == ov.name.name)
        else {
            cx.at_old(
                ov.name.span,
                format!(
                    "variant `{}` of enum `{}` removed",
                    ov.name.name, o.name.name
                ),
            );
            continue;
        };
        if ov.value.value != nv.value.value {
            cx.at_new(
                nv.value.span,
                format!(
                    "value of variant `{}` of enum `{}` changed from {} to {}",
                    nv.name.name, n.name.name, ov.value.value, nv.value.value
                ),
            );
        }
        if let Some((prev_idx, prev)) = last
            && idx < prev_idx
        {
            cx.at_new(
                nv.name.span,
                format!(
                    "variant `{}` of enum `{}` moved before `{prev}`",
                    nv.name.name, n.name.name
                ),
            );
        }
        last = Some((idx, &nv.name.name));
    }
    if !o.variants.iter().any(|v| v.value.value == 0) {
        for nv in &n.variants {
            if nv.value.value == 0 && !o.variants.iter().any(|ov| ov.name.name == nv.name.name) {
                cx.at_new(
                    nv.value.span,
                    format!(
                        "variant `{}` of enum `{}` cannot add value 0 to an existing enum that had no 0 variant (trailing-default omission breaks older peers)",
                        nv.name.name, n.name.name
                    ),
                );
            }
        }
    }
}

/// Whether a value of type `ty` can reference a capability (`cap`, `cap<T>`,
/// `endpoint<P>`), at any depth. An older decoder skips an unknown field's
/// bytes but not the capabilities they index, so such a field cannot be
/// appended (`spec/IDL_RATIONALE.md` section 3).
fn carries_cap(p: &Protocol, ty: &Type, depth: u32) -> bool {
    if depth > 64 {
        return true;
    }
    match &ty.kind {
        TypeKind::Cap(_) | TypeKind::Endpoint(_) => true,
        TypeKind::Array(t) | TypeKind::Option(t) => carries_cap(p, t, depth + 1),
        TypeKind::Named(id) => match p.item(&id.name) {
            Some(Item::Struct(s)) => s.fields.iter().any(|f| carries_cap(p, &f.ty, depth + 1)),
            _ => false,
        },
        _ => false,
    }
}

/// Whether an absent field of type `ty` has a default (`spec/IDL.md`
/// section 4). `depth` bounds the walk; the parser already rejects recursive
/// structs.
fn has_default(p: &Protocol, ty: &Type, depth: u32) -> bool {
    if depth > 64 {
        return false;
    }
    match &ty.kind {
        TypeKind::U8
        | TypeKind::U16
        | TypeKind::U32
        | TypeKind::U64
        | TypeKind::I8
        | TypeKind::I16
        | TypeKind::I32
        | TypeKind::I64
        | TypeKind::Bool
        | TypeKind::String
        | TypeKind::Bytes
        | TypeKind::Array(_)
        | TypeKind::Option(_) => true,
        TypeKind::Cap(_) | TypeKind::Endpoint(_) => false,
        TypeKind::Named(id) => match p.item(&id.name) {
            Some(Item::Enum(e)) => e.variants.iter().any(|v| v.value.value == 0),
            Some(Item::Struct(s)) => s.fields.iter().all(|f| has_default(p, &f.ty, depth + 1)),
            _ => false,
        },
    }
}

/// Type equality as written, ignoring positions. Named types compare by
/// name; the named items themselves are compared as items.
fn same_type(a: &Type, b: &Type) -> bool {
    match (&a.kind, &b.kind) {
        (TypeKind::Array(x), TypeKind::Array(y)) | (TypeKind::Option(x), TypeKind::Option(y)) => {
            same_type(x, y)
        }
        (TypeKind::Named(x), TypeKind::Named(y)) => x.name == y.name,
        (TypeKind::Endpoint(x), TypeKind::Endpoint(y)) => x.to_string() == y.to_string(),
        (x, y) => x == y,
    }
}

fn type_str(t: &Type) -> String {
    match &t.kind {
        TypeKind::U8 => "u8".into(),
        TypeKind::U16 => "u16".into(),
        TypeKind::U32 => "u32".into(),
        TypeKind::U64 => "u64".into(),
        TypeKind::I8 => "i8".into(),
        TypeKind::I16 => "i16".into(),
        TypeKind::I32 => "i32".into(),
        TypeKind::I64 => "i64".into(),
        TypeKind::Bool => "bool".into(),
        TypeKind::String => "string".into(),
        TypeKind::Bytes => "bytes".into(),
        TypeKind::Array(x) => format!("array<{}>", type_str(x)),
        TypeKind::Option(x) => format!("option<{}>", type_str(x)),
        TypeKind::Cap(None) => "cap".into(),
        TypeKind::Cap(Some(o)) => format!("cap<{}>", o.as_str()),
        TypeKind::Endpoint(p) => format!("endpoint<{p}>"),
        TypeKind::Named(id) => id.name.clone(),
    }
}

/// Whether two versions differ only in doc comments (and positions).
fn same_ignoring_docs(a: &Protocol, b: &Protocol) -> bool {
    a.items.len() == b.items.len()
        && a.items.iter().zip(&b.items).all(|(x, y)| match (x, y) {
            (Item::Method(x), Item::Method(y)) => {
                x.name.name == y.name.name
                    && x.ordinal.value == y.ordinal.value
                    && x.error.as_ref().map(|e| &e.name) == y.error.as_ref().map(|e| &e.name)
                    && same_requires(&x.requires, &y.requires)
                    && x.deprecated.as_ref().map(|d| &d.reason)
                        == y.deprecated.as_ref().map(|d| &d.reason)
                    && same_fields(&x.params, &y.params)
                    && same_fields(&x.results, &y.results)
            }
            (Item::Reserved(x), Item::Reserved(y)) => x.ordinal.value == y.ordinal.value,
            (Item::Scopes(x), Item::Scopes(y)) => {
                x.entries.len() == y.entries.len()
                    && x.entries
                        .iter()
                        .zip(&y.entries)
                        .all(|(a, b)| a.name.name == b.name.name && a.bit.value == b.bit.value)
            }
            (Item::Struct(x), Item::Struct(y)) => {
                x.name.name == y.name.name && same_fields(&x.fields, &y.fields)
            }
            (Item::Enum(x), Item::Enum(y)) => {
                x.name.name == y.name.name
                    && x.width == y.width
                    && x.variants.len() == y.variants.len()
                    && x.variants
                        .iter()
                        .zip(&y.variants)
                        .all(|(v, w)| v.name.name == w.name.name && v.value.value == w.value.value)
            }
            _ => false,
        })
}

fn same_fields(a: &[Field], b: &[Field]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name.name == y.name.name && same_type(&x.ty, &y.ty))
}
