//! Owned NBT values and the binary form the persistent-data container stores.
//!
//! The module is the SDK-side mirror of the engine's NBT tree: an owned value type plus the
//! big-endian byte form that [`Entity::set_persistent_data`](crate::entity::Entity::set_persistent_data)
//! accepts and [`Entity::pdc`](crate::entity::Entity::pdc) returns. It depends on `std` only, in
//! keeping with the crate's zero-dependency policy.
//!
//! # Byte form
//!
//! A document is one root tag:
//!
//! ```text
//! tag id : u8
//! name   : u16 byte length + Java modified UTF-8 bytes   (the root name is empty)
//! payload
//! ```
//!
//! A compound payload is a sequence of `tag id | name | payload` entries ended by a `0x00` End
//! tag. A list payload is `element tag id : u8`, `length : i32`, then `length` payloads; an empty
//! list carries element id `0`. Strings are Java modified UTF-8 behind a `u16` byte length.
//! Arrays are `length : i32` followed by their big-endian elements. Everything else is
//! big-endian: `i16`, `i32`, `i64`, and the IEEE-754 bit patterns of `f32`/`f64`.
//!
//! The same format is written by `NbtIo.write` on the host, so bytes produced here can be handed
//! to `set_persistent_data` and read back by the engine, and bytes the engine stored can be
//! decoded here.
//!
//! # Recursion limits
//!
//! Compounds and lists nest at most [`MAX_DEPTH`] levels. [`NbtValue::to_bytes`] and
//! [`NbtValue::from_bytes`] return [`NbtError::DepthExceeded`] past that limit instead of
//! recursing without bound; the limit matches the host's own read limit of 512.
//!
//! Logging is bounded separately: [`fmt::Debug`] expands at most [`DEBUG_DEPTH`] container levels
//! and prints `...` below that, so `println!("{tree:?}")` on a pathological tree cannot blow the
//! stack either.
//!
//! # Example
//!
//! ```
//! use sunrise_plugin_sdk::nbt::{NbtCompound, NbtValue};
//!
//! # fn main() -> Result<(), sunrise_plugin_sdk::nbt::NbtError> {
//! let mut root = NbtCompound::new();
//! root.insert("level", NbtValue::Int(42));
//! root.insert("name", NbtValue::String("Excalibur".into()));
//!
//! let bytes = root.to_bytes()?;
//! assert_eq!(NbtCompound::from_bytes(&bytes)?, root);
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;
use std::fmt;

/// The most compound and list levels [`NbtValue::to_bytes`] and [`NbtValue::from_bytes`] accept,
/// matching the host's `Limits::max_depth`. A tree one level deeper is refused with
/// [`NbtError::DepthExceeded`].
pub const MAX_DEPTH: usize = 512;

/// The container levels [`fmt::Debug`] expands before it prints `...`. The root is level 0.
pub const DEBUG_DEPTH: usize = 4;

/// The longest string or key [`NbtValue::to_bytes`] writes, the most a `u16` byte length holds.
pub const MAX_STRING_BYTES: usize = 65_535;

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_SHORT: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_FLOAT: u8 = 5;
const TAG_DOUBLE: u8 = 6;
const TAG_BYTE_ARRAY: u8 = 7;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;
const TAG_INT_ARRAY: u8 = 11;
const TAG_LONG_ARRAY: u8 = 12;

/// An owned NBT tag.
///
/// `Float` and `Double` hold the values themselves; the bit pattern is written when encoding.
/// `ByteArray` holds Java's signed bytes, matching [`PdcValue::ByteArray`](crate::pdc::PdcValue).
///
/// A `List` is homogeneous as NBT requires: every element must report the same [`tag_id`], and
/// encoding a mixed list returns [`NbtError::HeterogeneousList`]. An empty list is written with
/// element id `0`.
///
/// [`tag_id`]: NbtValue::tag_id
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    List(Vec<NbtValue>),
    Compound(NbtCompound),
}

