//! Namespaced keys and persistent data containers.
//!
//! Keys store `Cow<'static, str>` parts so vanilla constants are allocation-free while
//! parsed keys stay owned; see [`NamespacedKey::from_static`].

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::error::{SdkError, SdkResult};

const DEFAULT_NAMESPACE: &str = "minecraft";

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "String"))]
pub struct NamespacedKey {
    namespace: Cow<'static, str>,
    key: Cow<'static, str>,
}

impl NamespacedKey {
    pub fn new(namespace: impl Into<String>, key: impl Into<String>) -> SdkResult<Self> {
        let namespace = namespace.into();
        let key = key.into();
        if !is_valid_namespace(&namespace) || !is_valid_key(&key) {
            return Err(SdkError::InvalidNamespacedKey(format!("{namespace}:{key}")));
        }
        Ok(Self {
            namespace: Cow::Owned(namespace),
            key: Cow::Owned(key),
        })
    }

    /// Builds a key from trusted `'static` parts without allocating or validating.
    /// Callers are responsible for passing a valid namespace and key.
    pub const fn from_static(namespace: &'static str, key: &'static str) -> Self {
        Self {
            namespace: Cow::Borrowed(namespace),
            key: Cow::Borrowed(key),
        }
    }

    /// Builds a trusted `minecraft:` key without allocating; see [`Self::from_static`].
    pub const fn minecraft_static(key: &'static str) -> Self {
        Self::from_static(DEFAULT_NAMESPACE, key)
    }

    pub fn minecraft(key: impl Into<String>) -> SdkResult<Self> {
        Self::new(DEFAULT_NAMESPACE, key)
    }

    pub fn parse(raw: &str) -> SdkResult<Self> {
        match raw.split_once(':') {
            Some((namespace, key)) => Self::new(namespace, key),
            None => Self::minecraft(raw),
        }
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

fn is_valid_namespace(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn is_valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'/' | b'.' | b'_' | b'-')
        })
}

impl fmt::Display for NamespacedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.key)
    }
}

