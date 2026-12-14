//! Material properties: the questions a [`MaterialId`] alone cannot answer.
//!
//! A material key is only a name. `isBlock`, `isItem`, `isSolid`, `isAir` and
//! `getMaxDurability` are properties of the host's material registry, so they
//! are a capability, not a method on the key:
//!
//! * [`MaterialProperties`] is the host seam. Every answer is `Option`, because
//!   a host that does not know a material must say so instead of pretending it
//!   is not a block (the default-`false` trap this milestone exists to remove).
//! * [`MaterialTable`] is a concrete table a mock host or a plugin can build
//!   without a server. [`MaterialTable::vanilla_subset`] covers the handful of
//!   materials the mapping study cites; it is explicitly not a full dump.

use std::collections::BTreeMap;

use crate::item::MaterialId;

/// A material's durability, when the material is damageable.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Durability {
    /// The material has no durability (a block, food, a saddle, ...).
    NotDamageable,
    /// The maximum damage value (Bukkit's `getMaxDurability`).
    Max(u32),
}

/// One row of a [`MaterialTable`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MaterialEntry {
    pub is_block: bool,
    pub is_item: bool,
    pub is_solid: bool,
    pub is_air: bool,
    pub durability: Option<Durability>,
}

impl MaterialEntry {
    /// A placeable, breakable block that is neither an item nor air.
    pub const fn block() -> Self {
        Self {
            is_block: true,
            is_item: true,
            is_solid: true,
            is_air: false,
            durability: Some(Durability::NotDamageable),
        }
    }

    /// An item with no block form and no durability.
    pub const fn item() -> Self {
        Self {
            is_block: false,
            is_item: true,
            is_solid: false,
            is_air: false,
            durability: Some(Durability::NotDamageable),
        }
    }

    /// A damageable item.
    pub const fn damageable(max: u32) -> Self {
        Self {
            is_block: false,
            is_item: true,
            is_solid: false,
            is_air: false,
            durability: Some(Durability::Max(max)),
        }
    }
}

/// The host seam for material properties.
///
/// Every method returns `Option`: `None` means "this host cannot answer for
/// this material", which is different from "no" and from "not damageable".
pub trait MaterialProperties {
    fn is_block(&self, material: &MaterialId) -> Option<bool>;
    fn is_item(&self, material: &MaterialId) -> Option<bool>;
    fn is_solid(&self, material: &MaterialId) -> Option<bool>;
    fn is_air(&self, material: &MaterialId) -> Option<bool>;
    /// `Some(Durability::Max(n))` for a damageable material,
    /// `Some(Durability::NotDamageable)` for a known non-damageable one, and
    /// `None` when the host does not know the material.
    fn max_durability(&self, material: &MaterialId) -> Option<Durability>;
}

/// An explicit material table.
///
/// ```
/// use sunrise_plugin_sdk::item::MaterialId;
/// use sunrise_plugin_sdk::material::{MaterialProperties, MaterialTable};
///
/// let table = MaterialTable::vanilla_subset();
/// assert_eq!(table.is_block(&MaterialId::vanilla("stone")), Some(true));
/// assert_eq!(table.is_item(&MaterialId::vanilla("diamond_sword")), Some(true));
/// assert_eq!(table.is_block(&MaterialId::vanilla("unknown_key")), None);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialTable {
    entries: BTreeMap<MaterialId, MaterialEntry>,
}

