//! Bounded NBT custom-entity spawn capability.

use crate::capabilities::HostTeardownToken;
use crate::error::SdkResult;
use crate::identity::WorldId;
use crate::nbt::NbtCompound;
use crate::spatial::Location;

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
