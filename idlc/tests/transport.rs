use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use silica_idl_rt::{
    Array, CallError, CapList, Capability, DecodeError, Header, Status, Transport, TransportError,
};

include!(concat!(env!("OUT_DIR"), "/sample_echo.rs"));
include!(concat!(env!("OUT_DIR"), "/transport/hold_holder.rs"));

use echo::{EchoCapsReply, EchoCapsRequest, EchoError, EchoReply, Record};

struct Cap {
    id: u32,
    ty: Option<&'static str>,
    live: Rc<Cell<i32>>,
}

impl Cap {
    fn new(live: &Rc<Cell<i32>>, id: u32, ty: Option<&'static str>) -> Cap {
        live.set(live.get() + 1);
        Cap {
            id,
            ty,
            live: live.clone(),
        }
    }
}

impl Drop for Cap {
    fn drop(&mut self) {
        self.live.set(self.live.get() - 1);
    }
}

impl Capability for Cap {
    fn object_type(&self) -> Option<&str> {
        self.ty
    }
}

impl PartialEq for Cap {
    fn eq(&self, other: &Cap) -> bool {
        self.id == other.id
    }
}

impl fmt::Debug for Cap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cap({})", self.id)
    }
}

#[derive(Default)]
struct EchoServer {
    swap: bool,
    big: bool,
}

static BIG: [u8; silica_idl_rt::MAX_MESSAGE] = [0x5a; silica_idl_rt::MAX_MESSAGE];

impl echo::Server<Cap> for EchoServer {
    fn echo<'a>(&'a mut self, data: &'a [u8]) -> EchoReply<'a> {
        if self.big {
            EchoReply { data: &BIG }
        } else {
            EchoReply { data }
        }
    }

    fn echo_records<'a>(
        &'a mut self,
        records: Array<'a, Record<'a>>,
    ) -> Result<echo::EchoRecordsReply<'a>, EchoError> {
        Ok(echo::EchoRecordsReply { records })
    }

    fn echo_caps(&mut self, frame: Cap, peer: Option<Cap>, any: Cap) -> EchoCapsReply<Cap> {
        match (self.swap, peer) {
            (true, Some(peer)) => EchoCapsReply {
                frame: peer,
                peer: Some(frame),
                any,
            },
            (_, peer) => EchoCapsReply { frame, peer, any },
        }
    }
}

struct Loopback<S> {
    server: S,
    calls: u32,
    caps_in: usize,
}

impl<S> Loopback<S> {
    fn new(server: S) -> Self {
        Loopback {
            server,
            calls: 0,
            caps_in: 0,
        }
    }
}

impl Transport<Cap> for Loopback<EchoServer> {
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
        let request = message[..len].to_vec();
        let (request, reply) = (&request[..], message);
        self.calls += 1;
        self.caps_in = caps.len();
        Ok(echo::dispatch(
            &mut self.server,
            request,
            caps,
            reply,
            reply_caps,
        ))
    }
}

struct HoldServer {
    kept: Vec<Cap>,
    reply_frame: Option<Cap>,
    reply_len: usize,
}

impl holder::Server<Cap> for HoldServer {
    fn put<'a>(&'a mut self, _data: &'a [u8], frame: Cap) -> holder::PutReply<'a, Cap> {
        self.kept.push(frame);
        holder::PutReply {
            data: &BIG[..self.reply_len],
            frame: self.reply_frame.take().expect("one call"),
        }
    }
}

impl Transport<Cap> for Loopback<HoldServer> {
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
        let request = message[..len].to_vec();
        let (request, reply) = (&request[..], message);
        self.calls += 1;
        self.caps_in = caps.len();
        Ok(holder::dispatch(
            &mut self.server,
            request,
            caps,
            reply,
            reply_caps,
        ))
    }
}

struct Gone {
    caps_in: usize,
}

impl Transport<Cap> for Gone {
    type Message = silica_idl_rt::Inline;
    fn message() -> silica_idl_rt::Inline {
        silica_idl_rt::Inline::new()
    }
    fn call(
        &mut self,
        _message: &mut [u8],
        _len: usize,
        caps: CapList<Cap>,
        _reply_caps: &mut CapList<Cap>,
    ) -> Result<usize, TransportError> {
        self.caps_in = caps.len();
        Err(TransportError::PeerGone)
    }
}

