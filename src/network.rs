//! Plugin messaging channels and player transfer capability.

use crate::error::SdkResult;
use crate::identity::PlayerId;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged network token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::network::NetworkOwner;
    /// let _ = NetworkOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::network::NetworkOwner;
    /// let _ = NetworkOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: NetworkOwner) {}
    /// ```
    NetworkOwner
);

/// Host-owned plugin channel registration and cross-server transfer surface.
pub trait NetworkHost {
    fn register_channel(&mut self, owner: &NetworkOwner, channel: &str) -> SdkResult<()>;

    fn unregister_channel(&mut self, owner: &NetworkOwner, channel: &str) -> SdkResult<()>;

    fn send_plugin_message(
        &mut self,
        owner: &NetworkOwner,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()>;

    fn transfer_player(
        &mut self,
        owner: &NetworkOwner,
        player: PlayerId,
        host: &str,
    ) -> SdkResult<()>;

    fn unregister_plugin_channels(&mut self, plugin: &str) -> usize;
}