impl NbtValue {
    /// The numeric tag id NBT stores in front of this value.
    pub const fn tag_id(&self) -> u8 {
        match self {
            Self::Byte(_) => TAG_BYTE,
            Self::Short(_) => TAG_SHORT,
            Self::Int(_) => TAG_INT,
            Self::Long(_) => TAG_LONG,
            Self::Float(_) => TAG_FLOAT,
            Self::Double(_) => TAG_DOUBLE,
            Self::String(_) => TAG_STRING,
            Self::ByteArray(_) => TAG_BYTE_ARRAY,
            Self::IntArray(_) => TAG_INT_ARRAY,
            Self::LongArray(_) => TAG_LONG_ARRAY,
            Self::List(_) => TAG_LIST,
            Self::Compound(_) => TAG_COMPOUND,
        }
    }

    /// The compound behind this value, if it is one.
    pub const fn as_compound(&self) -> Option<&NbtCompound> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    /// Encodes this value as a root tag with an empty name.
    ///
    /// # Errors
    ///
    /// [`NbtError::DepthExceeded`] past [`MAX_DEPTH`] container levels,
    /// [`NbtError::HeterogeneousList`] for a list mixing tag types,
    /// [`NbtError::StringTooLong`] past [`MAX_STRING_BYTES`], and
    /// [`NbtError::LengthOverflow`] for an array longer than `i32::MAX`.
    pub fn to_bytes(&self) -> Result<Vec<u8>, NbtError> {
        encode_root(self)
    }

    /// Decodes one root tag and refuses trailing bytes.
    ///
    /// # Errors
    ///
    /// [`NbtError::Truncated`] when the input ends inside a tag,
    /// [`NbtError::UnknownTagType`] for an id NBT does not define,
    /// [`NbtError::DepthExceeded`] past [`MAX_DEPTH`] container levels,
    /// [`NbtError::UnexpectedEnd`] for an End root or a non-empty End list, and
    /// [`NbtError::TrailingBytes`] when bytes follow the root.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NbtError> {
        let mut reader = Reader::new(bytes);
        let id = reader.u8()?;
        if id == TAG_END {
            return Err(NbtError::UnexpectedEnd);
        }
        reader.skip_name()?;
        let value = reader.payload(id, 0)?;
        if reader.remaining() != 0 {
            return Err(NbtError::TrailingBytes {
                offset: reader.position(),
            });
        }
        Ok(value)
    }
}

/// An ordered NBT compound.
///
/// Entries live in a [`BTreeMap`], so iteration and encoding are in lexicographic key order. That
/// makes the encoded bytes deterministic and the allocation profile reproducible.
#[derive(Clone, Default, PartialEq)]
pub struct NbtCompound {
    entries: BTreeMap<String, NbtValue>,
}

