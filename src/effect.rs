//! Owner-bound typed particle and sound effects capability.

use std::collections::{BTreeMap, VecDeque};

use std::collections::BTreeSet;

use crate::capabilities::HostTeardownToken;
use crate::display::{PacketBudget, TICKS_PER_SECOND};
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::feedback::{Particle, Sound};
use crate::identity::PlayerId;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;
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

/// Maximum number of effect packets emitted per one-second budget window.
pub const MAX_EFFECT_PACKETS_PER_SECOND: usize = 256;

/// Maximum number of effect packets emitted per one-second budget window per plugin.
pub const MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND: usize = 64;

/// Maximum number of throttled effect packets held for a later window.
pub const MAX_PENDING_EFFECT_PACKETS: usize = 1024;

/// One host-rendered effect packet emitted by [`EffectEngine`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EffectPacket {
    Particle {
        owner: String,
        location: Location,
        particle: Particle,
    },
    Sound {
        owner: String,
        player: PlayerId,
        sound: Sound,
    },
}

impl EffectPacket {
    /// Name of the plugin that owns this packet.
    pub fn owner(&self) -> &str {
        match self {
            Self::Particle { owner, .. } | Self::Sound { owner, .. } => owner,
        }
    }
}

fn key_bytes(key: &NamespacedKey) -> usize {
    key.namespace().len() + 1 + key.key().len()
}

fn packet_bytes(packet: &EffectPacket) -> usize {
    match packet {
        EffectPacket::Particle { particle, .. } => 32usize.saturating_add(key_bytes(&particle.key)),
        EffectPacket::Sound { sound, .. } => 32usize.saturating_add(key_bytes(&sound.key)),
    }
}

/// Host-side typed effects routed through the owning plugin's [`PacketBudget`].
pub trait EffectHost {
    fn packet_budget(&self) -> &PacketBudget;

    fn spawn_particle(
        &mut self,
        owner: &EffectOwner,
        location: &Location,
        particle: &Particle,
    ) -> SdkResult<()>;

