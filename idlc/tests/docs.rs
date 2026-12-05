//! The generated reference page says everything a client or provider needs:
//! every method with its ordinal, parameters, results and error, every type
//! with its values, the common failures, and the Rust names to use.
use std::path::Path;

fn page() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocols/sample/echo.idl");
    let src = std::fs::read_to_string(&file).unwrap();
    let p = idlc::parse(&file, &src).unwrap();
    idlc::docgen::markdown(&p)
}

#[test]
fn every_method_type_and_failure_is_on_the_page() {
    let page = page();
    for want in [
        "# sample.Echo (version 1)",
        "### `echo` (ordinal 1)",
        "### `echo_records` (ordinal 2)",
        "### `echo_caps` (ordinal 3)",
        "Ordinal 4 is retired and never reused.",
        "| `records` | `array<Record>` |",
        "| `peer` | `option<endpoint<sample.Echo>>` |",
        "| `frame` | `cap<Frame>` |",
        "Fails with a value of `EchoError`",
        "### enum `EchoError` : `u32`",
        "| 2 | `too_many` | More records were given than the provider accepts. |",
        "### struct `Record`",
        "| `revoked` |",
        "| `unknown_method` |",
        "pub mod echo",
        "| `echo_records` | `client.echo_records(records)` | `EchoRecordsReply` | `EchoError` |",
        "| `echo` | `client.echo(data)` | `EchoReply` | `Infallible` |",
        "echo::dispatch(&mut server,",
        "pub struct EchoReply<'a> {",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum EchoError {",
        "impl<T: Transport<C>, C> From<T> for Client<T, C>;",
        "pub fn dispatch<C: ::silica_idl_rt::Capability, S: Server<C> + ?Sized, R: ::silica_idl_rt::ReplyBuf + ?Sized>(\n    server: &mut S,",
        ") -> usize;",
        "pub trait Server<C: ::silica_idl_rt::Capability> {",
        "fn echo_caps(&mut self, frame: C, peer: ::core::option::Option<C>, any: C) -> EchoCapsReply<C>;",
        "pub fn echo<'s>(&'s mut self, data: &'_ [u8])",
        "`CallError::Error(e)` is the method's own error",
        "the request's capability list by value",
    ] {
        assert!(page.contains(want), "the page lacks: {want}\n{page}");
    }
}

#[test]
fn the_documentation_of_the_source_is_carried_over_verbatim() {
    let page = page();
    assert!(page.contains("Fails with `empty` when no record is given and with"));
    assert!(page.contains("A record with one field of every non-capability type."));
}

#[test]
fn docgen_escapes_pipes_and_states_request_unknown_enum_rejection() {
    let src = "protocol t.Pipe version 1 {\n\
               /// Mode A | B.\n\
               enum Mode : u8 {\n\
                   /// First | second.\n\
                   one = 1,\n\
               }\n\
               struct S {\n\
                   /// Left | right.\n\
                   m: Mode,\n\
               }\n\
               run @1 (s: S) -> ();\n\
               }\n";
    let p = idlc::parse(Path::new("t/pipe.idl"), src).unwrap();
    let md = idlc::docgen::markdown(&p);
    assert!(md.contains(r"First \| second."), "{md}");
    assert!(md.contains(r"Left \| right."), "{md}");
    assert!(
        !md.contains("A receiver that meets a value it does not know keeps it as unknown; it is not an error."),
        "stale unknown-enum prose still present:\n{md}"
    );
    assert!(
        md.contains("`unknown_field`"),
        "Providing section must mention unknown_field:\n{md}"
    );
}
