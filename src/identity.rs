use std::fmt;
use std::str::FromStr;

use crate::error::{SdkError, SdkResult};

/// A player uuid, stored as its 128-bit big-endian value.
///
/// [`PlayerId::new`] is the raw bit-cast: the `u128` is exactly
/// `u128::from_be_bytes(uuid.as_bytes())`, so `new` and [`PlayerId::from_bytes`]
/// are the same mapping (and [`PlayerId::to_bytes`] is its inverse). It is not a
/// runtime entity id: `EntityId` is a separate `u64`, and the SDK never
/// truncates a player uuid into one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct PlayerId(pub u128);

impl PlayerId {
    pub const fn new(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(u128::from_be_bytes(bytes))
    }

    pub const fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    pub fn parse_str(input: &str) -> SdkResult<Self> {
        let bytes = input.as_bytes();
        let value = match bytes.len() {
            32 => parse_hex_u128(bytes.iter().copied()),
            36 => {
                if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
                    return Err(SdkError::InvalidUuid(input.to_owned()));
                }
                let hex_bytes = bytes
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| !matches!(i, 8 | 13 | 18 | 23))
                    .map(|(_, &b)| b);
                parse_hex_u128(hex_bytes)
            }
            _ => None,
        };

        value
            .map(Self)
            .ok_or_else(|| SdkError::InvalidUuid(input.to_owned()))
    }
}

fn parse_hex_u128(bytes: impl Iterator<Item = u8>) -> Option<u128> {
    let mut acc = 0u128;
    for b in bytes {
        let nibble = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return None,
        };
        acc = (acc << 4) | u128::from(nibble);
    }
    Some(acc)
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            (v >> 96) as u32,
            ((v >> 80) & 0xffff) as u16,
            ((v >> 64) & 0xffff) as u16,
            ((v >> 48) & 0xffff) as u16,
            v & 0xffff_ffff_ffff,
        )
    }
}

impl FromStr for PlayerId {
    type Err = SdkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_str(s)
    }
}

impl From<u128> for PlayerId {
    fn from(raw: u128) -> Self {
        Self(raw)
    }
}

impl From<PlayerId> for u128 {
    fn from(id: PlayerId) -> Self {
        id.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerRef {
    pub id: PlayerId,
    pub name: String,
}

impl PlayerRef {
    pub fn new(id: PlayerId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
        }
    }
}

/// A world name.
///
/// The original case is preserved: `WorldId::new("MyWorld").as_str()` returns
/// `"MyWorld"`, so a host's `World#getName` round-trips. Comparisons (`Eq`,
/// `Ord`, `Hash`) use the lowercase form captured at construction, so they stay
/// case-insensitive and existing map lookups keep working.
///
/// This is deliberately an `Eq`-vs-`Display` inconsistency: `"Overworld"` and
/// `"overworld"` compare equal but print differently. It is the same contract a
/// case-insensitive filesystem key has, and the alternative - case-sensitive
/// equality - would silently split one world into two map entries.
///
/// Serialization writes the original case, so a round-trip through serde
/// preserves it.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "String"))]
pub struct WorldId {
    name: String,
    key: String,
}

impl WorldId {
    pub fn new(name: impl Into<String>) -> SdkResult<Self> {
        let raw = name.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(SdkError::InvalidWorldId(raw));
        }
        let name = trimmed.to_owned();
        Ok(Self {
            key: name.to_lowercase(),
            name,
        })
    }