type Ty = Option<&'static str>;

fn reply_status(reply: &[u8]) -> Status {
    Header::decode(reply).expect("reply header").status
}

#[test]
fn a_typed_capability_of_untold_type_is_refused() {
    let live = Rc::new(Cell::new(0));
    let cap = |id, ty| Cap::new(&live, id, ty);
    let cases: [(Ty, Option<Ty>); 3] = [
        (None, Some(Some("Endpoint"))),
        (Some("Frame"), Some(None)),
        (None, None),
    ];
    for (f, p) in cases {
        let what = format!("frame {f:?}, peer {p:?}");
        let mut buf = [0u8; silica_idl_rt::MAX_MESSAGE];
        let mut cl = CapList::new();
        let req = EchoCapsRequest {
            frame: cap(1, f),
            peer: p.map(|t| cap(2, t)),
            any: cap(3, None),
        };
        let n = req.encode_message(&mut buf, &mut cl).unwrap();
        let mut server = EchoServer::default();
        let mut reply = [0u8; silica_idl_rt::MAX_MESSAGE];
        let mut rcl = CapList::new();
        let m = echo::dispatch(&mut server, &buf[..n], cl, &mut reply, &mut rcl);
        assert_eq!(
            reply_status(&reply[..m]),
            Status::MalformedRequest,
            "{what}"
        );
        assert!(rcl.is_empty(), "{what}");
        drop(rcl);
        assert_eq!(
            live.get(),
            0,
            "{what}: the request's capabilities are released"
        );
    }
}

#[test]
fn cap_type_mismatch_is_malformed() {
    let live = Rc::new(Cell::new(0));
    let cap = |id, ty| Cap::new(&live, id, ty);
    let frame = Some("Frame");
    let ep = Some("Endpoint");

    let cases: [(Ty, Option<Ty>, Ty, bool); 9] = [
        (frame, Some(ep), Some("Thread"), true),
        (frame, Some(ep), None, true),
        (frame, None, Some("Endpoint"), true),
        (frame, Some(ep), Some("Vcpu"), true),
        (ep, Some(ep), frame, false),
        (Some("Untyped"), None, None, false),
        (frame, Some(frame), None, false),
        (frame, Some(Some("Notification")), None, false),
        (Some("frame"), None, None, false),
    ];
    for (i, (f, p, a, ok)) in cases.into_iter().enumerate() {
        let what = format!("case {i}: frame {f:?}, peer {p:?}, any {a:?}");
        let req = |base: u32| EchoCapsRequest {
            frame: cap(base, f),
            peer: p.map(|t| cap(base + 1, t)),
            any: cap(base + 2, a),
        };
        let mut buf = [0u8; silica_idl_rt::MAX_MESSAGE];
        let mut cl = CapList::new();
        let n = req(10).encode_message(&mut buf, &mut cl).unwrap();
        let got = EchoCapsRequest::decode_message(&buf[..n], cl);
        if ok {
            let got = got.unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!((got.frame.id, got.any.id), (10, 12), "{what}");
            assert_eq!(got.peer.map(|c| c.id), p.map(|_| 11), "{what}");
        } else {
            assert_eq!(got.map(drop), Err(DecodeError::CapType), "{what}");
        }
        assert_eq!(
            live.get(),
            0,
            "{what}: decoding releases what it does not return"
        );

        let mut server = EchoServer::default();
        let mut cl = CapList::new();
        let n = req(20).encode_message(&mut buf, &mut cl).unwrap();
        let mut reply = [0u8; silica_idl_rt::MAX_MESSAGE];
        let mut rcl = CapList::new();
        let m = echo::dispatch(&mut server, &buf[..n], cl, &mut reply, &mut rcl);
        let want = if ok {
            Status::Ok
        } else {
            Status::MalformedRequest
        };
        assert_eq!(reply_status(&reply[..m]), want, "{what}");
        if !ok {
            assert!(rcl.is_empty(), "{what}");
        }
        drop(rcl);
        assert_eq!(
            live.get(),
            0,
            "{what}: the provider released the request's capabilities"
        );

        let mut client: echo::Client<Loopback<EchoServer>, Cap> =
            Loopback::new(EchoServer::default()).into();
        let r = client.echo_caps(cap(30, f), p.map(|t| cap(31, t)), cap(32, a));
        if ok {
            assert!(r.is_ok(), "{what}: {r:?}");
        } else {
            assert_eq!(
                r,
                Err(CallError::Transport(TransportError::MalformedRequest)),
                "{what}"
            );
        }
        drop(r);
        assert_eq!(live.get(), 0, "{what}");
    }

    let mut client: echo::Client<Loopback<EchoServer>, Cap> = Loopback::new(EchoServer {
        swap: true,
        big: false,
    })
    .into();
    let r = client.echo_caps(cap(1, frame), Some(cap(2, ep)), cap(3, None));
    assert_eq!(r, Err(CallError::Transport(TransportError::MalformedReply)));
    drop(r);
    let r = client.echo_caps(cap(4, None), Some(cap(5, None)), cap(6, None));
    assert_eq!(
        r,
        Err(CallError::Transport(TransportError::MalformedRequest))
    );
    drop(r);
    assert_eq!(live.get(), 0);

    let mut buf = [0u8; silica_idl_rt::MAX_MESSAGE];
    let mut cl = CapList::new();
    let n = EchoCapsReply {
        frame: cap(7, ep),
        peer: None,
        any: cap(8, frame),
    }
    .encode_message(&mut buf, &mut cl)
    .unwrap();
    assert_eq!(
        EchoCapsReply::decode_message(&buf[..n], cl).map(drop),
        Err(CallError::Transport(TransportError::MalformedReply))
    );
    assert_eq!(live.get(), 0);
}

