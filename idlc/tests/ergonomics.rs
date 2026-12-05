//! End-to-end tests for IDL v2 codegen ergonomics (M4-03):
//! - `scopes`, `requires`, `deprecated`, `Status::PermissionDenied`
//! - `Caller` badge and `ReplyOrPark` in `dispatch_with_caller` / `dispatch_scoped`
//! - `NoCap` `Array<'a, T>` (zero `<C>` generic parameter)
//! - `encoded_len()` exactness including trailing-default omission
//! - `TypedEndpoint<C>` zero-cost protocol tagging
//! - `BorrowedClient<'b, T, C>` buffer-decoupled client

use std::path::Path;

use silica_idl_rt::{
    Array, CallError, Caller, CapList, Capability, DispatchResult, MAX_MESSAGE, ReplyOrPark,
    Status, Transport, TransportError,
};

include!(concat!(env!("OUT_DIR"), "/ergonomics/test_vault.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cap(u32);

impl Capability for Cap {
    fn object_type(&self) -> Option<&str> {
        Some("Endpoint")
    }
}

struct VaultImpl {
    park_watch: bool,
    last_caller: u64,
}

impl vault::Server<Cap> for VaultImpl {
    fn get(&mut self, key: &str) -> Result<vault::GetReply, vault::VaultError> {
        if key == "ok" {
            Ok(vault::GetReply { val: 42 })
        } else {
            Err(vault::VaultError::NotFound)
        }
    }

    fn put(&mut self, _key: &str, _val: u64) -> vault::PutReply {
        vault::PutReply {}
    }

    fn legacy_get(&mut self, _key: &str) -> vault::LegacyGetReply {
        vault::LegacyGetReply { val: 7 }
    }

    fn list<'a>(&'a mut self, entries: Array<'a, vault::Entry<'a>>) -> vault::ListReply<'a> {
        vault::ListReply { entries }
    }

    fn watch(&mut self, since: u64) -> vault::WatchReply {
        vault::WatchReply { seq: since + 1 }
    }
}

impl vault::CallerServer<Cap> for VaultImpl {
    fn get(
        &mut self,
        caller: Caller,
        key: &str,
    ) -> ReplyOrPark<Result<vault::GetReply, vault::VaultError>> {
        self.last_caller = caller.badge();
        ReplyOrPark::Reply(vault::Server::get(self, key))
    }

    fn put(&mut self, caller: Caller, key: &str, val: u64) -> ReplyOrPark<vault::PutReply> {
        self.last_caller = caller.badge();
        ReplyOrPark::Reply(vault::Server::put(self, key, val))
    }

    fn legacy_get(&mut self, caller: Caller, key: &str) -> ReplyOrPark<vault::LegacyGetReply> {
        self.last_caller = caller.badge();
        ReplyOrPark::Reply(vault::Server::legacy_get(self, key))
    }

    fn list<'a>(
        &'a mut self,
        caller: Caller,
        entries: Array<'a, vault::Entry<'a>>,
    ) -> ReplyOrPark<vault::ListReply<'a>> {
        self.last_caller = caller.badge();
        ReplyOrPark::Reply(vault::Server::list(self, entries))
    }

    fn watch(&mut self, caller: Caller, since: u64) -> ReplyOrPark<vault::WatchReply> {
        self.last_caller = caller.badge();
        if self.park_watch {
            ReplyOrPark::Park
        } else {
            ReplyOrPark::Reply(vault::WatchReply { seq: since + 1 })
        }
    }
}

struct ScopedLoopback {
    server: VaultImpl,
    caller: Caller,
}

impl Transport<Cap> for ScopedLoopback {
    type Message = silica_idl_rt::Inline;
    fn message() -> silica_idl_rt::Inline {
        silica_idl_rt::Inline::new()
    }
    fn call(
        &mut self,
        message: &mut [u8],
        len: usize,
        caps: CapList<Cap>,
        reply_caps: &mut CapList<Cap>,
    ) -> Result<usize, TransportError> {
        let mut req = [0u8; MAX_MESSAGE];
        req[..len].copy_from_slice(&message[..len]);
        let n = vault::dispatch_scoped(
            &mut self.server,
            self.caller,
            &req[..len],
            caps,
            message,
            reply_caps,
        );
        Ok(n)
    }
}

