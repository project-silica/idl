//! `array<T>`: a slice when built by the sender, a view of the input when
//! decoded (decoding allocates nothing).

use core::fmt;

use crate::NoCap;
use crate::codec::{Decode, DecodeError, Decoder, Encode, EncodeError, Encoder};

/// An `array<T>` value. Build one with [`Array::new`]; a decoded one is a
/// view that decodes its elements again when iterated (they were validated
/// when the array was decoded). Two arrays are equal when their elements are.
/// Elements carry no capabilities: the language refuses an `array` whose
/// element type can carry one, for every backend (`spec/IDL.md` section 2,
/// `spec/IDL_RATIONALE.md` section 6).
pub struct Array<'a, T> {
    repr: Repr<'a, T>,
}

enum Repr<'a, T> {
    Slice(&'a [T]),
    Wire {
        at: Decoder<'a, 'a, NoCap>,
        len: usize,
    },
}

impl<T> Clone for Array<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Array<'_, T> {}

impl<T> Clone for Repr<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Repr<'_, T> {}

impl<'a, T> Array<'a, T> {
    /// An array of the given elements.
    pub const fn new(items: &'a [T]) -> Self {
        Self {
            repr: Repr::Slice(items),
        }
    }

    /// Number of elements.
    pub fn len(&self) -> usize {
        match self.repr {
            Repr::Slice(s) => s.len(),
            Repr::Wire { len, .. } => len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The elements, in order.
    pub fn iter(&self) -> ArrayIter<'a, T>
    where
        T: Decode<'a, NoCap> + Clone,
    {
        ArrayIter {
            repr: self.repr,
            index: 0,
        }
    }
}

impl<T> Default for Array<'_, T> {
    fn default() -> Self {
        Self::new(&[])
    }
}

/// Iterator over an [`Array`]'s elements.
pub struct ArrayIter<'a, T> {
    repr: Repr<'a, T>,
    index: usize,
}

impl<'a, T: Decode<'a, NoCap> + Clone> Iterator for ArrayIter<'a, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let item = match &mut self.repr {
            Repr::Slice(s) => s.get(self.index).cloned(),
            Repr::Wire { at, len } => {
                if self.index < *len {
                    // Validated when the array was decoded, so this cannot
                    // fail; if it did, iteration would just end.
                    T::decode(at).ok()
                } else {
                    None
                }
            }
        };
        if item.is_some() {
            self.index += 1;
        }
        item
    }
}

impl<'a, T: Encode<C> + Decode<'a, NoCap>, C> Encode<C> for Array<'a, T> {
    fn encode(&self, e: &mut Encoder<'_, C>) -> Result<(), EncodeError> {
        e.put_len(self.len())?;
        match self.repr {
            Repr::Slice(s) => {
                for v in s {
                    v.encode(e)?;
                }
            }
            Repr::Wire { mut at, len } => {
                for _ in 0..len {
                    // Validated when the array was decoded.
                    T::decode(&mut at)
                        .map_err(|_| EncodeError::TooLarge)?
                        .encode(e)?;
                }
            }
        }
        Ok(())
    }

    fn encoded_len(&self) -> usize {
        let body = match self.repr {
            Repr::Slice(s) => s.iter().map(|v| Encode::<C>::encoded_len(v)).sum(),
            Repr::Wire { mut at, len } => {
                let mut total = 0usize;
                for _ in 0..len {
                    if let Ok(v) = T::decode(&mut at) {
                        total += Encode::<C>::encoded_len(&v);
                    }
                }
                total
            }
        };
        4 + body
    }

    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

impl<'a, T: Decode<'a, NoCap>, C> Decode<'a, C> for Array<'a, T> {
    fn decode(d: &mut Decoder<'a, '_, C>) -> Result<Self, DecodeError> {
        let len = d.take_len()?;
        // Elements carry no capabilities: decode them without any, so one
        // that claims a capability is malformed.
        let start = d.bytes_only();
        let mut at = start;
        for _ in 0..len {
            T::decode(&mut at)?;
        }
        d.skip_to(&at);
        Ok(Self {
            repr: Repr::Wire {
                at: Decoder::since(start, &at),
                len,
            },
        })
    }

    fn missing() -> Option<Self> {
        Some(Self::new(&[]))
    }
}

impl<'a, T: Decode<'a, NoCap> + Clone + PartialEq> PartialEq for Array<'a, T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<'a, T: Decode<'a, NoCap> + Clone + fmt::Debug> fmt::Debug for Array<'a, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
