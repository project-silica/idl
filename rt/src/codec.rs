use core::cell::Cell;
use core::convert::Infallible;
use core::fmt;

use crate::{CapList, Capability, MAX_CAPS, MAX_DEPTH, MAX_MESSAGE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    BadHeader,
    Unexpected,
    TooLarge,
    BadBool,
    BadOption,
    BadUtf8,
    BadCapIndex,
    CapType,
    CapTypeUntold,
    UnusedCap,
    TooDeep,
    MissingField,
    UnknownField,
    UnknownValue,
    TrailingBytes,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            DecodeError::Truncated => "input ends inside a value",
            DecodeError::BadHeader => "invalid header",
            DecodeError::Unexpected => "unexpected message",
            DecodeError::TooLarge => "message exceeds the limits",
            DecodeError::BadBool => "invalid bool",
            DecodeError::BadOption => "invalid option tag",
            DecodeError::BadUtf8 => "string is not UTF-8",
            DecodeError::BadCapIndex => "capability index out of order",
            DecodeError::CapType => "capability of the wrong object type",
            DecodeError::CapTypeUntold => {
                "capability whose object type the transport could not tell"
            }
            DecodeError::UnusedCap => "capability not referenced",
            DecodeError::TooDeep => "field lists nested too deep",
            DecodeError::MissingField => "missing field without default",
            DecodeError::UnknownField => "field unknown to this version",
            DecodeError::UnknownValue => "enum value unknown to this version",
            DecodeError::TrailingBytes => "bytes after the payload",
        };
        f.write_str(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    TooLarge,
    TooManyCaps,
    TooDeep,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            EncodeError::TooLarge => "message too large",
            EncodeError::TooManyCaps => "too many capabilities",
            EncodeError::TooDeep => "field lists nested too deep",
        })
    }
}

pub struct Encoder<'b, C> {
    buf: &'b mut [u8],
    pos: usize,
    caps: usize,
    depth: u32,
    _caps: core::marker::PhantomData<fn(C)>,
}

impl<'b, C> Encoder<'b, C> {
    pub fn new(buf: &'b mut [u8]) -> Self {
        let n = buf.len().min(MAX_MESSAGE);
        let (buf, _) = buf.split_at_mut(n);
        Self {
            buf,
            pos: 0,
            caps: 0,
            depth: 0,
            _caps: core::marker::PhantomData,
        }
    }

    pub fn caps(&self) -> usize {
        self.caps
    }

    pub fn len(&self) -> usize {
        self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }

    pub fn put(&mut self, bytes: &[u8]) -> Result<(), EncodeError> {
        let end = self
            .pos
            .checked_add(bytes.len())
            .filter(|&e| e <= self.buf.len())
            .ok_or(EncodeError::TooLarge)?;
        self.buf[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
        Ok(())
    }

    pub fn put_len(&mut self, n: usize) -> Result<(), EncodeError> {
        let n = u32::try_from(n).map_err(|_| EncodeError::TooLarge)?;
        self.put(&n.to_le_bytes())
    }

    pub fn begin_list(&mut self) -> Result<usize, EncodeError> {
        if self.depth >= MAX_DEPTH {
            return Err(EncodeError::TooDeep);
        }
        let at = self.pos;
        self.put(&[0; 4])?;
        self.depth += 1;
        Ok(at)
    }

    pub fn truncate(&mut self, to: usize) {
        debug_assert!(to <= self.pos);
        self.pos = to.min(self.pos);
    }

    pub fn end_list(&mut self, at: usize) -> Result<(), EncodeError> {
        let body = self.pos - at - 4;
        let body = u32::try_from(body).map_err(|_| EncodeError::TooLarge)?;
        self.buf[at..at + 4].copy_from_slice(&body.to_le_bytes());
        self.depth -= 1;
        Ok(())
    }

    pub fn cap(&mut self, _cap: &C) -> Result<(), EncodeError> {
        if self.caps >= MAX_CAPS {
            return Err(EncodeError::TooManyCaps);
        }
        let index = u8::try_from(self.caps).map_err(|_| EncodeError::TooManyCaps)?;
        self.put(&[index])?;
        self.caps += 1;
        Ok(())
    }
}

pub struct Decoder<'a, 'c, C> {
    buf: &'a [u8],
    pos: usize,
    end: usize,
    caps: &'c [Cell<Option<C>>],
    next_cap: usize,
    depth: u32,
    strict: bool,
}

impl<C> Clone for Decoder<'_, '_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Decoder<'_, '_, C> {}

impl<'a, 'c, C> Decoder<'a, 'c, C> {
    pub fn new(buf: &'a [u8], caps: &'c mut CapList<C>) -> Self {
        Self::over(buf, caps.cells())
    }

