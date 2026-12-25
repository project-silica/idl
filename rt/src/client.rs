use core::fmt;
use core::marker::PhantomData;

use crate::codec::{Decode, Encode};
use crate::message::{decode_reply, encode_request};
use crate::{CapList, Capability, MAX_MESSAGE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    Revoked,
    PeerGone,
    Cancelled,
    TooLarge,
    MalformedReply,
    UnknownMethod,
    MalformedRequest,
    ReplyTooLarge,
    UnknownField,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError<E> {
    Error(E),
    Transport(TransportError),
}

pub trait Transport<C> {
    type Message: AsMut<[u8]>;

    fn message() -> Self::Message;

    fn call(
        &mut self,
        message: &mut [u8],
        len: usize,
        caps: CapList<C>,
        reply_caps: &mut CapList<C>,
    ) -> Result<usize, TransportError>;
}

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

    pub fn wipe(&mut self) {
        self.message.as_mut().fill(0);
        core::hint::black_box(self.message.as_mut());
    }
}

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
