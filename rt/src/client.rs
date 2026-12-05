//! The transport trait and the client half of generated code
//! (`spec/IDL.md` section 5).

use core::fmt;
use core::marker::PhantomData;

use crate::codec::{Decode, Encode};
use crate::message::{decode_reply, encode_request};
use crate::{CapList, Capability, MAX_MESSAGE};

/// What a call can fail with besides the method's own error, uniformly for
/// every protocol (`spec/IDL.md` section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    /// The caller's endpoint capability was revoked (also mid-call) or was
    /// never valid.
    Revoked,
    /// The provider ended or restarted while the call was pending.
    PeerGone,
    /// The caller cancelled the pending call; a later reply is discarded.
    Cancelled,
    /// The request exceeds the limits of `spec/IDL.md` section 3; detected
    /// before sending.
    TooLarge,
    /// The reply failed to decode.
    MalformedReply,
    /// The provider does not implement the method.
    UnknownMethod,
    /// The provider rejected the request as malformed.
    MalformedRequest,
    /// The provider's reply exceeded the limits of `spec/IDL.md` section 3;
    /// it sent status `reply_too_large` instead.
    ReplyTooLarge,
    /// The request carries a field the provider's version does not know:
    /// the provider is older than the caller and did nothing (status
    /// `unknown_field`, `spec/IDL.md` section 4).
    UnknownField,
    /// The caller's badge lacks the scope required by the method (status
    /// `permission_denied`).
    PermissionDenied,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TransportError::Revoked => "revoked",
            TransportError::PeerGone => "peer_gone",
            TransportError::Cancelled => "cancelled",
            TransportError::TooLarge => "too_large",
            TransportError::MalformedReply => "malformed_reply",
            TransportError::UnknownMethod => "unknown_method",
            TransportError::MalformedRequest => "malformed_request",
            TransportError::ReplyTooLarge => "reply_too_large",
            TransportError::UnknownField => "unknown_field",
            TransportError::PermissionDenied => "permission_denied",
        })
    }
}

/// The result of a generated client call that did not return the reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError<E> {
    /// The method's declared error. For methods without one, `E` is
    /// [`core::convert::Infallible`].
    Error(E),
    Transport(TransportError),
}

/// Moves one request to a provider and its reply back. On Silica the
/// runtime's `silica_rt::ipc::Channel` implements it over the kernel's
/// call/reply IPC; host tests implement it with a direct call of a
/// generated `dispatch`.
pub trait Transport<C> {
    /// The message buffer a client of this transport holds (at least
    /// [`MAX_MESSAGE`] bytes): the request is encoded into it and the reply
    /// arrives over it. [`Inline`] keeps it in the client; a runtime may
    /// keep it elsewhere (Silica's takes it from a pool, so a client is a
    /// few words and making one clears nothing).
    type Message: AsMut<[u8]>;

    /// A buffer for a new client.
    fn message() -> Self::Message;

    /// Sends the request in `message[..len]` with the capabilities `caps`,
    /// waits for the reply, writes the reply over `message` (whose length
    /// is at least `MAX_MESSAGE`; the request is dead once sent) and its
    /// capabilities into `reply_caps` (empty on entry), and returns the
    /// reply length.
    /// From this call on the transport owns `caps`: it transfers them, or
    /// releases them when the call fails.
    /// Fails only with `Revoked`, `PeerGone` or `Cancelled`; generated code
    /// detects the other [`TransportError`]s itself.
    fn call(
        &mut self,
        message: &mut [u8],
        len: usize,
        caps: CapList<C>,
        reply_caps: &mut CapList<C>,
    ) -> Result<usize, TransportError>;
}

/// A message buffer held in the client itself ([`Transport::Message`]).
pub struct Inline(pub [u8; MAX_MESSAGE]);

impl Inline {
    pub fn new() -> Inline {
        Inline([0; MAX_MESSAGE])
    }
}

