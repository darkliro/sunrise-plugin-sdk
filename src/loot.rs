//! Owner-bound loot generation capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;
use crate::spatial::Location;

pub use crate::capabilities::LootOwner;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LootHandle(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct LootRequest {
    pub table: NamespacedKey,
    pub world: WorldId,
    pub location: Location,
    pub player: Option<PlayerId>,
}

impl LootRequest {
    pub fn new(table: NamespacedKey, world: WorldId, location: Location) -> Self {
        Self {
            table,
            world,
            location,
            player: None,
        }
    }

    pub fn with_player(mut self, player: PlayerId) -> Self {
        self.player = Some(player);
        self
    }
}

/// Host-owned loot-table generation and teardown surface.
pub trait LootHost {
    fn generate_loot(&mut self, owner: &LootOwner, request: LootRequest) -> SdkResult<LootHandle>;

    fn take_loot(&mut self, owner: &LootOwner, handle: LootHandle) -> SdkResult<Vec<ItemStack>>;

    fn pending_loot_count(&self, owner: &LootOwner) -> usize;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

struct LootRecord {
    plugin: String,
    request: LootRequest,
    drops: Vec<ItemStack>,
}

pub struct LootEngine {
    records: BTreeMap<LootHandle, LootRecord>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for LootEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LootEngine {
    pub fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn request_for(&self, handle: LootHandle) -> Option<&LootRequest> {
        self.records.get(&handle).map(|record| &record.request)
    }

    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.records.len();
        self.records.retain(|_, record| record.plugin != plugin);
        before - self.records.len()
    }

    fn ensure_owner(&self, owner: &LootOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }
}

impl LootHost for LootEngine {
    fn generate_loot(&mut self, owner: &LootOwner, request: LootRequest) -> SdkResult<LootHandle> {
        self.ensure_owner(owner)?;
        let handle = LootHandle(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.records.insert(
            handle,
            LootRecord {
                plugin: owner.plugin_name().to_owned(),
                request,
                drops: Vec::new(),
            },
        );
        Ok(handle)
    }

    fn take_loot(&mut self, owner: &LootOwner, handle: LootHandle) -> SdkResult<Vec<ItemStack>> {
        self.ensure_owner(owner)?;
        let Some(record) = self.records.get(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown loot handle {}",
                handle.0
            )));
        };
        if record.plugin != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: "loot.handle".to_owned(),
            });
        }
        Ok(self
            .records
            .remove(&handle)
            .map(|record| record.drops)
            .unwrap_or_default())
    }

    fn pending_loot_count(&self, owner: &LootOwner) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin == owner.plugin_name())
            .count()
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;

    #[test]
    fn generate_take_and_cleanup_are_owner_bound() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let intruder = LootOwner::new("rogue");
        let world = WorldId::new("overworld")?;
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let request = LootRequest::new(
            NamespacedKey::minecraft("chests/simple_dungeon")?,
            world,
            location,
        );
        let mut engine = LootEngine::new();
        let handle = engine.generate_loot(&owner, request)?;
        assert_eq!(engine.pending_loot_count(&owner), 1);
        assert!(matches!(
            engine.take_loot(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(engine.take_loot(&owner, handle)?.is_empty());
        let second = engine.generate_loot(
            &owner,
            LootRequest::new(
                NamespacedKey::minecraft("chests/simple_dungeon")?,
                WorldId::new("overworld")?,
                Location::at(WorldId::new("overworld")?, 0.0, 64.0, 0.0),
            ),
        )?;
        let _ = second;
        assert_eq!(engine.cleanup_plugin_direct("lootbox"), 1);
        Ok(())
    }
}