#[test]
fn caps_move_into_call() {
    let live = Rc::new(Cell::new(0));
    let cap = |id, ty| Cap::new(&live, id, ty);

    let mut client: echo::Client<Loopback<EchoServer>, Cap> =
        Loopback::new(EchoServer::default()).into();
    let (c0, c1, c2) = (
        cap(0, Some("Frame")),
        cap(1, Some("Endpoint")),
        cap(2, None),
    );
    assert_eq!(live.get(), 3);
    let got = client.echo_caps(c0, Some(c1), c2).unwrap();
    assert_eq!(live.get(), 3, "no capability duplicated or released");
    assert_eq!(
        (got.frame.id, got.peer.as_ref().map(|c| c.id), got.any.id),
        (0, Some(1), 2)
    );
    drop(got);
    assert_eq!(
        client.core.transport.caps_in, 3,
        "the transport got all three"
    );
    assert_eq!(live.get(), 0);

    let mut buf = [0u8; silica_idl_rt::MAX_MESSAGE];
    let mut cl = CapList::new();
    let n = EchoCapsRequest {
        frame: cap(5, Some("Frame")),
        peer: None,
        any: cap(6, None),
    }
    .encode_message(&mut buf, &mut cl)
    .unwrap();
    assert_eq!(cl.iter().map(|c| c.id).collect::<Vec<_>>(), vec![5, 6]);
    assert_eq!(live.get(), 2, "moved, not copied");
    let req = EchoCapsRequest::decode_message(&buf[..n], cl).unwrap();
    assert_eq!((req.frame.id, req.any.id), (5, 6));
    assert_eq!(live.get(), 2);
    drop(req);
    assert_eq!(live.get(), 0);

    let mut client: echo::Client<Gone, Cap> = Gone { caps_in: 0 }.into();
    let r = client.echo_caps(cap(7, None), None, cap(8, None));
    assert_eq!(r, Err(CallError::Transport(TransportError::PeerGone)));
    assert_eq!(client.core.transport.caps_in, 2);
    assert_eq!(live.get(), 0, "released by the failed call");

    let big = vec![1u8; silica_idl_rt::MAX_MESSAGE];
    let mut client: holder::Client<Loopback<HoldServer>, Cap> = Loopback::new(HoldServer {
        kept: Vec::new(),
        reply_frame: Some(cap(9, Some("Frame"))),
        reply_len: 0,
    })
    .into();
    assert_eq!(live.get(), 1);
    let r = client.put(&big, cap(10, Some("Frame")));
    assert_eq!(
        r.map(drop),
        Err(CallError::Transport(TransportError::TooLarge))
    );
    assert_eq!(client.core.transport.calls, 0);
    assert_eq!(
        live.get(),
        1,
        "the too-large request's capability is released"
    );

    let r = client.put(b"x", cap(11, Some("Frame"))).unwrap();
    assert_eq!(r.frame.id, 9);
    drop(r);
    assert_eq!(
        client
            .core
            .transport
            .server
            .kept
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        vec![11]
    );
    assert_eq!(live.get(), 1, "only the kept frame is alive");
    drop(client);
    assert_eq!(live.get(), 0);
}

