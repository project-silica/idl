use std::path::Path;

#[test]
fn schema_json_emits_protocols_types_methods_and_escapes() {
    let src = r#"
/// Sample "quoted"\path protocol.
protocol sample.Demo version 2 {
    enum Error : u32 {
        bad_arg = 1,
    }
    struct Item {
        name: string,
        data: option<bytes>,
    }
    ping @1 (items: array<Item>, frame: cap<Frame>) -> (ok: bool) error Error;
    reserved @2;
}
"#;
    let p = idlc::parse(Path::new("sample/demo.idl"), src).expect("parse");
    let json = idlc::schemagen::json(&[p]);
    assert!(json.starts_with("{\"schema_version\":1,\"protocols\":[{"));
    assert!(json.contains("\"name\":\"sample.Demo\""));
    assert!(json.contains("\"version\":2"));
    assert!(json.contains("\"doc\":\"Sample \\\"quoted\\\"\\\\path protocol.\""));
    assert!(json.contains("\"name\":\"bad_arg\",\"value\":1"));
    assert!(json.contains("\"type\":\"array<Item>\""));
    assert!(json.contains("\"type\":\"cap<Frame>\""));
    assert!(json.contains("\"type\":\"option<bytes>\""));
    assert!(json.contains("\"error\":\"Error\""));
    assert!(json.contains("\"reserved\":[2]"));
}

#[test]
fn schema_json_loads_all_published_protocols() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocols");
    let mut files = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "idl") {
                out.push(p);
            }
        }
    }
    walk(&root, &mut files);
    files.sort();
    let ps = idlc::load(&files).expect("all protocols compile");
    let json = idlc::schemagen::json(&ps);
    assert!(json.contains("\"silica.log.Reader\""));
    assert!(json.contains("\"silica.system.Manager\""));
    assert!(json.contains("\"silica.remote.Session\""));
    assert!(json.contains("\"silica.net.Tcp\""));
}
