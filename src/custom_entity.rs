//! Bounded NBT custom-entity spawn capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::WorldId;
use crate::nbt::{MAX_DEPTH, MAX_STRING_BYTES, NbtCompound};
use crate::plugin::owner_generation_ceiling;
use crate::spatial::{ChunkPos, Location};

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged custom-entity token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::custom_entity::CustomEntityOwner;
    /// let _ = CustomEntityOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::custom_entity::CustomEntityOwner;
    /// let _ = CustomEntityOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: CustomEntityOwner) {}
    /// ```
    CustomEntityOwner
);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomEntityHandle(pub u64);

pub const MAX_NBT_ENTITY_BYTES: usize = 262_144;
pub const MAX_CUSTOM_ENTITIES_PER_PLUGIN: usize = 256;
pub const MAX_CUSTOM_ENTITIES_GLOBAL: usize = 4_096;

/// Host-side custom entities spawned from bounded NBT and bound to their owning plugin.
pub trait CustomEntityHost {
    fn spawn_nbt_entity(
        &mut self,
        owner: &CustomEntityOwner,
        world: &WorldId,
        location: &Location,
        nbt: &NbtCompound,
    ) -> SdkResult<CustomEntityHandle>;

    fn remove_nbt_entity(
        &mut self,
        owner: &CustomEntityOwner,
        handle: CustomEntityHandle,
    ) -> SdkResult<()>;

    fn custom_entity_count(&self, owner: &CustomEntityOwner) -> usize;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

#[derive(Clone)]
struct CustomEntityRecord {
    owner: String,
    world: WorldId,
    location: Location,
    nbt: NbtCompound,
}

/// Reference custom-entity host with generation-tagged ownership and bounded NBT.
#[derive(Clone)]
pub struct CustomEntityEngine {
    max_per_plugin: usize,
    max_global: usize,
    next_handle: u64,
    entities: BTreeMap<CustomEntityHandle, CustomEntityRecord>,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for CustomEntityEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomEntityEngine {
    pub fn new() -> Self {
        Self::with_limits(MAX_CUSTOM_ENTITIES_PER_PLUGIN, MAX_CUSTOM_ENTITIES_GLOBAL)
    }

    pub fn with_limits(max_per_plugin: usize, max_global: usize) -> Self {
        Self {
            max_per_plugin,
            max_global,
            next_handle: 1,
            entities: BTreeMap::new(),
            revoked_before: BTreeMap::new(),
        }
    }

    /// NBT and metadata of a live custom entity.
    pub fn entity_nbt(&self, handle: CustomEntityHandle) -> Option<&NbtCompound> {
        self.entities.get(&handle).map(|record| &record.nbt)
    }

    /// World and spawn location of a live custom entity.
    pub fn entity_world_location(
        &self,
        handle: CustomEntityHandle,
    ) -> Option<(&WorldId, &Location)> {
        self.entities
            .get(&handle)
            .map(|record| (&record.world, &record.location))
    }

    /// Replaces the metadata NBT of a live entity owned by `owner`.
    pub fn update_nbt_entity(
        &mut self,
        owner: &CustomEntityOwner,
        handle: CustomEntityHandle,
        nbt: &NbtCompound,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        validate_nbt(nbt)?;
        let Some(record) = self.entities.get_mut(&handle) else {
            return Err(SdkError::EntityNotFound(handle.0));
        };
        if record.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("custom_entity.{}", handle.0),
            });
        }
        record.nbt = nbt.clone();
        Ok(())
    }

    /// Removes every entity owned by `plugin` and revokes its generation.
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let handles: Vec<CustomEntityHandle> = self
            .entities
            .iter()
            .filter(|(_, record)| record.owner == plugin)
            .map(|(&handle, _)| handle)
            .collect();
        let removed = handles.len();
        for handle in handles {
            self.entities.remove(&handle);
        }
        removed
    }

    /// Removes every entity anchored in `chunk` of `world`.
    pub fn cleanup_chunk_direct(&mut self, world: WorldId, chunk: (i32, i32)) -> usize {
        let target = ChunkPos::new(chunk.0, chunk.1);
        let handles: Vec<CustomEntityHandle> = self
            .entities
            .iter()
            .filter(|(_, record)| record.world == world && record.location.chunk_pos() == target)
            .map(|(&handle, _)| handle)
            .collect();
        let removed = handles.len();
        for handle in handles {
            self.entities.remove(&handle);
        }
        removed
    }

    fn ensure_owner(&self, owner: &CustomEntityOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn plugin_count(&self, plugin: &str) -> usize {
        self.entities
            .values()
            .filter(|record| record.owner == plugin)
            .count()
    }
}