#[test]
fn scopes_and_permission_denied_enforced() {
    assert_eq!(vault::scope::READ, 1);
    assert_eq!(vault::scope::WRITE, 2);
    assert_eq!(vault::scope::ADMIN, 4);

    // Caller with no scopes is refused with PermissionDenied on `get`.
    let mut client = vault::Client::from(ScopedLoopback {
        server: VaultImpl {
            park_watch: false,
            last_caller: 0,
        },
        caller: Caller::new(0),
    });
    assert_eq!(
        client.get("ok"),
        Err(CallError::Transport(TransportError::PermissionDenied))
    );

    // Caller with READ can `get` but cannot `put` (needs READ & WRITE or ADMIN).
    client.core.transport.caller = Caller::new(vault::scope::READ);
    assert_eq!(client.get("ok"), Ok(vault::GetReply { val: 42 }));
    assert_eq!(
        client.put("ok", 1),
        Err(CallError::Transport(TransportError::PermissionDenied))
    );

    // Caller with WRITE alone still cannot `put` (needs READ & WRITE).
    client.core.transport.caller = Caller::new(vault::scope::WRITE);
    assert_eq!(
        client.put("ok", 1),
        Err(CallError::Transport(TransportError::PermissionDenied))
    );

    // Caller with READ | WRITE can `put`.
    client.core.transport.caller = Caller::new(vault::scope::READ | vault::scope::WRITE);
    assert_eq!(client.put("ok", 1), Ok(vault::PutReply {}));

    // Caller with ADMIN satisfies both `read | admin` and `read & write | admin`.
    client.core.transport.caller = Caller::new(vault::scope::ADMIN);
    assert_eq!(client.get("ok"), Ok(vault::GetReply { val: 42 }));
    assert_eq!(client.put("ok", 2), Ok(vault::PutReply {}));
}

#[test]
fn caller_server_and_reply_or_park() {
    let mut server = VaultImpl {
        park_watch: true,
        last_caller: 0,
    };
    let mut req = [0u8; 64];
    let mut caps: CapList<Cap> = CapList::new();
    let n = vault::WatchRequest { since: 10 }
        .encode_message(&mut req, &mut caps)
        .unwrap();

    // Denied caller gets Replied(16) with Status::PermissionDenied, not Parked.
    let mut rep = [0u8; 64];
    let mut rcaps = CapList::new();
    let res = vault::dispatch_with_caller(
        &mut server,
        Caller::new(0),
        &req[..n],
        CapList::new(),
        &mut rep,
        &mut rcaps,
    );
    assert_eq!(res, DispatchResult::Replied(16));
    let hdr = silica_idl_rt::Header::decode(&rep[..16]).unwrap();
    assert_eq!(hdr.status, Status::PermissionDenied);
    assert_eq!(server.last_caller, 0);

    // Authorized caller parks when handler returns ReplyOrPark::Park.
    let badge = vault::scope::READ | (0xABCD << 16);
    let res = vault::dispatch_with_caller(
        &mut server,
        Caller::new(badge),
        &req[..n],
        CapList::new(),
        &mut rep,
        &mut rcaps,
    );
    assert_eq!(res, DispatchResult::Parked);
    assert_eq!(res.replied_len(), None);
    assert_eq!(server.last_caller, badge);

    // Non-parking handler replies normally.
    server.park_watch = false;
    let res = vault::dispatch_with_caller(
        &mut server,
        Caller::new(badge),
        &req[..n],
        CapList::new(),
        &mut rep,
        &mut rcaps,
    );
    let rlen = res.replied_len().expect("replied");
    let decoded = vault::WatchReply::decode_message(&rep[..rlen], rcaps).unwrap();
    assert_eq!(decoded, vault::WatchReply { seq: 11 });
}

