#![no_std]

mod array;
mod client;
mod codec;
mod message;

pub use array::{Array, ArrayIter};
pub use client::{
    BorrowedClientCore, CallError, ClientCore, Inline, Transport, TransportError, call_with_buf,
};
pub use codec::{Decode, DecodeError, Decoder, Encode, EncodeError, Encoder, One, missing};
pub use message::{
    Header, ReplyBuf, Status, decode_reply, decode_request, encode_error_reply,
    encode_error_reply_raw, encode_message, encode_reply, encode_request, encode_status_reply,
    refusal, request_ordinal, status_reply,
};

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;

pub const HEADER_LEN: usize = 16;
pub const MAX_MESSAGE: usize = 8000;
pub const MAX_CAPS: usize = 4;
pub const MAX_DEPTH: u32 = 32;
pub const FLAG_REPLY: u16 = 1;

pub trait Capability {
    fn object_type(&self) -> Option<&str> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCap {}

impl Capability for NoCap {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caller(pub u64);

impl Caller {
    pub const fn new(badge: u64) -> Self {
        Self(badge)
    }

    pub const fn badge(self) -> u64 {
        self.0
    }

    pub const fn has(self, mask: u64) -> bool {
        (self.0 & mask) == mask
    }

    pub const fn has_any(self, mask: u64) -> bool {
        (self.0 & mask) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyOrPark<R> {
    Reply(R),
    Park,
}

impl<R> From<R> for ReplyOrPark<R> {
    fn from(reply: R) -> Self {
        Self::Reply(reply)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchResult {
    Replied(usize),
    Parked,
}

impl DispatchResult {
    pub const fn replied_len(self) -> Option<usize> {
        match self {
            Self::Replied(n) => Some(n),
            Self::Parked => None,
        }
    }
}

pub struct TypedEndpoint<P, C> {
    cap: C,
    _proto: PhantomData<fn() -> P>,
}

impl<P, C> TypedEndpoint<P, C> {
    pub const fn new(cap: C) -> Self {
        Self {
            cap,
            _proto: PhantomData,
        }
    }

    pub fn into_inner(self) -> C {
        self.cap
    }

    pub const fn as_cap(&self) -> &C {
        &self.cap
    }
}

impl<P, C: Clone> Clone for TypedEndpoint<P, C> {
    fn clone(&self) -> Self {
        Self::new(self.cap.clone())
    }
}

impl<P, C: Copy> Copy for TypedEndpoint<P, C> {}

impl<P, C: PartialEq> PartialEq for TypedEndpoint<P, C> {
    fn eq(&self, other: &Self) -> bool {
        self.cap == other.cap
    }
}

impl<P, C: Eq> Eq for TypedEndpoint<P, C> {}

impl<P, C: fmt::Debug> fmt::Debug for TypedEndpoint<P, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TypedEndpoint").field(&self.cap).finish()
    }
}

impl<P, C: Capability> Capability for TypedEndpoint<P, C> {
    fn object_type(&self) -> Option<&str> {
        self.cap.object_type()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapList<C> {
    slots: [Option<C>; MAX_CAPS],
    len: usize,
}

impl<C> Default for CapList<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> CapList<C> {
    pub const fn new() -> Self {
        Self {
            slots: [None, None, None, None],
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        for s in &mut self.slots {
            *s = None;
        }
        self.len = 0;
    }

    pub fn push(&mut self, cap: C) -> Result<(), C> {
        match self.slots.get_mut(self.len) {
            Some(slot) => {
                *slot = Some(cap);
                self.len += 1;
                Ok(())
            }
            None => Err(cap),
        }
    }

    pub fn get(&self, index: usize) -> Option<&C> {
        self.slots.get(index).and_then(Option::as_ref)
    }

    pub fn iter(&self) -> impl Iterator<Item = &C> {
        self.slots.iter().filter_map(Option::as_ref)
    }

    pub fn take(&mut self, index: usize) -> Option<C> {
        self.slots.get_mut(index).and_then(Option::take)
    }

    pub(crate) fn cells(&mut self) -> &[Cell<Option<C>>] {
        Cell::from_mut(&mut self.slots[..self.len]).as_slice_of_cells()
    }
}

impl<C> IntoIterator for CapList<C> {
    type Item = C;
    type IntoIter = core::iter::Flatten<core::array::IntoIter<Option<C>, MAX_CAPS>>;

    fn into_iter(self) -> Self::IntoIter {
        self.slots.into_iter().flatten()
    }
}

impl<C: Clone> CapList<C> {
    pub fn from_slice(caps: &[C]) -> Option<Self> {
        let mut l = Self::new();
        for c in caps {
            l.push(c.clone()).ok()?;
        }
        Some(l)
    }
}