    fn over(buf: &'a [u8], caps: &'c [Cell<Option<C>>]) -> Self {
        Self {
            buf,
            pos: 0,
            end: buf.len(),
            caps,
            next_cap: 0,
            depth: 0,
            strict: false,
        }
    }

    pub fn remaining(&self) -> usize {
        self.end - self.pos
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if n > self.remaining() {
            return Err(DecodeError::Truncated);
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn take_array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut a = [0; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    pub fn take_len(&mut self) -> Result<usize, DecodeError> {
        let n = u32::from_le_bytes(self.take_array()?) as usize;
        if n > self.remaining() {
            return Err(DecodeError::Truncated);
        }
        Ok(n)
    }

    pub fn begin_list(&mut self) -> Result<usize, DecodeError> {
        if self.depth >= MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }
        let body = self.take_len()?;
        let saved = self.end;
        self.end = self.pos + body;
        self.depth += 1;
        Ok(saved)
    }

    pub fn field<T: Decode<'a, C>>(&mut self) -> Result<T, DecodeError> {
        if self.pos == self.end {
            T::missing().ok_or(DecodeError::MissingField)
        } else {
            T::decode(self)
        }
    }

    pub fn field_with<T>(
        &mut self,
        decode: impl FnOnce(&mut Self) -> Result<T, DecodeError>,
        missing: Option<T>,
    ) -> Result<T, DecodeError> {
        if self.pos == self.end {
            missing.ok_or(DecodeError::MissingField)
        } else {
            decode(self)
        }
    }

    pub fn option<T>(
        &mut self,
        decode: impl FnOnce(&mut Self) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, DecodeError> {
        match self.take_array()? {
            [0] => Ok(None),
            [1] => decode(self).map(Some),
            _ => Err(DecodeError::BadOption),
        }
    }

    pub fn end_list(&mut self, saved: usize) -> Result<(), DecodeError> {
        if self.strict && self.pos != self.end {
            return Err(DecodeError::UnknownField);
        }
        self.pos = self.end;
        self.end = saved;
        self.depth -= 1;
        Ok(())
    }

    pub fn refuse_unknown(&mut self) {
        self.strict = true;
    }

    pub fn cap(&mut self, object_type: Option<&str>) -> Result<C, DecodeError>
    where
        C: Capability,
    {
        let [index] = self.take_array()?;
        if usize::from(index) != self.next_cap {
            return Err(DecodeError::BadCapIndex);
        }
        let slot = self
            .caps
            .get(self.next_cap)
            .ok_or(DecodeError::BadCapIndex)?;
        let cap = slot.take().ok_or(DecodeError::BadCapIndex)?;
        if let Some(want) = object_type {
            let refused = match cap.object_type() {
                Some(got) if got == want => None,
                Some(_) => Some(DecodeError::CapType),
                None => Some(DecodeError::CapTypeUntold),
            };
            if let Some(e) = refused {
                slot.set(Some(cap));
                return Err(e);
            }
        }
        self.next_cap += 1;
        Ok(cap)
    }

    pub fn unknown_value(&self) -> Result<(), DecodeError> {
        if self.strict {
            Err(DecodeError::UnknownValue)
        } else {
            Ok(())
        }
    }

    pub fn finish(&self) -> Result<(), DecodeError> {
        if self.pos != self.end {
            return Err(DecodeError::TrailingBytes);
        }
        if self.next_cap != self.caps.len() {
            return Err(DecodeError::UnusedCap);
        }
        Ok(())
    }

    pub(crate) fn bytes_only(&self) -> Decoder<'a, 'a, crate::NoCap> {
        Decoder {
            buf: self.buf,
            pos: self.pos,
            end: self.end,
            caps: &[],
            next_cap: 0,
            depth: self.depth,
            strict: self.strict,
        }
    }

    pub(crate) fn skip_to<C2>(&mut self, other: &Decoder<'a, '_, C2>) {
        self.pos = other.pos;
    }

    pub(crate) fn since(start: Self, now: &Self) -> Self {
        Self {
            end: now.pos,
            ..start
        }
    }
}

pub trait Encode<C> {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError>;

    fn encoded_len(&self) -> usize;

    fn is_default(&self) -> bool {
        false
    }

    fn move_caps(self, caps: &mut CapList<C>)
    where
        Self: Sized,
    {
        let _ = caps;
    }
}

pub trait Decode<'a, C>: Sized {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError>;

    fn missing() -> Option<Self> {
        None
    }
}

pub fn missing<'a, C, T: Decode<'a, C>>() -> Option<T> {
    T::missing()
}

macro_rules! int {
    ($($t:ty),*) => {$(
        impl<C> Encode<C> for $t {
            fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
                e.put(&self.to_le_bytes())
            }
            fn encoded_len(&self) -> usize {
                core::mem::size_of::<$t>()
            }
            fn is_default(&self) -> bool {
                *self == 0
            }
        }
        impl<'a, C> Decode<'a, C> for $t {
            fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
                Ok(<$t>::from_le_bytes(d.take_array()?))
            }
            fn missing() -> Option<Self> {
                Some(0)
            }
        }
    )*};
}

