use std::collections::{BTreeMap, BTreeSet};

use crate::item::MaterialId;
use crate::pdc::NamespacedKey;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AdvancementProgress {
    pub key: NamespacedKey,
    awarded: BTreeSet<String>,
    remaining: BTreeSet<String>,
}

impl AdvancementProgress {
    pub fn new<I, S>(key: NamespacedKey, criteria: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            key,
            awarded: BTreeSet::new(),
            remaining: criteria.into_iter().map(Into::into).collect(),
        }
    }

    pub fn award(&mut self, criterion: &str) -> bool {
        if self.remaining.remove(criterion) {
            self.awarded.insert(criterion.to_owned());
            true
        } else {
            false
        }
    }

    pub fn revoke(&mut self, criterion: &str) -> bool {
        if self.awarded.remove(criterion) {
            self.remaining.insert(criterion.to_owned());
            true
        } else {
            false
        }
    }

    pub fn is_done(&self) -> bool {
        self.remaining.is_empty()
    }

    pub fn awarded_criteria(&self) -> &BTreeSet<String> {
        &self.awarded
    }

    pub fn remaining_criteria(&self) -> &BTreeSet<String> {
        &self.remaining
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum StatisticQualifier {
    #[default]
    None,
    Material(MaterialId),
    Entity(NamespacedKey),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StatisticKey {
    pub key: NamespacedKey,
    pub qualifier: StatisticQualifier,
}

impl StatisticKey {
    pub fn new(key: NamespacedKey, qualifier: StatisticQualifier) -> Self {
        Self { key, qualifier }
    }

    pub fn unqualified(key: NamespacedKey) -> Self {
        Self {
            key,
            qualifier: StatisticQualifier::None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StatisticStore {
    values: BTreeMap<StatisticKey, i64>,
}

impl StatisticStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &StatisticKey) -> i64 {
        self.values.get(key).copied().unwrap_or(0)
    }

    pub fn set(&mut self, key: StatisticKey, value: i64) {
        self.values.insert(key, value);
    }

    pub fn increment(&mut self, key: StatisticKey, delta: i64) -> i64 {
        let entry = self.values.entry(key).or_insert(0);
        *entry = entry.saturating_add(delta);
        *entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;

    #[test]
    fn advancement_progress_award_and_revoke() -> SdkResult<()> {
        let key = NamespacedKey::minecraft("story/mine_stone")?;
        let mut progress = AdvancementProgress::new(key, ["get_stone", "craft_pickaxe"]);

        assert!(!progress.is_done());
        assert_eq!(progress.awarded_criteria().len(), 0);
        assert_eq!(progress.remaining_criteria().len(), 2);

        assert!(progress.award("get_stone"));
        assert!(!progress.award("get_stone"));
        assert!(!progress.award("unknown"));
        assert!(!progress.is_done());

        assert!(progress.award("craft_pickaxe"));
        assert!(progress.is_done());
        assert_eq!(progress.awarded_criteria().len(), 2);
        assert!(progress.remaining_criteria().is_empty());

        assert!(progress.revoke("get_stone"));
        assert!(!progress.revoke("get_stone"));
        assert!(!progress.is_done());
        assert!(progress.remaining_criteria().contains("get_stone"));

        Ok(())
    }

    #[test]
    fn statistic_store_get_set_increment() -> SdkResult<()> {
        let mut store = StatisticStore::new();

        let jumps = StatisticKey::unqualified(NamespacedKey::minecraft("jump")?);
        let mined_stone = StatisticKey::new(
            NamespacedKey::minecraft("mine_block")?,
            StatisticQualifier::Material(MaterialId::minecraft("stone")?),
        );
        let killed_zombie = StatisticKey::new(
            NamespacedKey::minecraft("kill_entity")?,
            StatisticQualifier::Entity(NamespacedKey::minecraft("zombie")?),
        );

        assert_eq!(store.get(&jumps), 0);
        assert_eq!(store.increment(jumps.clone(), 3), 3);
        assert_eq!(store.increment(jumps.clone(), 2), 5);
        assert_eq!(store.get(&jumps), 5);

        store.set(mined_stone.clone(), 42);
        assert_eq!(store.get(&mined_stone), 42);

        assert_eq!(store.increment(killed_zombie.clone(), 1), 1);
        assert_eq!(store.get(&killed_zombie), 1);

        Ok(())
    }
}