impl MaterialTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces the row for `material`.
    pub fn insert(&mut self, material: MaterialId, entry: MaterialEntry) -> Option<MaterialEntry> {
        self.entries.insert(material, entry)
    }

    /// Builder form of [`MaterialTable::insert`].
    pub fn with(mut self, material: MaterialId, entry: MaterialEntry) -> Self {
        self.insert(material, entry);
        self
    }

    /// The row for `material`, if the table has one.
    pub fn get(&self, material: &MaterialId) -> Option<&MaterialEntry> {
        self.entries.get(material)
    }

    /// The few materials the compatibility study cites, plus the obvious
    /// neighbours. This is a fixture, not a complete vanilla registry: an
    /// unknown key answers `None` through [`MaterialProperties`].
    pub fn vanilla_subset() -> Self {
        let mut table = Self::new();
        table.insert(
            MaterialId::vanilla("air"),
            MaterialEntry {
                is_air: true,
                durability: Some(Durability::NotDamageable),
                ..MaterialEntry::default()
            },
        );
        table.insert(
            MaterialId::vanilla("cave_air"),
            MaterialEntry {
                is_air: true,
                durability: Some(Durability::NotDamageable),
                ..MaterialEntry::default()
            },
        );
        for key in ["stone", "dirt", "grass_block", "oak_log", "oak_door"] {
            table.insert(MaterialId::vanilla(key), MaterialEntry::block());
        }
        for key in ["stick", "diamond", "bread", "ender_pearl", "saddle"] {
            table.insert(MaterialId::vanilla(key), MaterialEntry::item());
        }
        for (key, max) in [("iron_sword", 250), ("diamond_sword", 1561), ("bow", 384)] {
            table.insert(MaterialId::vanilla(key), MaterialEntry::damageable(max));
        }
        for (key, max) in [
            ("leather_chestplate", 80),
            ("iron_chestplate", 240),
            ("diamond_chestplate", 528),
            ("netherite_chestplate", 592),
        ] {
            table.insert(MaterialId::vanilla(key), MaterialEntry::damageable(max));
        }
        table
    }
}

impl MaterialProperties for MaterialTable {
    fn is_block(&self, material: &MaterialId) -> Option<bool> {
        self.get(material).map(|entry| entry.is_block)
    }

    fn is_item(&self, material: &MaterialId) -> Option<bool> {
        self.get(material).map(|entry| entry.is_item)
    }

    fn is_solid(&self, material: &MaterialId) -> Option<bool> {
        self.get(material).map(|entry| entry.is_solid)
    }

    fn is_air(&self, material: &MaterialId) -> Option<bool> {
        self.get(material).map(|entry| entry.is_air)
    }

    fn max_durability(&self, material: &MaterialId) -> Option<Durability> {
        self.get(material).and_then(|entry| entry.durability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> MaterialTable {
        MaterialTable::vanilla_subset()
    }

    #[test]
    fn air_is_air_and_neither_block_nor_solid() {
        let table = table();
        let air = MaterialId::vanilla("air");

        assert_eq!(table.is_air(&air), Some(true));
        assert_eq!(table.is_block(&air), Some(false));
        assert_eq!(table.is_item(&air), Some(false));
        assert_eq!(table.is_solid(&air), Some(false));
        assert_eq!(table.max_durability(&air), Some(Durability::NotDamageable));
    }

    #[test]
    fn stone_is_a_solid_block_and_a_placeable_item() {
        let table = table();
        let stone = MaterialId::vanilla("stone");

        assert_eq!(table.is_block(&stone), Some(true));
        assert_eq!(table.is_solid(&stone), Some(true));
        assert_eq!(table.is_item(&stone), Some(true));
        assert_eq!(table.is_air(&stone), Some(false));
        assert_eq!(
            table.max_durability(&stone),
            Some(Durability::NotDamageable)
        );
    }

    #[test]
    fn sword_is_an_item_with_durability() {
        let table = table();
        let sword = MaterialId::vanilla("diamond_sword");

        assert_eq!(table.is_block(&sword), Some(false));
        assert_eq!(table.is_item(&sword), Some(true));
        assert_eq!(table.is_solid(&sword), Some(false));
        assert_eq!(table.max_durability(&sword), Some(Durability::Max(1561)));
    }

    #[test]
    fn unknown_material_answers_none_not_false() {
        let table = table();
        let unknown = MaterialId::vanilla("does_not_exist");

        assert_eq!(table.is_block(&unknown), None);
        assert_eq!(table.is_item(&unknown), None);
        assert_eq!(table.is_solid(&unknown), None);
        assert_eq!(table.is_air(&unknown), None);
        assert_eq!(table.max_durability(&unknown), None);
    }

    #[test]
    fn insert_replaces_and_reports_the_previous_row() {
        let mut table = MaterialTable::new();
        let custom = MaterialId::parse("demo:widget").unwrap_or(MaterialId::STONE);

        assert!(
            table
                .insert(custom.clone(), MaterialEntry::item())
                .is_none()
        );
        assert_eq!(table.is_item(&custom), Some(true));
        let previous = table.insert(custom.clone(), MaterialEntry::block());
        assert_eq!(previous, Some(MaterialEntry::item()));
        assert_eq!(table.is_block(&custom), Some(true));
        assert_eq!(table.is_item(&custom), Some(true));
    }
}
