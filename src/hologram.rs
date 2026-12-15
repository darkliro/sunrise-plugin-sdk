//! Plugin-owned TextDisplay hologram capability.

use crate::capabilities::HostTeardownToken;
use crate::component::Component;
use crate::display::PacketBudget;
use crate::error::SdkResult;
use crate::identity::{PlayerId, WorldId};
use crate::spatial::{ChunkPos, Location};

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged hologram token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::hologram::HologramOwner;
    /// let _ = HologramOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::hologram::HologramOwner;
    /// let _ = HologramOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: HologramOwner) {}
    /// ```
    HologramOwner
);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextDisplayHandle(pub u64);

/// Host-rendered TextDisplay holograms bound to their owning plugin and packet budget.
pub trait HologramHost {
    fn packet_budget(&self) -> &PacketBudget;

    fn spawn_text_display(
        &mut self,
        owner: &HologramOwner,
        world: &WorldId,
        location: &Location,
        lines: &[Component],
    ) -> SdkResult<TextDisplayHandle>;

    fn update_text_display(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        lines: &[Component],
    ) -> SdkResult<()>;

    fn remove_text_display(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
    ) -> SdkResult<()>;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;

    fn cleanup_player(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize;

    fn cleanup_chunk(
        &mut self,
        _token: &HostTeardownToken,
        world: &WorldId,
        chunk: ChunkPos,
    ) -> usize;
}