impl CustomEntityHost for CustomEntityEngine {
    fn spawn_nbt_entity(
        &mut self,
        owner: &CustomEntityOwner,
        world: &WorldId,
        location: &Location,
        nbt: &NbtCompound,
    ) -> SdkResult<CustomEntityHandle> {
        self.ensure_owner(owner)?;
        validate_nbt(nbt)?;
        let plugin = owner.plugin_name();
        let owned = self.plugin_count(plugin);
        if owned >= self.max_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "custom entity quota reached for plugin {plugin}: {owned}/{}",
                self.max_per_plugin
            )));
        }
        let total = self.entities.len();
        if total >= self.max_global {
            return Err(SdkError::InvalidArgument(format!(
                "global custom entity quota reached: {total}/{}",
                self.max_global
            )));
        }
        let raw = self.next_handle;
        self.next_handle = raw
            .checked_add(1)
            .ok_or_else(|| SdkError::PluginError("custom entity handle exhausted".to_owned()))?;
        let handle = CustomEntityHandle(raw);
        self.entities.insert(
            handle,
            CustomEntityRecord {
                owner: plugin.to_owned(),
                world: world.clone(),
                location: location.clone(),
                nbt: nbt.clone(),
            },
        );
        Ok(handle)
    }

    fn remove_nbt_entity(
        &mut self,
        owner: &CustomEntityOwner,
        handle: CustomEntityHandle,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(record) = self.entities.get(&handle) else {
            return Err(SdkError::EntityNotFound(handle.0));
        };
        if record.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("custom_entity.{}", handle.0),
            });
        }
        self.entities.remove(&handle);
        Ok(())
    }

    fn custom_entity_count(&self, owner: &CustomEntityOwner) -> usize {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return 0;
        }
        self.plugin_count(owner.plugin_name())
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }
}

fn validate_nbt(nbt: &NbtCompound) -> SdkResult<()> {
    validate_structure(nbt, 0)?;
    let bytes = nbt.to_bytes().map_err(|error| {
        SdkError::InvalidArgument(format!("invalid custom entity NBT: {error}"))
    })?;
    if bytes.len() > MAX_NBT_ENTITY_BYTES {
        return Err(SdkError::InvalidArgument(format!(
            "custom entity NBT is {} bytes; limit is {MAX_NBT_ENTITY_BYTES}",
            bytes.len()
        )));
    }
    Ok(())
}

fn validate_structure(nbt: &NbtCompound, depth: usize) -> SdkResult<()> {
    if depth >= MAX_DEPTH {
        return Err(SdkError::InvalidArgument(format!(
            "custom entity NBT exceeds {MAX_DEPTH} levels"
        )));
    }
    for (key, value) in nbt.iter() {
        if key.len() > MAX_STRING_BYTES {
            return Err(SdkError::InvalidArgument(format!(
                "custom entity NBT key is {} bytes; limit is {MAX_STRING_BYTES}",
                key.len()
            )));
        }
        validate_value(value, depth + 1)?;
    }
    Ok(())
}