impl NbtCompound {
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, key: impl Into<String>, value: NbtValue) -> Option<NbtValue> {
        self.entries.insert(key.into(), value)
    }

    pub fn get(&self, key: &str) -> Option<&NbtValue> {
        self.entries.get(key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut NbtValue> {
        self.entries.get_mut(key)
    }

    pub fn remove(&mut self, key: &str) -> Option<NbtValue> {
        self.entries.remove(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &NbtValue)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn values(&self) -> impl Iterator<Item = &NbtValue> {
        self.entries.values()
    }

    pub fn get_byte(&self, key: &str) -> Option<i8> {
        match self.entries.get(key) {
            Some(NbtValue::Byte(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_short(&self, key: &str) -> Option<i16> {
        match self.entries.get(key) {
            Some(NbtValue::Short(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_int(&self, key: &str) -> Option<i32> {
        match self.entries.get(key) {
            Some(NbtValue::Int(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_long(&self, key: &str) -> Option<i64> {
        match self.entries.get(key) {
            Some(NbtValue::Long(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_float(&self, key: &str) -> Option<f32> {
        match self.entries.get(key) {
            Some(NbtValue::Float(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_double(&self, key: &str) -> Option<f64> {
        match self.entries.get(key) {
            Some(NbtValue::Double(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn get_string(&self, key: &str) -> Option<&str> {
        match self.entries.get(key) {
            Some(NbtValue::String(value)) => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn get_byte_array(&self, key: &str) -> Option<&[i8]> {
        match self.entries.get(key) {
            Some(NbtValue::ByteArray(value)) => Some(value.as_slice()),
            _ => None,
        }
    }

    pub fn get_int_array(&self, key: &str) -> Option<&[i32]> {
        match self.entries.get(key) {
            Some(NbtValue::IntArray(value)) => Some(value.as_slice()),
            _ => None,
        }
    }

    pub fn get_long_array(&self, key: &str) -> Option<&[i64]> {
        match self.entries.get(key) {
            Some(NbtValue::LongArray(value)) => Some(value.as_slice()),
            _ => None,
        }
    }

    pub fn get_list(&self, key: &str) -> Option<&[NbtValue]> {
        match self.entries.get(key) {
            Some(NbtValue::List(value)) => Some(value.as_slice()),
            _ => None,
        }
    }

    pub fn get_compound(&self, key: &str) -> Option<&NbtCompound> {
        match self.entries.get(key) {
            Some(NbtValue::Compound(value)) => Some(value),
            _ => None,
        }
    }

    /// Encodes this compound as an unnamed root tag, the form a PDC blob takes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, NbtError> {
        let mut out = Vec::new();
        out.push(TAG_COMPOUND);
        out.extend_from_slice(&[0, 0]);
        write_compound(&mut out, self, 0)?;
        Ok(out)
    }

    /// Decodes a root tag and requires it to be a compound.
    ///
    /// # Errors
    ///
    /// Every [`NbtValue::from_bytes`] error, plus [`NbtError::NotACompound`] when the root holds
    /// another tag type.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NbtError> {
        match NbtValue::from_bytes(bytes)? {
            NbtValue::Compound(map) => Ok(map),
            _ => Err(NbtError::NotACompound),
        }
    }
}

/// Why an NBT document could not be encoded or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NbtError {
    /// The input ended inside a tag.
    Truncated { offset: usize },
    /// Bytes were left after the root tag.
    TrailingBytes { offset: usize },
    /// An End tag appeared where a value was required.
    UnexpectedEnd,
    /// A tag id NBT does not define.
    UnknownTagType(u8),
    /// An array or list declared a negative length.
    NegativeLength { offset: usize },
    /// An array length does not fit the `i32` the format stores.
    LengthOverflow { len: usize },
    /// Compounds or lists nested past [`MAX_DEPTH`].
    DepthExceeded { limit: usize },
    /// A list holds elements with different tag ids.
    HeterogeneousList,
    /// A string or key is longer than [`MAX_STRING_BYTES`] once encoded.
    StringTooLong { len: usize, limit: usize },
    /// A string or key is not valid Java modified UTF-8.
    InvalidModifiedUtf8 { offset: usize },
    /// The root tag is not a compound.
    NotACompound,
}

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { offset } => {
                write!(f, "NBT input ends inside a tag at byte {offset}")
            }
            Self::TrailingBytes { offset } => {
                write!(f, "trailing bytes after the NBT root tag at byte {offset}")
            }
            Self::UnexpectedEnd => f.write_str("unexpected NBT End tag"),
            Self::UnknownTagType(id) => write!(f, "unknown NBT tag id {id}"),
            Self::NegativeLength { offset } => write!(f, "negative NBT length at byte {offset}"),
            Self::LengthOverflow { len } => {
                write!(f, "NBT length {len} does not fit a 32-bit length")
            }
            Self::DepthExceeded { limit } => {
                write!(f, "NBT nesting exceeds the {limit}-level limit")
            }
            Self::HeterogeneousList => f.write_str("NBT list mixes element types"),
            Self::StringTooLong { len, limit } => {
                write!(
                    f,
                    "NBT string of {len} encoded bytes exceeds the {limit}-byte limit"
                )
            }
            Self::InvalidModifiedUtf8 { offset } => {
                write!(f, "invalid Java modified UTF-8 at byte {offset}")
            }
            Self::NotACompound => f.write_str("NBT root tag is not a compound"),
        }
    }
}

impl std::error::Error for NbtError {}

fn encode_root(value: &NbtValue) -> Result<Vec<u8>, NbtError> {
    let mut out = Vec::new();
    out.push(value.tag_id());
    out.extend_from_slice(&[0, 0]);
    write_payload(&mut out, value, 0)?;
    Ok(out)
}

fn enter(depth: usize) -> Result<(), NbtError> {
    if depth < MAX_DEPTH {
        Ok(())
    } else {
        Err(NbtError::DepthExceeded { limit: MAX_DEPTH })
    }
}

fn write_len(out: &mut Vec<u8>, len: usize) -> Result<(), NbtError> {
    let len = i32::try_from(len).map_err(|_| NbtError::LengthOverflow { len })?;
    out.extend_from_slice(&len.to_be_bytes());
    Ok(())
}

fn write_text(out: &mut Vec<u8>, text: &str) -> Result<(), NbtError> {
    let len = modified_utf8_len(text);
    if len > MAX_STRING_BYTES {
        return Err(NbtError::StringTooLong {
            len,
            limit: MAX_STRING_BYTES,
        });
    }
    out.extend_from_slice(&(len as u16).to_be_bytes());
    for unit in text.encode_utf16() {
        match unit {
            0 => out.extend_from_slice(&[0xC0, 0x80]),
            1..=0x7F => out.push(unit as u8),
            0x80..=0x7FF => {
                out.extend_from_slice(&[0xC0 | (unit >> 6) as u8, 0x80 | (unit & 0x3F) as u8])
            }
            _ => out.extend_from_slice(&[
                0xE0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 0x3F) as u8,
                0x80 | (unit & 0x3F) as u8,
            ]),
        }
    }
    Ok(())
}

fn write_compound(out: &mut Vec<u8>, map: &NbtCompound, depth: usize) -> Result<(), NbtError> {
    enter(depth)?;
    for (key, value) in map.iter() {
        out.push(value.tag_id());
        write_text(out, key)?;
        write_payload(out, value, depth + 1)?;
    }
    out.push(TAG_END);
    Ok(())
}

fn write_payload(out: &mut Vec<u8>, value: &NbtValue, depth: usize) -> Result<(), NbtError> {
    match value {
        NbtValue::Byte(value) => out.push(*value as u8),
        NbtValue::Short(value) => out.extend_from_slice(&value.to_be_bytes()),
        NbtValue::Int(value) => out.extend_from_slice(&value.to_be_bytes()),
        NbtValue::Long(value) => out.extend_from_slice(&value.to_be_bytes()),
        NbtValue::Float(value) => out.extend_from_slice(&value.to_bits().to_be_bytes()),
        NbtValue::Double(value) => out.extend_from_slice(&value.to_bits().to_be_bytes()),
        NbtValue::String(value) => write_text(out, value)?,
        NbtValue::ByteArray(values) => {
            write_len(out, values.len())?;
            out.extend(values.iter().map(|value| *value as u8));
        }
        NbtValue::IntArray(values) => {
            write_len(out, values.len())?;
            for value in values {
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
        NbtValue::LongArray(values) => {
            write_len(out, values.len())?;
            for value in values {
                out.extend_from_slice(&value.to_be_bytes());
            }
        }
        NbtValue::List(values) => {
            enter(depth)?;
            let element_id = match values.first() {
                Some(first) => first.tag_id(),
                None => TAG_END,
            };
            out.push(element_id);
            write_len(out, values.len())?;
            for value in values {
                if value.tag_id() != element_id {
                    return Err(NbtError::HeterogeneousList);
                }
                write_payload(out, value, depth + 1)?;
            }
        }
        NbtValue::Compound(map) => write_compound(out, map, depth)?,
    }
    Ok(())
}

fn modified_utf8_len(text: &str) -> usize {
    text.encode_utf16()
        .map(|unit| match unit {
            0 | 0x80..=0x7FF => 2,
            1..=0x7F => 1,
            _ => 3,
        })
        .sum()
}

fn decode_modified_utf8(bytes: &[u8]) -> Result<String, usize> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let lead = bytes[index];
        if lead < 0x80 {
            units.push(u16::from(lead));
            index += 1;
        } else if lead & 0xE0 == 0xC0 {
            let Some(&next) = bytes.get(index + 1) else {
                return Err(index);
            };
            if next & 0xC0 != 0x80 {
                return Err(index);
            }
            units.push(((u16::from(lead) & 0x1F) << 6) | (u16::from(next) & 0x3F));
            index += 2;
        } else if lead & 0xF0 == 0xE0 {
            let (Some(&second), Some(&third)) = (bytes.get(index + 1), bytes.get(index + 2)) else {
                return Err(index);
            };
            if second & 0xC0 != 0x80 || third & 0xC0 != 0x80 {
                return Err(index);
            }
            units.push(
                ((u16::from(lead) & 0x0F) << 12)
                    | ((u16::from(second) & 0x3F) << 6)
                    | (u16::from(third) & 0x3F),
            );
            index += 3;
        } else {
            return Err(index);
        }
    }
    // A lone surrogate cannot live in a `String`; the host reads such a name lossily too.
    Ok(String::from_utf16_lossy(&units))
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    const fn position(&self) -> usize {
        self.pos
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], NbtError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(NbtError::Truncated { offset: self.pos })?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(NbtError::Truncated { offset: self.pos })?;
        self.pos = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], NbtError> {
        let slice = self.take(N)?;
        let mut bytes = [0; N];
        bytes.copy_from_slice(slice);
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, NbtError> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8, NbtError> {
        Ok(self.u8()? as i8)
    }

    fn i16(&mut self) -> Result<i16, NbtError> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    fn u16(&mut self) -> Result<u16, NbtError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, NbtError> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    fn i64(&mut self) -> Result<i64, NbtError> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32, NbtError> {
        Ok(f32::from_bits(u32::from_be_bytes(self.array()?)))
    }

    fn f64(&mut self) -> Result<f64, NbtError> {
        Ok(f64::from_bits(u64::from_be_bytes(self.array()?)))
    }

    fn length(&mut self) -> Result<usize, NbtError> {
        let offset = self.pos;
        let raw = self.i32()?;
        usize::try_from(raw).map_err(|_| NbtError::NegativeLength { offset })
    }

    fn need(&self, len: usize, width: usize) -> Result<(), NbtError> {
        match len.checked_mul(width) {
            Some(bytes) if bytes <= self.remaining() => Ok(()),
            _ => Err(NbtError::Truncated { offset: self.pos }),
        }
    }

    fn text(&mut self) -> Result<String, NbtError> {
        let len = usize::from(self.u16()?);
        let offset = self.pos;
        let bytes = self.take(len)?;
        decode_modified_utf8(bytes).map_err(|_| NbtError::InvalidModifiedUtf8 { offset })
    }

    fn skip_name(&mut self) -> Result<(), NbtError> {
        let len = usize::from(self.u16()?);
        self.take(len)?;
        Ok(())
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<NbtValue, NbtError> {
        Ok(match id {
            TAG_BYTE => NbtValue::Byte(self.i8()?),
            TAG_SHORT => NbtValue::Short(self.i16()?),
            TAG_INT => NbtValue::Int(self.i32()?),
            TAG_LONG => NbtValue::Long(self.i64()?),
            TAG_FLOAT => NbtValue::Float(self.f32()?),
            TAG_DOUBLE => NbtValue::Double(self.f64()?),
            TAG_BYTE_ARRAY => {
                let len = self.length()?;
                let bytes = self.take(len)?;
                NbtValue::ByteArray(bytes.iter().map(|byte| *byte as i8).collect())
            }
            TAG_STRING => NbtValue::String(self.text()?),
            TAG_LIST => {
                enter(depth)?;
                self.list(depth + 1)?
            }
            TAG_COMPOUND => {
                enter(depth)?;
                NbtValue::Compound(self.compound(depth + 1)?)
            }
            TAG_INT_ARRAY => {
                let len = self.length()?;
                self.need(len, 4)?;
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.i32()?);
                }
                NbtValue::IntArray(values)
            }
            TAG_LONG_ARRAY => {
                let len = self.length()?;
                self.need(len, 8)?;
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.i64()?);
                }
                NbtValue::LongArray(values)
            }
            TAG_END => return Err(NbtError::UnexpectedEnd),
            other => return Err(NbtError::UnknownTagType(other)),
        })
    }

    fn list(&mut self, depth: usize) -> Result<NbtValue, NbtError> {
        let id = self.u8()?;
        let len = self.length()?;
        if id == TAG_END {
            if len == 0 {
                return Ok(NbtValue::List(Vec::new()));
            }
            return Err(NbtError::UnexpectedEnd);
        }
        if id > TAG_LONG_ARRAY {
            return Err(NbtError::UnknownTagType(id));
        }
        // Every element occupies at least one byte, so the length is bounded by the input left.
        self.need(len, 1)?;
        let mut values = Vec::with_capacity(len);
        for _ in 0..len {
            values.push(self.payload(id, depth)?);
        }
        Ok(NbtValue::List(values))
    }

    fn compound(&mut self, depth: usize) -> Result<NbtCompound, NbtError> {
        let mut map = NbtCompound::new();
        loop {
            let id = self.u8()?;
            if id == TAG_END {
                return Ok(map);
            }
            let key = self.text()?;
            let value = self.payload(id, depth)?;
            map.insert(key, value);
        }
    }
}

impl fmt::Debug for NbtCompound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_at(f, 0)
    }
}

impl NbtCompound {
    fn fmt_at(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        if depth >= DEBUG_DEPTH {
            return f.write_str("...");
        }
        f.debug_map()
            .entries(
                self.entries
                    .iter()
                    .map(|(key, value)| (key, NbtAt(value, depth + 1))),
            )
            .finish()
    }
}

impl fmt::Debug for NbtValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_at(f, 0)
    }
}

impl NbtValue {
    fn fmt_at(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        match self {
            Self::Byte(value) => f.debug_tuple("Byte").field(value).finish(),
            Self::Short(value) => f.debug_tuple("Short").field(value).finish(),
            Self::Int(value) => f.debug_tuple("Int").field(value).finish(),
            Self::Long(value) => f.debug_tuple("Long").field(value).finish(),
            Self::Float(value) => f.debug_tuple("Float").field(value).finish(),
            Self::Double(value) => f.debug_tuple("Double").field(value).finish(),
            Self::String(value) => f.debug_tuple("String").field(value).finish(),
            Self::ByteArray(value) => f.debug_tuple("ByteArray").field(value).finish(),
            Self::IntArray(value) => f.debug_tuple("IntArray").field(value).finish(),
            Self::LongArray(value) => f.debug_tuple("LongArray").field(value).finish(),
            Self::List(values) => {
                if depth >= DEBUG_DEPTH {
                    return f.write_str("...");
                }
                f.debug_list()
                    .entries(values.iter().map(|value| NbtAt(value, depth + 1)))
                    .finish()
            }
            Self::Compound(map) => map.fmt_at(f, depth),
        }
    }
}

struct NbtAt<'a>(&'a NbtValue, usize);

impl fmt::Debug for NbtAt<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt_at(f, self.1)
    }
}

#[cfg(test)]
pub(crate) mod alloc_probe {
    //! Counts allocations made by the current thread while a workload runs. Other test threads
    //! are ignored, so the profile stays reproducible under the parallel test harness.

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    pub struct CountingAllocator;

    thread_local! {
        static ENABLED: Cell<bool> = const { Cell::new(false) };
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
        static BYTES: Cell<usize> = const { Cell::new(0) };
    }

    #[global_allocator]
    static GLOBAL: CountingAllocator = CountingAllocator;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Profile {
        pub allocations: usize,
        pub bytes: usize,
    }

    fn record(bytes: usize) {
        if ENABLED.try_with(|enabled| enabled.get()).unwrap_or(false) {
            let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
            let _ = BYTES.try_with(|total| total.set(total.get() + bytes));
        }
    }

    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            record(new_size);
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    pub fn measure<T>(work: impl FnOnce() -> T) -> (T, Profile) {
        ALLOCATIONS.with(|count| count.set(0));
        BYTES.with(|total| total.set(0));
        ENABLED.with(|enabled| enabled.set(true));
        let value = work();
        ENABLED.with(|enabled| enabled.set(false));
        let profile = Profile {
            allocations: ALLOCATIONS.with(Cell::get),
            bytes: BYTES.with(Cell::get),
        };
        (value, profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(depth: usize) -> NbtValue {
        let mut value = NbtValue::Byte(1);
        for _ in 0..depth {
            let mut map = NbtCompound::new();
            map.insert("child", value);
            value = NbtValue::Compound(map);
        }
        value
    }

    fn node_count(value: &NbtValue) -> usize {
        match value {
            NbtValue::List(values) => 1 + values.iter().map(node_count).sum::<usize>(),
            NbtValue::Compound(map) => 1 + map.values().map(node_count).sum::<usize>(),
            _ => 1,
        }
    }

    fn tree_node_count(map: &NbtCompound) -> usize {
        1 + map.values().map(node_count).sum::<usize>()
    }

    fn sample_tree() -> NbtCompound {
        let mut root = NbtCompound::new();
        for section in 0..10 {
            let mut map = NbtCompound::new();
            for entry in 0..98 {
                let value = match entry % 4 {
                    0 => NbtValue::Int(entry),
                    1 => NbtValue::Long(entry as i64 * 7),
                    2 => NbtValue::String(format!("value-{entry}")),
                    _ => NbtValue::Byte((entry as i8).wrapping_neg()),
                };
                map.insert(format!("entry-{entry:02}"), value);
            }
            if section == 0 {
                for extra in 0..9 {
                    map.insert(format!("extra-{extra}"), NbtValue::Short(extra));
                }
            }
            root.insert(format!("section-{section}"), NbtValue::Compound(map));
        }
        root
    }

    #[test]
    fn every_variant_round_trips() -> Result<(), NbtError> {
        let mut nested_map = NbtCompound::new();
        nested_map.insert("flag", NbtValue::Byte(-1));
        nested_map.insert("message", NbtValue::String("héllo, 世界".into()));

        let mut root = NbtCompound::new();
        root.insert("byte", NbtValue::Byte(-128));
        root.insert("short", NbtValue::Short(-1024));
        root.insert("int", NbtValue::Int(-7));
        root.insert("long", NbtValue::Long(i64::MIN));
        root.insert("float", NbtValue::Float(2.5));
        root.insert("double", NbtValue::Double(-3.25));
        root.insert("string", NbtValue::String("hello".into()));
        root.insert("empty", NbtValue::String(String::new()));
        root.insert("nul", NbtValue::String("a\0b".into()));
        root.insert("emoji", NbtValue::String("🧱".into()));
        root.insert("bytes", NbtValue::ByteArray(vec![-128, 0, 127]));
        root.insert("ints", NbtValue::IntArray(vec![-2, 0, 2]));
        root.insert("longs", NbtValue::LongArray(vec![i64::MIN, 0, i64::MAX]));
        root.insert("empty-list", NbtValue::List(Vec::new()));
        root.insert(
            "list",
            NbtValue::List(vec![NbtValue::Int(1), NbtValue::Int(2)]),
        );
        root.insert("compound", NbtValue::Compound(nested_map));

        let bytes = root.to_bytes()?;
        let decoded = NbtCompound::from_bytes(&bytes)?;
        assert_eq!(decoded, root);
        assert_eq!(decoded.to_bytes()?, bytes);
        Ok(())
    }

    #[test]
    fn golden_bytes_match_the_wire_format() -> Result<(), NbtError> {
        let mut root = NbtCompound::new();
        root.insert("a", NbtValue::Int(1));

        let expected = [
            0x0A, // root compound
            0x00, 0x00, // empty root name
            0x03, // Int entry
            0x00, 0x01, b'a', // key "a"
            0x00, 0x00, 0x00, 0x01, // 1i32
            0x00, // End
        ];

        assert_eq!(root.to_bytes()?, expected);
        assert_eq!(
            NbtCompound::from_bytes(&expected)?,
            root,
            "the decoder accepts bytes the engine wrote"
        );
        Ok(())
    }

    #[test]
    fn empty_compound_is_three_bytes() -> Result<(), NbtError> {
        let root = NbtCompound::new();
        assert_eq!(root.to_bytes()?, [0x0A, 0x00, 0x00, 0x00]);
        Ok(())
    }

    #[test]
    fn encoding_refuses_a_tree_past_the_depth_limit() {
        let deep = nested(MAX_DEPTH + 8);
        assert!(matches!(
            deep.to_bytes(),
            Err(NbtError::DepthExceeded { limit: MAX_DEPTH })
        ));
    }

    #[test]
    fn decoding_refuses_a_tree_past_the_depth_limit() {
        // Each level is a compound with an empty name and an empty payload; the End bytes close
        // them innermost first.
        let mut bytes = Vec::new();
        for _ in 0..MAX_DEPTH + 8 {
            bytes.extend_from_slice(&[TAG_COMPOUND, 0, 0]);
        }
        bytes.extend(std::iter::repeat_n(TAG_END, MAX_DEPTH + 8));

        assert!(matches!(
            NbtValue::from_bytes(&bytes),
            Err(NbtError::DepthExceeded { limit: MAX_DEPTH })
        ));
    }

    #[test]
    fn a_tree_at_the_depth_limit_still_round_trips() -> Result<(), NbtError> {
        let deep = nested(MAX_DEPTH);
        let bytes = deep.to_bytes()?;
        assert_eq!(NbtValue::from_bytes(&bytes)?, deep);
        Ok(())
    }

    #[test]
    fn debug_stops_expanding_past_the_display_limit() {
        let deep = nested(64);
        let text = format!("{deep:?}");
        assert!(text.contains("..."), "truncated debug output: {text}");
        assert!(text.len() < 512, "bounded debug output: {text}");
    }

    #[test]
    fn mixed_lists_are_refused() {
        let list = NbtValue::List(vec![NbtValue::Int(1), NbtValue::Long(2)]);
        assert!(matches!(list.to_bytes(), Err(NbtError::HeterogeneousList)));
    }

    #[test]
    fn decoder_refuses_trailing_bytes_and_unknown_tags() -> Result<(), NbtError> {
        let mut bytes = NbtCompound::new().to_bytes()?;
        bytes.push(0);
        assert!(matches!(
            NbtCompound::from_bytes(&bytes),
            Err(NbtError::TrailingBytes { .. })
        ));

        assert!(matches!(
            NbtValue::from_bytes(&[0x0D, 0, 0]),
            Err(NbtError::UnknownTagType(13))
        ));
        Ok(())
    }

    #[test]
    fn allocation_profile_of_a_1k_node_tree() -> Result<(), NbtError> {
        let (tree, build) = alloc_probe::measure(sample_tree);
        assert_eq!(tree_node_count(&tree), 1_000);

        let (encoded, encode) = alloc_probe::measure(|| tree.to_bytes());
        let encoded = encoded?;
        let (decoded, decode) = alloc_probe::measure(|| NbtCompound::from_bytes(&encoded));
        let decoded = decoded?;
        assert_eq!(decoded, tree);

        println!(
            "1k-node NBT: build {} allocations / {} bytes; encode {} / {}; decode {} / {}; {} encoded bytes",
            build.allocations,
            build.bytes,
            encode.allocations,
            encode.bytes,
            decode.allocations,
            decode.bytes,
            encoded.len()
        );

        assert!(build.allocations > 0);
        assert!(encode.allocations > 0);
        assert!(decode.allocations > 0);
        Ok(())
    }
}