#[test]
fn a_field_unknown_to_the_provider_is_refused_not_ignored() {
    const V9: [u8; 16] = [
        0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    const V1_AND_MORE: [u8; 27] = [
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00,
        0x00, 0x07, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x68, 0x69, 0x07,
    ];
    let mut server = EchoServer {
        swap: false,
        big: false,
    };
    let mut reply = [0xeeu8; silica_idl_rt::MAX_MESSAGE];
    let mut rcl: CapList<Cap> = CapList::new();
    let n = echo::dispatch(
        &mut server,
        &V1_AND_MORE,
        CapList::new(),
        &mut reply,
        &mut rcl,
    );
    assert_eq!(&reply[..n], &V9, "dispatch's reply bytes");
    assert!(rcl.is_empty());
    assert_eq!(TransportError::UnknownField.to_string(), "unknown_field");
    assert_eq!(
        silica_idl_rt::decode_reply::<Cap, echo::EchoReply, core::convert::Infallible>(
            &V9,
            CapList::new(),
            1
        )
        .unwrap_err(),
        CallError::Transport(TransportError::UnknownField)
    );
}

#[test]
fn oversized_reply_is_reply_too_large() {
    const V8: [u8; 16] = [
        0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    const V1: [u8; 26] = [
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00,
        0x00, 0x06, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x68, 0x69,
    ];
    assert_eq!(Status::from_raw(4), Some(Status::ReplyTooLarge));
    assert_eq!(Status::from_raw(5), Some(Status::UnknownField));
    assert_eq!(Status::from_raw(6), Some(Status::PermissionDenied));
    assert_eq!(Status::from_raw(7), None);
    assert_eq!(TransportError::ReplyTooLarge.to_string(), "reply_too_large");
    assert_eq!(
        TransportError::PermissionDenied.to_string(),
        "permission_denied"
    );

    let mut server = EchoServer {
        swap: false,
        big: true,
    };
    let mut reply = [0xeeu8; silica_idl_rt::MAX_MESSAGE];
    let mut rcl: CapList<Cap> = CapList::new();
    let n = echo::dispatch(&mut server, &V1, CapList::new(), &mut reply, &mut rcl);
    assert_eq!(&reply[..n], &V8, "dispatch's reply bytes");
    assert!(rcl.is_empty());

    let mut buf = [0u8; 64];
    let mut cl: CapList<Cap> = CapList::new();
    let m = silica_idl_rt::encode_status_reply(
        &mut buf,
        &mut cl,
        1,
        echo::VERSION,
        Status::ReplyTooLarge,
    )
    .unwrap();
    assert_eq!(&buf[..m], &V8);
    let h = Header::decode(&V8).unwrap();
    assert_eq!(
        (h.ordinal, h.reply, h.status, h.version, h.payload_len),
        (1, true, Status::ReplyTooLarge, 1, 0)
    );
    assert_eq!(
        EchoReply::decode_message(&V8, CapList::<Cap>::new()),
        Err(CallError::Transport(TransportError::ReplyTooLarge))
    );
    let mut req = V8;
    req[4] = 0;
    assert_eq!(Header::decode(&req), Err(DecodeError::BadHeader));
    let mut with_payload = V8.to_vec();
    with_payload.extend_from_slice(&[0, 0, 0, 0]);
    with_payload[12] = 4;
    assert_eq!(
        EchoReply::decode_message(&with_payload, CapList::<Cap>::new()),
        Err(CallError::Transport(TransportError::MalformedReply))
    );

    let mut client: echo::Client<Loopback<EchoServer>, Cap> = Loopback::new(EchoServer {
        swap: false,
        big: true,
    })
    .into();
    assert_eq!(
        client.echo(b"hi"),
        Err(CallError::Transport(TransportError::ReplyTooLarge))
    );
    let mut client: echo::Client<Loopback<EchoServer>, Cap> =
        Loopback::new(EchoServer::default()).into();
    let fits = vec![7u8; silica_idl_rt::MAX_MESSAGE - 16 - 4 - 4];
    assert_eq!(client.echo(&fits).map(|r| r.data.len()), Ok(fits.len()));

    let live = Rc::new(Cell::new(0));
    let mut client: holder::Client<Loopback<HoldServer>, Cap> = Loopback::new(HoldServer {
        kept: Vec::new(),
        reply_frame: Some(Cap::new(&live, 1, Some("Frame"))),
        reply_len: silica_idl_rt::MAX_MESSAGE,
    })
    .into();
    let r = client.put(b"x", Cap::new(&live, 2, Some("Frame")));
    assert_eq!(
        r.map(drop),
        Err(CallError::Transport(TransportError::ReplyTooLarge))
    );
    assert_eq!(
        live.get(),
        1,
        "the reply's frame was released; the kept one lives"
    );
    drop(client);
    assert_eq!(live.get(), 0);

    let live = Rc::new(Cell::new(0));
    let fit = silica_idl_rt::MAX_MESSAGE - 16 - 4 - 4 - 1;
    let mut server = HoldServer {
        kept: Vec::new(),
        reply_frame: Some(Cap::new(&live, 3, Some("Frame"))),
        reply_len: fit,
    };
    let mut buf = [0u8; silica_idl_rt::MAX_MESSAGE];
    let mut cl = CapList::new();
    let n = holder::PutRequest {
        data: b"x",
        frame: Cap::new(&live, 4, Some("Frame")),
    }
    .encode_message(&mut buf, &mut cl)
    .unwrap();
    let mut rcl = CapList::new();
    let m = holder::dispatch(&mut server, &buf[..n], cl, &mut reply, &mut rcl);
    assert_eq!(m, silica_idl_rt::MAX_MESSAGE);
    assert_eq!(reply_status(&reply[..m]), Status::Ok);
    assert_eq!(rcl.iter().map(|c| c.id).collect::<Vec<_>>(), vec![3]);
    server.reply_frame = Some(Cap::new(&live, 5, Some("Frame")));
    server.reply_len = fit + 1;
    let mut cl = CapList::new();
    let n = holder::PutRequest {
        data: b"x",
        frame: Cap::new(&live, 6, Some("Frame")),
    }
    .encode_message(&mut buf, &mut cl)
    .unwrap();
    let m = holder::dispatch(&mut server, &buf[..n], cl, &mut reply, &mut rcl);
    assert_eq!(reply_status(&reply[..m]), Status::ReplyTooLarge);
    assert_eq!(m, 16);
    assert!(
        rcl.is_empty(),
        "the previous reply's capabilities were replaced, the new one released"
    );

    let mut tiny = [0u8; 8];
    let mut rcl = CapList::new();
    let m = echo::dispatch(
        &mut EchoServer::default(),
        &V1,
        CapList::new(),
        &mut tiny,
        &mut rcl,
    );
    assert_eq!(m, 0);
}

#[test]
fn capabilities_in_arrays_are_refused_for_every_backend() {
    let src = "protocol x.Y version 1 {\n  struct Held { c: option<cap> }\n  a @1 (s: array<Held>) -> ();\n  b @2 () -> (e: array<endpoint<x.Y>>);\n  c @3 (n: option<array<cap<Frame>>>) -> ();\n  d @4 (ok: array<array<u8>>) -> ();\n}\n";
    let errs = idlc::compile(&[("x/y.idl".into(), src.into())]).unwrap_err();
    let text: Vec<String> = errs.iter().map(ToString::to_string).collect();
    assert_eq!(errs.len(), 3, "{text:?}");
    for (t, line) in text.iter().zip(["x/y.idl:3:", "x/y.idl:4:", "x/y.idl:5:"]) {
        assert!(
            t.contains(line) && t.contains("cannot carry a capability"),
            "{text:?}"
        );
    }
}