#[test]
fn borrowed_client_is_small_and_works() {
    assert!(core::mem::size_of::<vault::BorrowedClient<'_, (), Cap>>() < 64);
    let mut buf = [0u8; MAX_MESSAGE];
    let mut client = vault::BorrowedClient::new(
        ScopedLoopback {
            server: VaultImpl {
                park_watch: false,
                last_caller: 0,
            },
            caller: Caller::new(vault::scope::READ),
        },
        &mut buf,
    );
    let items = [
        vault::Entry { key: "a", val: 1 },
        vault::Entry { key: "b", val: 2 },
    ];
    let reply = client.list(Array::new(&items)).unwrap();
    let got: Vec<vault::Entry<'_>> = reply.entries.iter().collect();
    assert_eq!(got, items);
}

#[test]
fn typed_endpoint_is_zero_cost() {
    assert_eq!(
        core::mem::size_of::<vault::TypedEndpoint<Cap>>(),
        core::mem::size_of::<Cap>()
    );
    let ep = vault::TypedEndpoint::new(Cap(99));
    assert_eq!(ep.as_cap(), &Cap(99));
    assert_eq!(ep.object_type(), Some("Endpoint"));
    assert_eq!(ep.into_inner(), Cap(99));
}

#[test]
fn encoded_len_matches_wire_bytes() {
    let items = [
        vault::Entry { key: "k1", val: 0 },
        vault::Entry { key: "", val: 0 },
    ];
    let req = vault::ListRequest {
        entries: Array::new(&items),
    };
    let expected = req.encoded_len();
    let mut buf = [0u8; 256];
    let mut caps: CapList<Cap> = CapList::new();
    let actual = req.encode_message(&mut buf, &mut caps).unwrap();
    assert_eq!(expected, actual);

    // Trailing-default omission: key="" and val=0 => empty field list (4-byte length = 0).
    let empty_put = vault::PutRequest { key: "", val: 0 };
    let expected_empty = empty_put.encoded_len();
    let actual_empty = empty_put.encode_message(&mut buf, &mut caps).unwrap();
    assert_eq!(expected_empty, actual_empty);
    assert_eq!(actual_empty, 20); // 16-byte header + 4-byte empty field list
}

#[test]
fn check_compat_docs_and_schema_for_scopes_and_deprecated() {
    let v1 = r#"
protocol test.Vault version 1 {
    scopes { read = 0, write = 1 }
    get @1 () -> () requires read;
}
"#;
    let v2_ok = r#"
protocol test.Vault version 2 {
    scopes { read = 0, write = 1, admin = 2 }
    get @1 () -> () requires read deprecated "use v2";
}
"#;
    let v2_bad_bit = r#"
protocol test.Vault version 2 {
    scopes { read = 1, write = 2 }
    get @1 () -> () requires read;
}
"#;
    let v2_bad_req = r#"
protocol test.Vault version 2 {
    scopes { read = 0, write = 1 }
    get @1 () -> () requires write;
}
"#;
    let p1 = idlc::parse(Path::new("v1.idl"), v1).unwrap();
    let p2_ok = idlc::parse(Path::new("v2.idl"), v2_ok).unwrap();
    let p2_bit = idlc::parse(Path::new("v2.idl"), v2_bad_bit).unwrap();
    let p2_req = idlc::parse(Path::new("v2.idl"), v2_bad_req).unwrap();

    assert!(idlc::compat::check_compat(&p1, &p2_ok).is_empty());
    assert!(!idlc::compat::check_compat(&p1, &p2_bit).is_empty());
    assert!(!idlc::compat::check_compat(&p1, &p2_req).is_empty());

    // Semantic errors: undeclared scope, bit >= 64, duplicate scopes block.
    let bad = r#"
protocol test.Bad version 1 {
    scopes { read = 0, too_high = 64 }
    scopes { extra = 1 }
    m @1 () -> () requires missing;
}
"#;
    let errs = idlc::parse(Path::new("bad.idl"), bad).unwrap_err();
    let msgs: Vec<String> = errs.iter().map(|e| e.message.clone()).collect();
    assert!(msgs.iter().any(|m| m.contains("between 0 and 63")));
    assert!(msgs.iter().any(|m| m.contains("duplicate `scopes`")));
    assert!(msgs.iter().any(|m| m.contains("not declared in `scopes`")));

    // Schema JSON includes scopes, requires, deprecated.
    let schema = idlc::schemagen::json(std::slice::from_ref(&p2_ok));
    assert!(schema.contains("\"scopes\":[{\"name\":\"read\",\"bit\":0"));
    assert!(schema.contains("\"requires\":[[\"read\"]]"));
    assert!(schema.contains("\"deprecated\":\"use v2\""));

    // Docs include Scopes table, Requires, Deprecated, permission_denied.
    let doc = idlc::docgen::markdown(&p2_ok);
    assert!(doc.contains("## Scopes"));
    assert!(doc.contains("Requires scope: `read`"));
    assert!(doc.contains("**Deprecated:** use v2"));
    assert!(doc.contains("`permission_denied`"));
}