int!(u8, u16, u32, u64, i8, i16, i32, i64);

impl<C> Encode<C> for bool {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        e.put(&[u8::from(*self)])
    }
    fn encoded_len(&self) -> usize {
        1
    }
    fn is_default(&self) -> bool {
        !*self
    }
}

impl<'a, C> Decode<'a, C> for bool {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        match d.take_array()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(DecodeError::BadBool),
        }
    }
    fn missing() -> Option<Self> {
        Some(false)
    }
}

impl<C> Encode<C> for &str {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        e.put_len(self.len())?;
        e.put(self.as_bytes())
    }
    fn encoded_len(&self) -> usize {
        4 + self.len()
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

impl<'a, C> Decode<'a, C> for &'a str {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        let n = d.take_len()?;
        core::str::from_utf8(d.take(n)?).map_err(|_| DecodeError::BadUtf8)
    }
    fn missing() -> Option<Self> {
        Some("")
    }
}

impl<C> Encode<C> for &[u8] {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        e.put_len(self.len())?;
        e.put(self)
    }
    fn encoded_len(&self) -> usize {
        4 + self.len()
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

impl<'a, C> Decode<'a, C> for &'a [u8] {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        let n = d.take_len()?;
        d.take(n)
    }
    fn missing() -> Option<Self> {
        Some(&[])
    }
}

impl<C, T: Encode<C>> Encode<C> for Option<T> {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        match self {
            None => e.put(&[0]),
            Some(v) => {
                e.put(&[1])?;
                v.encode(e)
            }
        }
    }

    fn encoded_len(&self) -> usize {
        match self {
            None => 1,
            Some(v) => 1 + v.encoded_len(),
        }
    }

    fn move_caps(self, caps: &mut CapList<C>) {
        if let Some(v) = self {
            v.move_caps(caps);
        }
    }

    fn is_default(&self) -> bool {
        self.is_none()
    }
}

impl<'a, C, T: Decode<'a, C>> Decode<'a, C> for Option<T> {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        d.option(T::decode)
    }
    fn missing() -> Option<Self> {
        Some(None)
    }
}

impl<C: Capability> Encode<C> for C {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        e.cap(self)
    }

    fn encoded_len(&self) -> usize {
        1
    }

    fn move_caps(self, caps: &mut CapList<C>) {
        let _ = caps.push(self);
    }
}

impl<'a, C: Capability> Decode<'a, C> for C {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        d.cap(None)
    }
}

impl<C> Encode<C> for Infallible {
    fn encode(&self, _: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        match *self {}
    }
    fn encoded_len(&self) -> usize {
        match *self {}
    }
}

impl<'a, C> Decode<'a, C> for Infallible {
    fn decode(_: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        Err(DecodeError::Unexpected)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct One<T>(pub T);

impl<C, T: Encode<C>> Encode<C> for One<T> {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        let at = e.begin_list()?;
        self.0.encode(e)?;
        e.end_list(at)
    }

    fn encoded_len(&self) -> usize {
        4 + self.0.encoded_len()
    }

    fn move_caps(self, caps: &mut CapList<C>) {
        self.0.move_caps(caps);
    }
}

impl<'a, C, T: Decode<'a, C>> Decode<'a, C> for One<T> {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        let saved = d.begin_list()?;
        let v = d.field()?;
        d.end_list(saved)?;
        Ok(One(v))
    }
}
