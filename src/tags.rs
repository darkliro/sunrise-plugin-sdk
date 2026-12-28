//! Registry tag and entity-category lookup contracts.

use crate::item::MaterialId;
use crate::pdc::NamespacedKey;

/// Broad classification of an entity type for mob/registry queries.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MobCategory {
    Hostile,
    Passive,
    Neutral,
    Boss,
    Ambient,
    Water,
    Flying,
    Tamable,
    Utility,
    #[default]
    Other,
}

impl MobCategory {
    pub const fn new() -> Self {
        Self::Other
    }

    /// Whether this category describes a living mob rather than a non-mob entity.
    pub const fn is_mob(self) -> bool {
        !matches!(self, Self::Other)
    }
}

/// Read-only registry lookup for item, block, and entity-type tags.
pub trait RegistryLookup {
    fn item_in_tag(&self, item: &MaterialId, tag: &NamespacedKey) -> bool;

    fn item_tags(&self, item: &MaterialId) -> Vec<NamespacedKey>;

    fn block_in_tag(&self, block: &MaterialId, tag: &NamespacedKey) -> bool;

    fn block_tags(&self, block: &MaterialId) -> Vec<NamespacedKey>;

    fn entity_type_in_tag(&self, entity_type: &NamespacedKey, tag: &NamespacedKey) -> bool;

    fn entity_type_tags(&self, entity_type: &NamespacedKey) -> Vec<NamespacedKey>;

    fn entity_type_category(&self, entity_type: &NamespacedKey) -> Option<MobCategory>;
}