    fn play_sound(&mut self, owner: &EffectOwner, player: PlayerId, sound: &Sound)
    -> SdkResult<()>;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

/// Reference effect engine with owner validation, byte/packet budgeting and tick windowing.
pub struct EffectEngine {
    budget: PacketBudget,
    tick: u64,
    global_tokens: usize,
    packet_tokens: usize,
    used_bytes: usize,
    used_packets: usize,
    known_plugins: BTreeSet<String>,
    plugin_tokens: BTreeMap<String, usize>,
    plugin_packet_tokens: BTreeMap<String, usize>,
    packets: Vec<EffectPacket>,
    pending: VecDeque<EffectPacket>,
    throttled_packets: usize,
    dropped_packets: usize,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for EffectEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EffectEngine {
    pub fn new() -> Self {
        Self::with_budget(PacketBudget::default())
    }

    pub fn with_budget(budget: PacketBudget) -> Self {
        let global_tokens = budget
            .bytes_per_second
            .saturating_mul(TICKS_PER_SECOND as usize);
        let packet_tokens = MAX_EFFECT_PACKETS_PER_SECOND.saturating_mul(TICKS_PER_SECOND as usize);
        Self {
            global_tokens,
            packet_tokens,
            budget,
            tick: 0,
            used_bytes: 0,
            used_packets: 0,
            known_plugins: BTreeSet::new(),
            plugin_tokens: BTreeMap::new(),
            plugin_packet_tokens: BTreeMap::new(),
            packets: Vec::new(),
            pending: VecDeque::new(),
            throttled_packets: 0,
            dropped_packets: 0,
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn budget(&self) -> &PacketBudget {
        &self.budget
    }

    pub fn packets(&self) -> &[EffectPacket] {
        &self.packets
    }

    pub fn take_packets(&mut self) -> Vec<EffectPacket> {
        std::mem::take(&mut self.packets)
    }

    pub fn pending_updates(&self) -> usize {
        self.pending.len()
    }

    pub fn bytes_used_in_window(&self) -> usize {
        self.used_bytes
    }

    pub fn packets_used_in_window(&self) -> usize {
        self.used_packets
    }

    pub fn throttled_packets(&self) -> usize {
        self.throttled_packets
    }

    pub fn dropped_packets(&self) -> usize {
        self.dropped_packets
    }

    /// Advances the simulated clock by `ticks` ticks and drains what the budget allows.
    pub fn advance_ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    pub fn tick(&mut self) {
        self.tick = self.tick.saturating_add(1);
        self.refill_tokens();
        self.drain_pending();
    }

    /// Drains throttled packets as far as the current window's budget allows.
    pub fn flush(&mut self) {
        self.drain_pending();
    }

    /// Removes every queued effect owned by `plugin` and revokes its generation.
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        self.known_plugins.remove(plugin);
        self.plugin_tokens.remove(plugin);
        self.plugin_packet_tokens.remove(plugin);
        let pending_before = self.pending.len();
        self.pending.retain(|packet| packet.owner() != plugin);
        let packets_before = self.packets.len();
        self.packets.retain(|packet| packet.owner() != plugin);
        (pending_before - self.pending.len()) + (packets_before - self.packets.len())
    }

    /// Removes queued per-player sound packets for a departing player.
    pub fn cleanup_player(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize {
        self.cleanup_player_direct(player)
    }

    pub fn cleanup_player_direct(&mut self, player: PlayerId) -> usize {
        let matches = |packet: &EffectPacket| matches!(packet, EffectPacket::Sound { player: target, .. } if *target == player);
        let pending_before = self.pending.len();
        self.pending.retain(|packet| !matches(packet));
        let packets_before = self.packets.len();
        self.packets.retain(|packet| !matches(packet));
        (pending_before - self.pending.len()) + (packets_before - self.packets.len())
    }

    fn refill_tokens(&mut self) {
        let tps = TICKS_PER_SECOND as usize;
        let byte_cap = self.budget.bytes_per_second.saturating_mul(tps);
        self.global_tokens = self
            .global_tokens
            .saturating_add(self.budget.bytes_per_second)
            .min(byte_cap);
        let packet_cap = MAX_EFFECT_PACKETS_PER_SECOND.saturating_mul(tps);
        self.packet_tokens = self
            .packet_tokens
            .saturating_add(MAX_EFFECT_PACKETS_PER_SECOND)
            .min(packet_cap);
        let cap_bytes = self.budget.bytes_per_second / self.known_plugins.len().max(1);
        let cap = cap_bytes.saturating_mul(tps);
        for tokens in self.plugin_tokens.values_mut() {
            *tokens = tokens.saturating_add(cap_bytes).min(cap);
        }
        let plugin_packet_cap = MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND.saturating_mul(tps);
        for tokens in self.plugin_packet_tokens.values_mut() {
            *tokens = tokens
                .saturating_add(MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND)
                .min(plugin_packet_cap);
        }
        self.refresh_usage();
    }

    fn refresh_usage(&mut self) {
        let tps = TICKS_PER_SECOND as usize;
        let byte_cap = self.budget.bytes_per_second.saturating_mul(tps);
        self.used_bytes = byte_cap.saturating_sub(self.global_tokens).div_ceil(tps);
        let packet_cap = MAX_EFFECT_PACKETS_PER_SECOND.saturating_mul(tps);
        self.used_packets = packet_cap.saturating_sub(self.packet_tokens).div_ceil(tps);
    }

    fn ensure_owner(&self, owner: &EffectOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn reserve(&mut self, size: usize, plugin: &str) -> bool {
        let tps = TICKS_PER_SECOND as usize;
        let cost = size.saturating_mul(tps);
        let cap_bytes = self.budget.bytes_per_second / self.known_plugins.len().max(1);
        let per_plugin_cap = cap_bytes.saturating_mul(tps);
        let plugin_packet_cap = MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND.saturating_mul(tps);
        let plugin_tokens = self
            .plugin_tokens
            .get(plugin)
            .copied()
            .unwrap_or(per_plugin_cap)
            .min(per_plugin_cap);
        let plugin_packet_tokens = self
            .plugin_packet_tokens
            .get(plugin)
            .copied()
            .unwrap_or(plugin_packet_cap)
            .min(plugin_packet_cap);
        if self.global_tokens < cost
            || self.packet_tokens < tps
            || plugin_tokens < cost
            || plugin_packet_tokens < tps
        {
            return false;
        }
        self.global_tokens -= cost;
        self.packet_tokens -= tps;
        self.plugin_tokens
            .insert(plugin.to_owned(), plugin_tokens - cost);
        self.plugin_packet_tokens
            .insert(plugin.to_owned(), plugin_packet_tokens - tps);
        self.refresh_usage();
        true
    }

    fn emit(&mut self, packet: EffectPacket) {
        let owner = packet.owner().to_owned();
        self.known_plugins.insert(owner.clone());
        let size = packet_bytes(&packet);
        if self.reserve(size, &owner) {
            self.packets.push(packet);
            return;
        }
        self.throttled_packets = self.throttled_packets.saturating_add(1);
        if self.pending.len() >= MAX_PENDING_EFFECT_PACKETS {
            self.dropped_packets = self.dropped_packets.saturating_add(1);
            return;
        }
        self.pending.push_back(packet);
    }

    fn drain_pending(&mut self) {
        while let Some(packet) = self.pending.pop_front() {
            let owner = packet.owner().to_owned();
            let size = packet_bytes(&packet);
            if !self.reserve(size, &owner) {
                self.pending.push_front(packet);
                break;
            }
            self.packets.push(packet);
        }
    }
}

impl EffectHost for EffectEngine {
    fn packet_budget(&self) -> &PacketBudget {
        &self.budget
    }

    fn spawn_particle(
        &mut self,
        owner: &EffectOwner,
        location: &Location,
        particle: &Particle,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.emit(EffectPacket::Particle {
            owner: owner.plugin_name().to_owned(),
            location: location.clone(),
            particle: particle.clone(),
        });
        Ok(())
    }

    fn play_sound(
        &mut self,
        owner: &EffectOwner,
        player: PlayerId,
        sound: &Sound,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.emit(EffectPacket::Sound {
            owner: owner.plugin_name().to_owned(),
            player,
            sound: sound.clone(),
        });
        Ok(())
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;
    use crate::feedback::SoundCategory;
    use crate::identity::WorldId;

    fn location() -> SdkResult<Location> {
        Ok(Location::at(WorldId::new("world")?, 1.0, 64.0, 2.0))
    }

    fn particle() -> Particle {
        Particle::new(
            NamespacedKey::from_static("minecraft", "flame"),
            4,
            0.1,
            0.2,
            0.3,
            0.05,
        )
    }

    fn sound() -> SdkResult<Sound> {
        Sound::new(
            NamespacedKey::from_static("minecraft", "bell"),
            SoundCategory::Players,
            1.0,
            1.0,
        )
    }

    #[test]
    fn particle_and_sound_emission_records_packets() -> SdkResult<()> {
        let mut engine = EffectEngine::new();
        let owner = EffectOwner::new("vfx");
        let player_owner = EffectOwner::new("audio");
        let location = location()?;
        let particle = particle();
        let sound = sound()?;
        let player = PlayerId::new(7);
        engine.spawn_particle(&owner, &location, &particle)?;
        engine.play_sound(&player_owner, player, &sound)?;
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(engine.packets_used_in_window(), 2);
        assert!(engine.bytes_used_in_window() > 0);
        assert_eq!(engine.pending_updates(), 0);
        match &engine.packets()[0] {
            EffectPacket::Particle {
                owner: packet_owner,
                location: packet_location,
                particle: packet_particle,
            } => {
                assert_eq!(packet_owner.as_str(), "vfx");
                assert_eq!(packet_location, &location);
                assert_eq!(packet_particle, &particle);
            }
            other => panic!("expected particle packet, got {other:?}"),
        }
        match &engine.packets()[1] {
            EffectPacket::Sound {
                owner: packet_owner,
                player: packet_player,
                sound: packet_sound,
            } => {
                assert_eq!(packet_owner.as_str(), "audio");
                assert_eq!(*packet_player, player);
                assert_eq!(packet_sound, &sound);
            }
            other => panic!("expected sound packet, got {other:?}"),
        }
        assert_eq!(engine.take_packets().len(), 2);
        assert!(engine.packets().is_empty());
        Ok(())
    }

    #[test]
    fn owner_generation_revocation_rejects_stale_but_accepts_fresh() -> SdkResult<()> {
        let mut engine = EffectEngine::new();
        let owner = EffectOwner::new("vfx");
        let location = location()?;
        engine.spawn_particle(&owner, &location, &particle())?;
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "vfx"), 1);
        assert!(matches!(
            engine.spawn_particle(&owner, &location, &particle()),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.play_sound(&owner, PlayerId::new(1), &sound()?),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = EffectOwner::new("vfx");
        engine.spawn_particle(&fresh, &location, &particle())?;
        assert_eq!(engine.packets().len(), 1);
        Ok(())
    }

    #[test]
    fn budget_throttles_then_refills_and_counts_drops() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 100,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = EffectEngine::with_budget(budget);
        let owner = EffectOwner::new("vfx");
        let location = location()?;
        for _ in 0..4 {
            engine.spawn_particle(&owner, &location, &particle())?;
        }
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(engine.pending_updates(), 2);
        assert_eq!(engine.throttled_packets(), 2);
        assert_eq!(engine.dropped_packets(), 0);
        assert!(engine.bytes_used_in_window() <= 100);
        engine.advance_ticks(8);
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(engine.pending_updates(), 2);
        engine.advance_ticks(1);
        assert_eq!(engine.packets().len(), 3);
        assert_eq!(engine.pending_updates(), 1);
        engine.advance_ticks(8);
        assert_eq!(engine.packets().len(), 3);
        engine.advance_ticks(1);
        assert_eq!(engine.packets().len(), 4);
        assert_eq!(engine.pending_updates(), 0);
        assert!(engine.bytes_used_in_window() <= 100);

        let zero = PacketBudget {
            bytes_per_second: 0,
            ..PacketBudget::default()
        };
        let mut engine = EffectEngine::with_budget(zero);
        let sound = sound()?;
        for _ in 0..MAX_PENDING_EFFECT_PACKETS + 2 {
            engine.play_sound(&owner, PlayerId::new(1), &sound)?;
        }
        assert_eq!(engine.packets().len(), 0);
        assert_eq!(engine.pending_updates(), MAX_PENDING_EFFECT_PACKETS);
        assert_eq!(engine.throttled_packets(), MAX_PENDING_EFFECT_PACKETS + 2);
        assert_eq!(engine.dropped_packets(), 2);
        Ok(())
    }

    #[test]
    fn disable_and_player_cleanup_remove_only_owned_queued_effects() -> SdkResult<()> {
        let mut engine = EffectEngine::new();
        let owner_a = EffectOwner::new("plugin-a");
        let owner_b = EffectOwner::new("plugin-b");
        let location = location()?;
        let sound = sound()?;
        let p1 = PlayerId::new(1);
        let p2 = PlayerId::new(2);
        engine.spawn_particle(&owner_a, &location, &particle())?;
        engine.play_sound(&owner_a, p1, &sound)?;
        engine.play_sound(&owner_b, p2, &sound)?;
        assert_eq!(engine.cleanup_plugin_direct("plugin-a"), 2);
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.packets()[0].owner(), "plugin-b");
        assert!(matches!(
            engine.spawn_particle(&owner_a, &location, &particle()),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        engine.play_sound(&owner_b, p2, &sound)?;
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p2), 2);
        assert!(engine.packets().is_empty());

        let zero = PacketBudget {
            bytes_per_second: 0,
            ..PacketBudget::default()
        };
        let mut throttled = EffectEngine::with_budget(zero);
        throttled.play_sound(&EffectOwner::new("plugin-a"), p1, &sound)?;
        throttled.play_sound(&EffectOwner::new("plugin-b"), p2, &sound)?;
        assert_eq!(throttled.pending_updates(), 2);
        assert_eq!(throttled.cleanup_player_direct(p1), 1);
        assert_eq!(throttled.pending_updates(), 1);
        assert_eq!(
            throttled.cleanup_plugin(&HostTeardownToken::new(), "plugin-b"),
            1
        );
        assert_eq!(throttled.pending_updates(), 0);
        Ok(())
    }

    #[test]
    fn per_plugin_buckets_prevent_cross_plugin_starvation() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 300,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = EffectEngine::with_budget(budget);
        let noisy = EffectOwner::new("noisy");
        let quiet = EffectOwner::new("quiet");
        let location = location()?;
        engine.spawn_particle(&quiet, &location, &particle())?;
        engine.take_packets();
        engine.advance_ticks(TICKS_PER_SECOND);
        for _ in 0..20 {
            engine.spawn_particle(&noisy, &location, &particle())?;
        }
        engine.take_packets();
        engine.spawn_particle(&quiet, &location, &particle())?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.packets()[0].owner(), "quiet");
        Ok(())
    }
    #[test]
    fn token_bucket_refills_smoothly_each_tick() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 94,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = EffectEngine::with_budget(budget);
        let owner = EffectOwner::new("vfx");
        let location = location()?;
        for _ in 0..3 {
            engine.spawn_particle(&owner, &location, &particle())?;
        }
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(engine.pending_updates(), 1);
        engine.advance_ticks(9);
        assert_eq!(engine.packets().len(), 2);
        engine.advance_ticks(1);
        assert_eq!(engine.packets().len(), 3);
        assert_eq!(engine.pending_updates(), 0);
        Ok(())
    }

    #[test]
    fn per_plugin_packet_cap_limits_noisy_plugin() -> SdkResult<()> {
        let mut engine = EffectEngine::new();
        let noisy = EffectOwner::new("noisy");
        let quiet = EffectOwner::new("quiet");
        let location = location()?;
        for _ in 0..MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND + 5 {
            engine.spawn_particle(&noisy, &location, &particle())?;
        }
        assert_eq!(
            engine.packets().len(),
            MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND
        );
        assert_eq!(engine.pending_updates(), 5);
        engine.spawn_particle(&quiet, &location, &particle())?;
        assert_eq!(
            engine.packets().len(),
            MAX_EFFECT_PACKETS_PER_PLUGIN_PER_SECOND + 1
        );
        assert_eq!(
            engine.packets().last().map(EffectPacket::owner),
            Some("quiet")
        );
        engine.cleanup_plugin_direct("noisy");
        assert!(!engine.known_plugins.contains("noisy"));
        assert!(!engine.plugin_tokens.contains_key("noisy"));
        assert!(!engine.plugin_packet_tokens.contains_key("noisy"));
        Ok(())
    }
}