    /// The name exactly as the host supplied it, minus surrounding whitespace.
    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// The lowercase comparison key. Stable for the lifetime of this id.
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl PartialEq for WorldId {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for WorldId {}

impl std::hash::Hash for WorldId {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl PartialOrd for WorldId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WorldId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key.cmp(&other.key)
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for WorldId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

impl fmt::Display for WorldId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl AsRef<str> for WorldId {
    fn as_ref(&self) -> &str {
        &self.name
    }
}

impl FromStr for WorldId {
    type Err = SdkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for WorldId {
    type Error = SdkError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryId(pub u64);

impl InventoryId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for InventoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<u64> for InventoryId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<InventoryId> for u64 {
    fn from(id: InventoryId) -> Self {
        id.0
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for PlayerId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for PlayerId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_str(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RAW: u128 = 0x550e8400_e29b_41d4_a716_446655440000;
    const SAMPLE_HYPHENATED: &str = "550e8400-e29b-41d4-a716-446655440000";
    const SAMPLE_COMPACT: &str = "550e8400e29b41d4a716446655440000";

    #[test]
    fn player_id_conversions_and_bytes() {
        let id = PlayerId::new(SAMPLE_RAW);
        assert_eq!(id.as_u128(), SAMPLE_RAW);
        assert_eq!(PlayerId::from(SAMPLE_RAW), id);
        assert_eq!(u128::from(id), SAMPLE_RAW);
        assert_eq!(PlayerId::default(), PlayerId::new(0));

        let bytes = id.to_bytes();
        assert_eq!(bytes[0], 0x55);
        assert_eq!(bytes[15], 0x00);
        assert_eq!(PlayerId::from_bytes(bytes), id);

        // `new` is the UUID bit-cast, not a runtime entity id.
        assert_eq!(PlayerId::new(u128::from_be_bytes(bytes)), id);
        assert_eq!(
            PlayerId::new(SAMPLE_RAW).to_bytes(),
            SAMPLE_RAW.to_be_bytes()
        );
    }

    #[test]
    fn player_id_parse_and_display_round_trip() -> SdkResult<()> {
        let from_hyphenated = PlayerId::parse_str(SAMPLE_HYPHENATED)?;
        let from_compact = PlayerId::parse_str(SAMPLE_COMPACT)?;
        let from_upper: PlayerId = SAMPLE_HYPHENATED.to_uppercase().parse()?;
        let from_compact_upper: PlayerId = SAMPLE_COMPACT.to_uppercase().parse()?;

        assert_eq!(from_hyphenated, PlayerId::new(SAMPLE_RAW));
        assert_eq!(from_compact, from_hyphenated);
        assert_eq!(from_upper, from_hyphenated);
        assert_eq!(from_compact_upper, from_hyphenated);
        assert_eq!(from_hyphenated.to_string(), SAMPLE_HYPHENATED);

        let zero = PlayerId::new(0);
        assert_eq!(zero.to_string(), "00000000-0000-0000-0000-000000000000");
        assert_eq!(PlayerId::parse_str(&zero.to_string())?, zero);

        let max = PlayerId::new(u128::MAX);
        assert_eq!(max.to_string(), "ffffffff-ffff-ffff-ffff-ffffffffffff");
        assert_eq!(PlayerId::parse_str(&max.to_string())?, max);
        Ok(())
    }

    #[test]
    fn player_id_rejects_invalid_inputs() {
        let invalid_cases = [
            "",
            "550e8400-e29b-41d4-a716-44665544000",
            "550e8400-e29b-41d4-a716-4466554400000",
            "550e8400e29b41d4a71644665544000g",
            "550e8400-e29b-41d4-a716-44665544000g",
            "550e8400_e29b_41d4_a716_446655440000",
            "550e840-0e29b-41d4-a716-446655440000",
            "550e8400-e29b-41d4-a7164-46655440000",
            "550e8400-e29b-41d4-a716-4466554400é0",
        ];

        for bad in invalid_cases {
            assert_eq!(
                PlayerId::parse_str(bad),
                Err(SdkError::InvalidUuid(bad.to_owned())),
                "expected InvalidUuid for {bad:?}"
            );
        }
    }

    #[test]
    fn player_ref_construction_and_equality() {
        let id = PlayerId::new(SAMPLE_RAW);
        let a = PlayerRef::new(id, "Steve");
        let b = PlayerRef::new(id, String::from("Steve"));
        assert_eq!(a, b);
        assert_eq!(a.id, id);
        assert_eq!(a.name, "Steve");
    }

    #[test]
    fn world_id_preserves_case_and_compares_ignoring_it() -> SdkResult<()> {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let w1 = WorldId::new("  Overworld  ")?;
        let w2: WorldId = "OVERWORLD".parse()?;
        let w3 = WorldId::new("overworld")?;

        // The name round-trips; comparisons stay case-insensitive.
        assert_eq!(w1.as_str(), "Overworld");
        assert_eq!(w1.as_ref(), "Overworld");
        assert_eq!(w1.to_string(), "Overworld");
        assert_eq!(w1.key(), "overworld");
        assert_eq!(w1, w2);
        assert_eq!(w1, w3);
        assert_eq!(w1.cmp(&w3), std::cmp::Ordering::Equal);

        let hash = |id: &WorldId| {
            let mut hasher = DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&w1), hash(&w2));
        assert_eq!(hash(&w1), hash(&w3));

        // Display differs while Eq holds: documented, pinned on purpose.
        assert_ne!(w1.to_string(), w3.to_string());
        assert_eq!(w1, w3);

        let nether = WorldId::new("world_nether")?;
        assert!(w1 < nether);
        assert_eq!(WorldId::new("ALPHA")?.as_str(), "ALPHA");
        Ok(())
    }

    #[test]
    fn world_id_rejects_empty_or_whitespace() {
        for bad in ["", "   ", "\t\n"] {
            assert_eq!(
                WorldId::new(bad),
                Err(SdkError::InvalidWorldId(bad.to_owned()))
            );
            assert_eq!(
                bad.parse::<WorldId>(),
                Err(SdkError::InvalidWorldId(bad.to_owned()))
            );
        }
    }

    #[test]
    fn inventory_id_conversions_and_ordering() {
        let id = InventoryId::new(42);
        assert_eq!(id.as_u64(), 42);
        assert_eq!(InventoryId::from(42), id);
        assert_eq!(u64::from(id), 42);
        assert_eq!(InventoryId::default(), InventoryId(0));
        assert_eq!(id.to_string(), "42");
        assert!(InventoryId(1) < InventoryId(2));
    }
}