impl FromStr for NamespacedKey {
    type Err = SdkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for NamespacedKey {
    type Error = SdkError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for NamespacedKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PdcValue {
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
    Container(PersistentDataContainer),
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PersistentDataContainer {
    entries: BTreeMap<NamespacedKey, PdcValue>,
}

impl PersistentDataContainer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: NamespacedKey, value: PdcValue) -> Option<PdcValue> {
        self.entries.insert(key, value)
    }

    pub fn get(&self, key: &NamespacedKey) -> Option<&PdcValue> {
        self.entries.get(key)
    }

    pub fn get_string(&self, key: &NamespacedKey) -> Option<&str> {
        match self.entries.get(key) {
            Some(PdcValue::String(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn get_i32(&self, key: &NamespacedKey) -> Option<i32> {
        match self.entries.get(key) {
            Some(PdcValue::Int(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_i64(&self, key: &NamespacedKey) -> Option<i64> {
        match self.entries.get(key) {
            Some(PdcValue::Long(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_f64(&self, key: &NamespacedKey) -> Option<f64> {
        match self.entries.get(key) {
            Some(PdcValue::Double(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_container(&self, key: &NamespacedKey) -> Option<&PersistentDataContainer> {
        match self.entries.get(key) {
            Some(PdcValue::Container(c)) => Some(c),
            _ => None,
        }
    }

    pub fn has(&self, key: &NamespacedKey) -> bool {
        self.entries.contains_key(key)
    }

    pub fn remove(&mut self, key: &NamespacedKey) -> Option<PdcValue> {
        self.entries.remove(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &NamespacedKey> {
        self.entries.keys()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_namespaced_key_cases() {
        let cases = [
            ("minecraft", "diamond_sword", true),
            ("sunrise-sdk.v2_0", "items/weapons/iron.sword-1", true),
            ("Minecraft", "stone", false),
            ("minecraft", "Diamond_Sword", false),
            ("my/plugin", "item", false),
            ("", "stone", false),
            ("minecraft", "", false),
            ("minecraft", "diamond sword", false),
            ("minecraft", "a:b", false),
            ("plugin!", "item@1", false),
        ];

        for (ns, key, expected_valid) in cases {
            let res = NamespacedKey::new(ns, key);
            assert_eq!(
                res.is_ok(),
                expected_valid,
                "case ({ns:?}, {key:?}) expected valid={expected_valid}"
            );
            if !expected_valid {
                assert!(matches!(res, Err(SdkError::InvalidNamespacedKey(_))));
            }
        }
    }

    #[test]
    fn parse_and_minecraft_helpers() -> SdkResult<()> {
        let explicit = NamespacedKey::parse("sunrise:custom/item_1")?;
        assert_eq!(explicit.namespace(), "sunrise");
        assert_eq!(explicit.key(), "custom/item_1");
        assert_eq!(explicit.to_string(), "sunrise:custom/item_1");

        let defaulted = NamespacedKey::parse("diamond_sword")?;
        assert_eq!(defaulted, NamespacedKey::minecraft("diamond_sword")?);
        assert_eq!(defaulted.namespace(), "minecraft");
        assert_eq!(defaulted.key(), "diamond_sword");

        let from_str: NamespacedKey = "my_plugin:foo/bar".parse()?;
        assert_eq!(from_str.namespace(), "my_plugin");
        assert_eq!(from_str.key(), "foo/bar");

        let try_from = NamespacedKey::try_from("my_plugin:baz".to_owned())?;
        assert_eq!(try_from.to_string(), "my_plugin:baz");

        assert!(NamespacedKey::parse("").is_err());
        assert!(NamespacedKey::parse(":stone").is_err());
        assert!(NamespacedKey::parse("minecraft:").is_err());
        assert!(NamespacedKey::parse("a:b:c").is_err());
        assert!(NamespacedKey::parse("Upper:key").is_err());
        assert!(NamespacedKey::parse("ns:Key").is_err());
        assert!(NamespacedKey::parse("ns:has space").is_err());
        Ok(())
    }

    #[test]
    fn static_constructors_round_trip_to_string() -> SdkResult<()> {
        let vanilla = NamespacedKey::minecraft_static("diamond_sword");
        assert_eq!(vanilla.to_string(), "minecraft:diamond_sword");
        assert_eq!(vanilla.namespace(), "minecraft");
        assert_eq!(vanilla.key(), "diamond_sword");
        assert_eq!(NamespacedKey::parse(&vanilla.to_string())?, vanilla);

        let custom = NamespacedKey::from_static("sunrise", "items/ruby");
        assert_eq!(custom.to_string(), "sunrise:items/ruby");
        assert_eq!(custom, NamespacedKey::new("sunrise", "items/ruby")?);
        Ok(())
    }

    #[test]
    fn pdc_crud_and_typed_getters() -> SdkResult<()> {
        let mut pdc = PersistentDataContainer::new();
        assert!(pdc.is_empty());
        assert_eq!(pdc.len(), 0);

        let k_str = NamespacedKey::new("sunrise", "name")?;
        let k_i32 = NamespacedKey::new("sunrise", "level")?;
        let k_i64 = NamespacedKey::new("sunrise", "xp")?;
        let k_f64 = NamespacedKey::new("sunrise", "multiplier")?;
        let k_sub = NamespacedKey::new("sunrise", "nested")?;
        let k_misc = NamespacedKey::new("sunrise", "bytes")?;

        assert!(
            pdc.set(k_str.clone(), PdcValue::String("Excalibur".into()))
                .is_none()
        );
        assert!(pdc.set(k_i32.clone(), PdcValue::Int(42)).is_none());
        assert!(
            pdc.set(k_i64.clone(), PdcValue::Long(9_000_000_000))
                .is_none()
        );
        assert!(pdc.set(k_f64.clone(), PdcValue::Double(1.5)).is_none());
        assert!(
            pdc.set(k_misc.clone(), PdcValue::ByteArray(vec![1, -2, 3]))
                .is_none()
        );

        let mut nested = PersistentDataContainer::new();
        let inner_key = NamespacedKey::minecraft("flag")?;
        nested.set(inner_key.clone(), PdcValue::Byte(1));
        pdc.set(k_sub.clone(), PdcValue::Container(nested));

        assert!(!pdc.is_empty());
        assert_eq!(pdc.len(), 6);
        assert!(pdc.has(&k_str));

        assert_eq!(pdc.get_string(&k_str), Some("Excalibur"));
        assert_eq!(pdc.get_i32(&k_i32), Some(42));
        assert_eq!(pdc.get_i64(&k_i64), Some(9_000_000_000));
        assert_eq!(pdc.get_f64(&k_f64), Some(1.5));
        assert_eq!(pdc.get(&k_misc), Some(&PdcValue::ByteArray(vec![1, -2, 3])));

        let sub = pdc.get_container(&k_sub);
        assert!(sub.is_some());
        if let Some(sub) = sub {
            assert_eq!(sub.get(&inner_key), Some(&PdcValue::Byte(1)));
        }

        assert_eq!(pdc.get_i32(&k_str), None);
        assert_eq!(pdc.get_string(&k_i32), None);
        assert_eq!(pdc.get_i64(&k_i32), None);
        assert_eq!(pdc.get_f64(&k_i32), None);
        assert_eq!(pdc.get_container(&k_str), None);

        let keys: Vec<&NamespacedKey> = pdc.keys().collect();
        assert_eq!(keys.len(), 6);
        assert_eq!(keys[0], &k_misc);

        let removed = pdc.remove(&k_i32);
        assert_eq!(removed, Some(PdcValue::Int(42)));
        assert!(!pdc.has(&k_i32));
        assert_eq!(pdc.len(), 5);
        Ok(())
    }

    #[test]
    fn pdc_all_value_variants_roundtrip() -> SdkResult<()> {
        let mut pdc = PersistentDataContainer::new();
        let variants = [
            ("b", PdcValue::Byte(-128)),
            ("s", PdcValue::Short(1024)),
            ("i", PdcValue::Int(-7)),
            ("l", PdcValue::Long(i64::MAX)),
            ("f", PdcValue::Float(2.5)),
            ("d", PdcValue::Double(3.25)),
            ("str", PdcValue::String("hello".into())),
            ("ba", PdcValue::ByteArray(vec![0, 1])),
            ("ia", PdcValue::IntArray(vec![10, 20])),
            ("la", PdcValue::LongArray(vec![100, 200])),
            ("c", PdcValue::Container(PersistentDataContainer::new())),
        ];

        for (k, v) in variants {
            let key = NamespacedKey::minecraft(k)?;
            pdc.set(key.clone(), v.clone());
            assert_eq!(pdc.get(&key), Some(&v));
        }
        assert_eq!(pdc.len(), 11);
        Ok(())
    }
}
