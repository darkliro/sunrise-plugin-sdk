//! Plugin messaging channels and player transfer capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::plugin::owner_generation_ceiling;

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

    fn unregister_plugin_channels(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

/// One outbound plugin message recorded by [`NetworkEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginMessage {
    pub plugin: String,
    pub player: PlayerId,
    pub channel: String,
    pub data: Vec<u8>,
}

/// One cross-server transfer request recorded by [`NetworkEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerTransfer {
    pub plugin: String,
    pub player: PlayerId,
    pub host: String,
}

/// Reference network engine with owner-bound channel registries and recorded traffic.
pub struct NetworkEngine {
    channels: BTreeMap<String, String>,
    messages: Vec<PluginMessage>,
    transfers: Vec<PlayerTransfer>,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for NetworkEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkEngine {
    pub fn new() -> Self {
        Self {
            channels: BTreeMap::new(),
            messages: Vec::new(),
            transfers: Vec::new(),
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn channel_owner(&self, channel: &str) -> Option<&str> {
        self.channels.get(channel).map(String::as_str)
    }

    pub fn is_channel_registered(&self, channel: &str) -> bool {
        self.channels.contains_key(channel)
    }

    pub fn registered_channels(&self) -> Vec<String> {
        self.channels.keys().cloned().collect()
    }

    pub fn channels_for(&self, plugin: &str) -> Vec<String> {
        self.channels
            .iter()
            .filter(|(_, owner)| owner.as_str() == plugin)
            .map(|(channel, _)| channel.clone())
            .collect()
    }

    pub fn sent_messages(&self) -> &[PluginMessage] {
        &self.messages
    }

    pub fn take_sent_messages(&mut self) -> Vec<PluginMessage> {
        std::mem::take(&mut self.messages)
    }

    pub fn transfers(&self) -> &[PlayerTransfer] {
        &self.transfers
    }

    pub fn take_transfers(&mut self) -> Vec<PlayerTransfer> {
        std::mem::take(&mut self.transfers)
    }

    fn ensure_owner(&self, owner: &NetworkOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn ensure_owned_channel(&self, owner: &NetworkOwner, channel: &str) -> SdkResult<()> {
        match self.channels.get(channel) {
            Some(registered) if registered == owner.plugin_name() => Ok(()),
            Some(_) => Err(SdkError::PermissionDenied {
                node: format!("network.channel.{channel}"),
            }),
            None => Err(SdkError::InvalidArgument(format!(
                "channel '{channel}' is not registered"
            ))),
        }
    }
}

impl NetworkHost for NetworkEngine {
    fn register_channel(&mut self, owner: &NetworkOwner, channel: &str) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        if channel.trim().is_empty() {
            return Err(SdkError::InvalidArgument(
                "channel must not be empty".to_owned(),
            ));
        }
        match self.channels.get(channel) {
            Some(registered) if registered != owner.plugin_name() => {
                return Err(SdkError::PermissionDenied {
                    node: format!("network.channel.{channel}"),
                });
            }
            Some(_) => return Ok(()),
            None => {}
        }
        self.channels
            .insert(channel.to_owned(), owner.plugin_name().to_owned());
        Ok(())
    }

    fn unregister_channel(&mut self, owner: &NetworkOwner, channel: &str) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        if let Some(registered) = self.channels.get(channel) {
            if registered != owner.plugin_name() {
                return Err(SdkError::PermissionDenied {
                    node: format!("network.channel.{channel}"),
                });
            }
            self.channels.remove(channel);
        }
        Ok(())
    }

    fn send_plugin_message(
        &mut self,
        owner: &NetworkOwner,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.ensure_owned_channel(owner, channel)?;
        self.messages.push(PluginMessage {
            plugin: owner.plugin_name().to_owned(),
            player,
            channel: channel.to_owned(),
            data: data.to_vec(),
        });
        Ok(())
    }

    fn transfer_player(
        &mut self,
        owner: &NetworkOwner,
        player: PlayerId,
        host: &str,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        if host.trim().is_empty() {
            return Err(SdkError::InvalidArgument(
                "transfer host must not be empty".to_owned(),
            ));
        }
        self.transfers.push(PlayerTransfer {
            plugin: owner.plugin_name().to_owned(),
            player,
            host: host.to_owned(),
        });
        Ok(())
    }

    fn unregister_plugin_channels(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let channels: Vec<String> = self
            .channels
            .iter()
            .filter(|(_, owner)| owner.as_str() == plugin)
            .map(|(channel, _)| channel.clone())
            .collect();
        let removed = channels.len();
        for channel in channels {
            self.channels.remove(&channel);
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    fn player(raw: u128) -> PlayerId {
        PlayerId::new(raw)
    }

    #[test]
    fn channels_are_owner_bound() -> SdkResult<()> {
        let mut engine = NetworkEngine::new();
        let owner = NetworkOwner::new("alpha");
        let other = NetworkOwner::new("beta");
        engine.register_channel(&owner, "alpha:main")?;
        engine.register_channel(&owner, "alpha:main")?;
        assert_eq!(engine.channel_owner("alpha:main"), Some("alpha"));
        assert_eq!(engine.channels_for("alpha"), vec!["alpha:main".to_owned()]);
        assert!(matches!(
            engine.register_channel(&other, "alpha:main"),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.unregister_channel(&other, "alpha:main"),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(engine.is_channel_registered("alpha:main"));
        engine.unregister_channel(&owner, "alpha:main")?;
        assert!(!engine.is_channel_registered("alpha:main"));
        engine.register_channel(&other, "alpha:main")?;
        assert_eq!(engine.channel_owner("alpha:main"), Some("beta"));
        engine.unregister_channel(&owner, "never:registered")?;
        Ok(())
    }

    #[test]
    fn blank_channel_and_host_are_rejected() -> SdkResult<()> {
        let mut engine = NetworkEngine::new();
        let owner = NetworkOwner::new("alpha");
        assert!(matches!(
            engine.register_channel(&owner, ""),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.transfer_player(&owner, player(1), "  "),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn send_plugin_message_requires_own_registered_channel() -> SdkResult<()> {
        let mut engine = NetworkEngine::new();
        let owner = NetworkOwner::new("alpha");
        let other = NetworkOwner::new("beta");
        engine.register_channel(&owner, "alpha:msg")?;
        assert!(matches!(
            engine.send_plugin_message(&owner, player(1), "missing:chan", b"x"),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.send_plugin_message(&other, player(1), "alpha:msg", b"x"),
            Err(SdkError::PermissionDenied { .. })
        ));
        engine.send_plugin_message(&owner, player(7), "alpha:msg", b"payload")?;
        assert_eq!(engine.sent_messages().len(), 1);
        let message = engine.sent_messages()[0].clone();
        assert_eq!(message.plugin, "alpha");
        assert_eq!(message.player, player(7));
        assert_eq!(message.channel, "alpha:msg");
        assert_eq!(message.data, b"payload");
        engine.take_sent_messages();
        assert!(engine.sent_messages().is_empty());
        Ok(())
    }

    #[test]
    fn transfer_player_records_request() -> SdkResult<()> {
        let mut engine = NetworkEngine::new();
        let owner = NetworkOwner::new("alpha");
        engine.transfer_player(&owner, player(2), "lobby-2")?;
        assert_eq!(engine.transfers().len(), 1);
        let transfer = engine.transfers()[0].clone();
        assert_eq!(transfer.plugin, "alpha");
        assert_eq!(transfer.player, player(2));
        assert_eq!(transfer.host, "lobby-2");
        engine.take_transfers();
        assert!(engine.transfers().is_empty());
        Ok(())
    }

    #[test]
    fn plugin_disable_deregisters_only_its_channels() -> SdkResult<()> {
        let mut engine = NetworkEngine::new();
        let owner = NetworkOwner::new("alpha");
        let other = NetworkOwner::new("beta");
        let old_generation = owner.generation();
        engine.register_channel(&owner, "alpha:one")?;
        engine.register_channel(&owner, "alpha:two")?;
        engine.register_channel(&other, "beta:one")?;
        assert_eq!(
            engine.unregister_plugin_channels(&HostTeardownToken::new(), "alpha"),
            2
        );
        assert_eq!(
            engine.unregister_plugin_channels(&HostTeardownToken::new(), "alpha"),
            0
        );
        assert!(!engine.is_channel_registered("alpha:one"));
        assert!(!engine.is_channel_registered("alpha:two"));
        assert!(engine.is_channel_registered("beta:one"));
        assert!(engine.channels_for("alpha").is_empty());
        assert_eq!(engine.channel_owner("beta:one"), Some("beta"));
        assert!(matches!(
            engine.register_channel(&owner, "alpha:fresh"),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.unregister_channel(&owner, "alpha:one"),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.send_plugin_message(&owner, player(1), "beta:one", b"data"),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.transfer_player(&owner, player(1), "lobby"),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = NetworkOwner::new("alpha");
        assert!(fresh.generation() > old_generation);
        engine.register_channel(&fresh, "alpha:one")?;
        engine.send_plugin_message(&fresh, player(1), "alpha:one", b"ok")?;
        assert_eq!(engine.sent_messages().len(), 1);
        Ok(())
    }
}
