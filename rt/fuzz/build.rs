//! Generates the sample protocol (`protocols/sample/echo.idl`, which uses
//! every construct of the IDL) into `OUT_DIR` with the compiler itself, so
//! the fuzz target decodes exactly what generated code decodes.

fn main() {
    idlc::build(&silica_interfaces::sources(&["sample/echo.idl"]));
}
