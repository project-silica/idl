//! Machine-readable JSON schema export for compiled IDL protocols.
//!
//! Zero external dependencies: emits deterministic, compact JSON describing
//! each protocol's name, version, documentation, enums, structs, methods
//! (with ordinals, typed parameters/results, and error enums), and reserved
//! ordinals for autonomous CLI and agent introspection (`silica-idlc schema`).

use super::ast::{Enum, Field, Method, Protocol, Struct, Type, TypeKind};
use std::fmt::Write as _;

/// Render a compiled set of protocols as a deterministic JSON schema document.
pub fn json(protocols: &[Protocol]) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":1,\"protocols\":[");
    for (i, p) in protocols.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_protocol(&mut out, p);
    }
    out.push_str("]}\n");
    out
}

/// Render one compiled protocol as a JSON object.
pub fn protocol_json(p: &Protocol) -> String {
    let mut out = String::new();
    write_protocol(&mut out, p);
    out
}

fn write_protocol(out: &mut String, p: &Protocol) {
    out.push_str("{\"name\":");
    write_str(out, &p.name.to_string());
    let _ = write!(out, ",\"version\":{}", p.version.value);
    out.push_str(",\"doc\":");
    write_docs(out, &p.docs);
    out.push_str(",\"scopes\":[");
    for (i, s) in p.scope_entries().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        write_str(out, &s.name.name);
        let _ = write!(out, ",\"bit\":{}", s.bit.value);
        out.push_str(",\"doc\":");
        write_docs(out, &s.docs);
        out.push('}');
    }
    out.push_str("],\"enums\":[");
    for (i, e) in p.enums().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_enum(out, e);
    }
    out.push_str("],\"structs\":[");
    for (i, s) in p.structs().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_struct(out, s);
    }
    out.push_str("],\"methods\":[");
    for (i, m) in p.methods().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_method(out, m);
    }
    out.push_str("],\"reserved\":[");
    for (i, r) in p.reserved().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{}", r.ordinal.value);
    }
    out.push_str("]}");
}

fn write_enum(out: &mut String, e: &Enum) {
    out.push_str("{\"name\":");
    write_str(out, &e.name.name);
    out.push_str(",\"width\":");
    write_str(out, e.width.as_str());
    out.push_str(",\"doc\":");
    write_docs(out, &e.docs);
    out.push_str(",\"variants\":[");
    for (i, v) in e.variants.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        write_str(out, &v.name.name);
        let _ = write!(out, ",\"value\":{}", v.value.value);
        out.push_str(",\"doc\":");
        write_docs(out, &v.docs);
        out.push('}');
    }
    out.push_str("]}");
}

fn write_struct(out: &mut String, s: &Struct) {
    out.push_str("{\"name\":");
    write_str(out, &s.name.name);
    out.push_str(",\"doc\":");
    write_docs(out, &s.docs);
    out.push_str(",\"fields\":");
    write_fields(out, &s.fields);
    out.push('}');
}

fn write_method(out: &mut String, m: &Method) {
    out.push_str("{\"name\":");
    write_str(out, &m.name.name);
    let _ = write!(out, ",\"ordinal\":{}", m.ordinal.value);
    out.push_str(",\"doc\":");
    write_docs(out, &m.docs);
    out.push_str(",\"params\":");
    write_fields(out, &m.params);
    out.push_str(",\"results\":");
    write_fields(out, &m.results);
    out.push_str(",\"error\":");
    match &m.error {
        Some(e) => write_str(out, &e.name),
        None => out.push_str("null"),
    }
    out.push_str(",\"requires\":");
    match &m.requires {
        Some(req) => {
            out.push('[');
            for (i, conj) in req.any_of.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                for (j, id) in conj.iter().enumerate() {
                    if j > 0 {
                        out.push(',');
                    }
                    write_str(out, &id.name);
                }
                out.push(']');
            }
            out.push(']');
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"deprecated\":");
    match &m.deprecated {
        Some(dep) => write_str(out, dep.reason.as_deref().unwrap_or("")),
        None => out.push_str("null"),
    }
    out.push('}');
}

fn write_fields(out: &mut String, fs: &[Field]) {
    out.push('[');
    for (i, f) in fs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        write_str(out, &f.name.name);
        out.push_str(",\"type\":");
        write_str(out, &ty(&f.ty));
        out.push_str(",\"doc\":");
        write_docs(out, &f.docs);
        out.push('}');
    }
    out.push(']');
}

fn ty(t: &Type) -> String {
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
        TypeKind::Array(e) => format!("array<{}>", ty(e)),
        TypeKind::Option(e) => format!("option<{}>", ty(e)),
        TypeKind::Cap(None) => "cap".into(),
        TypeKind::Cap(Some(o)) => format!("cap<{}>", o.as_str()),
        TypeKind::Endpoint(p) => format!("endpoint<{p}>"),
        TypeKind::Named(n) => n.name.clone(),
    }
}

fn write_docs(out: &mut String, lines: &[String]) {
    let joined: String = lines
        .iter()
        .map(|l| l.trim())
        .collect::<Vec<_>>()
        .join("\n");
    write_str(out, &joined);
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