fn validate_value(value: &crate::nbt::NbtValue, depth: usize) -> SdkResult<()> {
    match value {
        crate::nbt::NbtValue::String(text) => {
            if text.len() > MAX_STRING_BYTES {
                return Err(SdkError::InvalidArgument(format!(
                    "custom entity NBT string is {} bytes; limit is {MAX_STRING_BYTES}",
                    text.len()
                )));
            }
            Ok(())
        }
        crate::nbt::NbtValue::List(values) => {
            if depth >= MAX_DEPTH {
                return Err(SdkError::InvalidArgument(format!(
                    "custom entity NBT exceeds {MAX_DEPTH} levels"
                )));
            }
            let mut tag = None;
            for item in values {
                if depth >= MAX_DEPTH {
                    return Err(SdkError::InvalidArgument(format!(
                        "custom entity NBT exceeds {MAX_DEPTH} levels"
                    )));
                }
                if let Some(expected) = tag {
                    if item.tag_id() != expected {
                        return Err(SdkError::InvalidArgument(
                            "custom entity NBT list mixes element types".to_owned(),
                        ));
                    }
                } else {
                    tag = Some(item.tag_id());
                }
                validate_value(item, depth + 1)?;
            }
            Ok(())
        }
        crate::nbt::NbtValue::Compound(map) => validate_structure(map, depth),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::NbtValue;

    fn world() -> WorldId {
        WorldId::new("world").unwrap_or_else(|_| unreachable!("world is a valid id"))
    }

    fn location() -> Location {
        Location::at(world(), 0.0, 64.0, 0.0)
    }

    fn sample_nbt() -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.insert("id", NbtValue::String("test:golem".to_owned()));
        nbt
    }

    #[test]
    fn spawn_update_despawn_roundtrip() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::new();
        let owner = CustomEntityOwner::new("plugin-a");
        let handle = engine.spawn_nbt_entity(&owner, &world(), &location(), &sample_nbt())?;
        assert_eq!(engine.custom_entity_count(&owner), 1);
        assert_eq!(engine.entity_nbt(handle), Some(&sample_nbt()));
        assert_eq!(
            engine
                .entity_world_location(handle)
                .map(|(w, _)| w.as_str()),
            Some("world")
        );
        let mut updated = NbtCompound::new();
        updated.insert("Health", NbtValue::Int(10));
        engine.update_nbt_entity(&owner, handle, &updated)?;
        assert_eq!(engine.entity_nbt(handle), Some(&updated));
        engine.remove_nbt_entity(&owner, handle)?;
        assert_eq!(engine.custom_entity_count(&owner), 0);
        assert_eq!(
            engine.remove_nbt_entity(&owner, handle),
            Err(SdkError::EntityNotFound(handle.0))
        );
        Ok(())
    }

    #[test]
    fn nbt_bounds_are_validated_before_spawn_and_update() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::new();
        let owner = CustomEntityOwner::new("plugin-a");
        let handle = engine.spawn_nbt_entity(&owner, &world(), &location(), &sample_nbt())?;

        let mut deep = NbtCompound::new();
        for _ in 0..=MAX_DEPTH {
            let mut parent = NbtCompound::new();
            parent.insert("nested", NbtValue::Compound(deep));
            deep = parent;
        }
        assert!(matches!(
            engine.spawn_nbt_entity(&owner, &world(), &location(), &deep),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.update_nbt_entity(&owner, handle, &deep),
            Err(SdkError::InvalidArgument(_))
        ));

        let mut oversized = NbtCompound::new();
        oversized.insert("blob", NbtValue::ByteArray(vec![0; MAX_NBT_ENTITY_BYTES]));
        assert!(matches!(
            engine.spawn_nbt_entity(&owner, &world(), &location(), &oversized),
            Err(SdkError::InvalidArgument(_))
        ));

        let mut long_key = NbtCompound::new();
        long_key.insert("k".repeat(MAX_STRING_BYTES + 1), NbtValue::Int(1));
        assert!(matches!(
            engine.spawn_nbt_entity(&owner, &world(), &location(), &long_key),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.custom_entity_count(&owner), 1);
        Ok(())
    }

    #[test]
    fn per_plugin_and_global_quotas_are_enforced() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::with_limits(2, 3);
        let a = CustomEntityOwner::new("plugin-a");
        let b = CustomEntityOwner::new("plugin-b");
        let first = engine.spawn_nbt_entity(&a, &world(), &location(), &sample_nbt())?;
        let _ = engine.spawn_nbt_entity(&a, &world(), &location(), &sample_nbt())?;
        assert!(matches!(
            engine.spawn_nbt_entity(&a, &world(), &location(), &sample_nbt()),
            Err(SdkError::InvalidArgument(_))
        ));
        let _ = engine.spawn_nbt_entity(&b, &world(), &location(), &sample_nbt())?;
        assert!(matches!(
            engine.spawn_nbt_entity(&b, &world(), &location(), &sample_nbt()),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.remove_nbt_entity(&a, first)?;
        let _ = engine.spawn_nbt_entity(&b, &world(), &location(), &sample_nbt())?;
        assert_eq!(engine.custom_entity_count(&a), 1);
        assert_eq!(engine.custom_entity_count(&b), 2);
        Ok(())
    }

    #[test]
    fn owner_generation_and_foreign_handles_are_isolated() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::new();
        let owner = CustomEntityOwner::new("plugin-a");
        let foreign = CustomEntityOwner::new("plugin-b");
        let handle = engine.spawn_nbt_entity(&owner, &world(), &location(), &sample_nbt())?;
        assert_eq!(engine.custom_entity_count(&foreign), 0);
        assert!(matches!(
            engine.remove_nbt_entity(&foreign, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.update_nbt_entity(&foreign, handle, &sample_nbt()),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert_eq!(engine.custom_entity_count(&owner), 1);

        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a"),
            1
        );
        assert_eq!(engine.custom_entity_count(&owner), 0);
        assert!(matches!(
            engine.spawn_nbt_entity(&owner, &world(), &location(), &sample_nbt()),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.remove_nbt_entity(&owner, handle),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = CustomEntityOwner::new("plugin-a");
        assert!(
            engine
                .spawn_nbt_entity(&fresh, &world(), &location(), &sample_nbt())
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn disable_cleanup_removes_only_plugin_entities() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::new();
        let a = CustomEntityOwner::new("plugin-a");
        let b = CustomEntityOwner::new("plugin-b");
        let _ = engine.spawn_nbt_entity(&a, &world(), &location(), &sample_nbt())?;
        let _ = engine.spawn_nbt_entity(&a, &world(), &location(), &sample_nbt())?;
        let _ = engine.spawn_nbt_entity(&b, &world(), &location(), &sample_nbt())?;
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a"),
            2
        );
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a"),
            0
        );
        assert_eq!(engine.custom_entity_count(&b), 1);
        assert_eq!(engine.cleanup_plugin_direct("plugin-b"), 1);
        assert_eq!(engine.custom_entity_count(&b), 0);
        Ok(())
    }

    #[test]
    fn chunk_unload_removes_only_entities_in_that_chunk() -> SdkResult<()> {
        let mut engine = CustomEntityEngine::new();
        let owner = CustomEntityOwner::new("plugin-a");
        let w = world();
        let inside_a = engine.spawn_nbt_entity(
            &owner,
            &w,
            &Location::at(w.clone(), 5.0, 64.0, 7.0),
            &sample_nbt(),
        )?;
        let inside_b = engine.spawn_nbt_entity(
            &owner,
            &w,
            &Location::at(w.clone(), 15.9, 64.0, 15.9),
            &sample_nbt(),
        )?;
        let outside = engine.spawn_nbt_entity(
            &owner,
            &w,
            &Location::at(w.clone(), 16.0, 64.0, 0.0),
            &sample_nbt(),
        )?;
        let other_world_id =
            WorldId::new("other").unwrap_or_else(|_| unreachable!("world is a valid id"));
        let other_world = engine.spawn_nbt_entity(
            &owner,
            &other_world_id,
            &Location::at(other_world_id.clone(), 5.0, 64.0, 7.0),
            &sample_nbt(),
        )?;
        assert_eq!(engine.cleanup_chunk_direct(w.clone(), (0, 0)), 2);
        assert!(engine.entity_nbt(inside_a).is_none());
        assert!(engine.entity_nbt(inside_b).is_none());
        assert!(engine.entity_nbt(outside).is_some());
        assert!(engine.entity_nbt(other_world).is_some());
        assert_eq!(engine.custom_entity_count(&owner), 2);
        assert_eq!(engine.cleanup_chunk_direct(w, (0, 0)), 0);
        Ok(())
    }
}
