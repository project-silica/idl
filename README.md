# idl

Silica's protocol definitions (`protocols/`), compiler (`idlc`), and `#![no_std]` zero-alloc runtime (`rt`). Depends on no other Silica repository. Full contract: [spec/IDL.md](../spec/IDL.md).

## Workspace Crates

| Crate | Role |
| --- | --- |
| `idlc` | `silica-idlc` compiler & CLI: lexer/parser (`parse.rs`), semantic checks (`check.rs`), additive/retirement compatibility checker (`compat.rs`), Rust generator (`rustgen.rs`), Markdown doc generator (`docgen.rs`), JSON schema exporter (`schemagen.rs`). |
| `protocols` | `silica-interfaces`: the protocol files as a crate. A build script generates from them with `idlc::build(&silica_interfaces::sources(&["silica/net/tcp.idl"]))`. |
| `rt` | `silica-idl-rt`: `#![no_std]`, zero `alloc`, zero `unsafe` wire codec (`codec.rs`), framing (`message.rs`), `Array` views (`array.rs`), `ClientCore`/`Transport` (`client.rs`), and `messages` fuzz target (`rt/fuzz/`). |

## Protocols (`protocols/`)

- `sample/echo.idl` — conformance & wire-vector test protocol
- `silica/audio/device.idl`, `silica/block/{device,partitions}.idl`, `silica/console/{port,terminal}.idl`, `silica/device/manager.idl`, `silica/display/device.idl`, `silica/entropy/{device,source}.idl`, `silica/input/device.idl`, `silica/fs/{directory,file,volumes}.idl`, `silica/log/reader.idl`, `silica/net/{device,tcp}.idl`, `silica/pkg/store.idl`, `silica/remote/session.idl`, `silica/system/{manager,slots}.idl`, `silica/watchdog/device.idl`

## Local Checks

```sh
cargo test --manifest-path idl/Cargo.toml                         # parse, layout, round_trip, wire_vectors, transport, versioning, docs, schema
./tools/check-protocols.sh                                        # check protocol compatibility against pinned main
./tools/fuzz.sh --repo idl --target messages                      # wire decoder & dispatch fuzzer
```

License: MIT OR Apache-2.0.
