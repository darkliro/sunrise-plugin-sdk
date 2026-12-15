//! Owner-bound typed particle and sound effects capability.

use crate::capabilities::HostTeardownToken;
use crate::display::PacketBudget;
use crate::error::SdkResult;
use crate::feedback::{Particle, Sound};
use crate::identity::PlayerId;
use crate::spatial::Location;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged effect token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::effect::EffectOwner;
    /// let _ = EffectOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::effect::EffectOwner;
    /// let _ = EffectOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: EffectOwner) {}
    /// ```
    EffectOwner
);

/// Host-side typed effects routed through the owning plugin's [`PacketBudget`].
pub trait EffectHost {
    fn packet_budget(&self) -> &PacketBudget;

    fn spawn_particle(
        &mut self,
        owner: &EffectOwner,
        location: &Location,
        particle: &Particle,
    ) -> SdkResult<()>;

    fn play_sound(
        &mut self,
        owner: &EffectOwner,
        player: PlayerId,
        sound: &Sound,
    ) -> SdkResult<()>;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}