impl Default for Inline {
    fn default() -> Inline {
        Inline::new()
    }
}

impl AsMut<[u8]> for Inline {
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

/// A transport with its message buffer ([`Transport::Message`]): the
/// request is encoded into it and the reply arrives over it. (Not the IPC
/// buffer itself: every client of a thread shares that one, and a reply's
/// views outlive the call.) Generated clients wrap one; a reply borrows
/// the client until it is dropped.
pub struct ClientCore<T: Transport<C>, C> {
    pub transport: T,
    message: T::Message,
    _caps: PhantomData<fn(C)>,
}

impl<T: Transport<C>, C> ClientCore<T, C> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            message: T::message(),
            _caps: PhantomData,
        }
    }

    /// Zero the message buffer: what the last reply held (a secret a
    /// provider answered with) is not kept until the next call overwrites
    /// it. The buffer is dead between calls.
    pub fn wipe(&mut self) {
        self.message.as_mut().fill(0);
        core::hint::black_box(self.message.as_mut());
    }
}

/// Executes one RPC call using a caller-supplied message buffer `buf`
/// (which should be at least [`MAX_MESSAGE`] bytes to hold full replies).
pub fn call_with_buf<
    'b,
    T: Transport<C>,
    C: Capability,
    Q: Encode<C>,
    R: Decode<'b, C>,
    E: Decode<'b, C>,
>(
    transport: &mut T,
    buf: &'b mut [u8],
    ordinal: u32,
    version: u32,
    params: Q,
) -> Result<R, CallError<E>> {
    let mut caps = CapList::new();
    let n = encode_request(buf, &mut caps, ordinal, version, params)
        .map_err(|_| CallError::Transport(TransportError::TooLarge))?;
    let mut reply_caps = CapList::new();
    let m = transport
        .call(buf, n, caps, &mut reply_caps)
        .map_err(CallError::Transport)?;
    let msg = buf
        .get(..m)
        .ok_or(CallError::Transport(TransportError::MalformedReply))?;
    decode_reply(msg, reply_caps, ordinal)
}

/// A buffer-decoupled client core that borrows its scratch message buffer
/// instead of embedding [`MAX_MESSAGE`] bytes inline.
pub struct BorrowedClientCore<'b, T, C> {
    pub transport: T,
    message: &'b mut [u8],
    _caps: PhantomData<fn(C)>,
}

impl<'b, T, C> BorrowedClientCore<'b, T, C> {
    pub fn new(transport: T, message: &'b mut [u8]) -> Self {
        Self {
            transport,
            message,
            _caps: PhantomData,
        }
    }

    /// Zero the borrowed message buffer.
    pub fn wipe(&mut self) {
        self.message.fill(0);
        core::hint::black_box(&mut *self.message);
    }
}

impl<'b, T: Transport<C>, C: Capability> BorrowedClientCore<'b, T, C> {
    pub fn call<'s, Q: Encode<C>, R: Decode<'s, C>, E: Decode<'s, C>>(
        &'s mut self,
        ordinal: u32,
        version: u32,
        params: Q,
    ) -> Result<R, CallError<E>> {
        call_with_buf(&mut self.transport, self.message, ordinal, version, params)
    }
}

impl<T: Transport<C>, C: Capability> ClientCore<T, C> {
    /// Calls method `ordinal` with `params`; returns the decoded results,
    /// the method's error `E`, or a transport error. `params` and its
    /// capabilities move into the call: a request that is `too_large` drops
    /// them, and the transport owns them once it is called.
    pub fn call<'s, Q: Encode<C>, R: Decode<'s, C>, E: Decode<'s, C>>(
        &'s mut self,
        ordinal: u32,
        version: u32,
        params: Q,
    ) -> Result<R, CallError<E>> {
        call_with_buf(
            &mut self.transport,
            self.message.as_mut(),
            ordinal,
            version,
            params,
        )
    }
}
