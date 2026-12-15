//! Plugin-owned TextDisplay hologram capability.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::capabilities::HostTeardownToken;
use crate::component::Component;
use crate::display::{PacketBudget, TICKS_PER_SECOND};
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::{PlayerId, WorldId};
use crate::plugin::owner_generation_ceiling;
use crate::spatial::{ChunkPos, Location, Vec3};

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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextDisplayTransform {
    pub translation: Vec3,
    pub scale: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

impl Default for TextDisplayTransform {
    fn default() -> Self {
        Self {
            translation: Vec3::new(0.0, 0.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Billboard {
    #[default]
    Fixed,
    Vertical,
    Horizontal,
    Center,
}

pub type BillboardMode = Billboard;

#[derive(Clone, Debug, PartialEq)]
pub struct TextDisplaySnapshot {
    pub owner: String,
    pub world: WorldId,
    pub location: Location,
    pub lines: Vec<Component>,
    pub transform: TextDisplayTransform,
    pub billboard: Billboard,
    pub background: Option<u32>,
    pub line_width: i32,
    pub visible: bool,
}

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

pub const DEFAULT_TEXT_DISPLAY_LINE_WIDTH: i32 = 200;
pub const MAX_HOLOGRAMS_PER_PLUGIN: usize = 256;
pub const MAX_HOLOGRAMS_GLOBAL: usize = 4_096;
pub const MAX_PENDING_HOLOGRAM_REMOVALS: usize = 4_096;
pub const MAX_HOLOGRAM_TEXT_BYTES: usize = 4096;

/// One host-rendered hologram mutation emitted by [`HologramEngine`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum HologramPacket {
    SpawnTextDisplay {
        handle: TextDisplayHandle,
        world: WorldId,
        location: Location,
        lines: Vec<Component>,
        transform: TextDisplayTransform,
        billboard: Billboard,
        background: Option<u32>,
        line_width: i32,
        visible: bool,
    },
    UpdateTextDisplay {
        handle: TextDisplayHandle,
        lines: Vec<Component>,
        transform: TextDisplayTransform,
        billboard: Billboard,
        background: Option<u32>,
        line_width: i32,
        visible: bool,
    },
    RemoveTextDisplay {
        handle: TextDisplayHandle,
    },
    SetPlayerVisibility {
        handle: TextDisplayHandle,
        player: PlayerId,
        visible: bool,
    },
}

#[derive(Clone, Debug)]
struct TextDisplayEntry {
    owner: String,
    world: WorldId,
    location: Location,
    lines: Vec<Component>,
    transform: TextDisplayTransform,
    billboard: Billboard,
    background: Option<u32>,
    line_width: i32,
    visible: bool,
    viewers: BTreeMap<PlayerId, bool>,
}

#[derive(Clone, Debug, PartialEq)]
struct RenderedDisplay {
    lines: Vec<Component>,
    transform: TextDisplayTransform,
    billboard: Billboard,
    background: Option<u32>,
    line_width: i32,
    visible: bool,
}

impl RenderedDisplay {
    fn from_entry(entry: &TextDisplayEntry) -> Self {
        Self {
            lines: entry.lines.clone(),
            transform: entry.transform,
            billboard: entry.billboard,
            background: entry.background,
            line_width: entry.line_width,
            visible: entry.visible,
        }
    }

    fn matches(&self, entry: &TextDisplayEntry) -> bool {
        self.lines == entry.lines
            && self.transform == entry.transform
            && self.billboard == entry.billboard
            && self.background == entry.background
            && self.line_width == entry.line_width
            && self.visible == entry.visible
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DirtyKey {
    Display(TextDisplayHandle),
    Visibility(TextDisplayHandle, PlayerId),
}

fn component_bytes(component: &Component) -> usize {
    2 + component.to_plain_text().len()
}

fn lines_bytes(lines: &[Component]) -> usize {
    lines.iter().map(component_bytes).sum::<usize>() + lines.len() * 2
}

fn validate_text_bytes(lines: &[Component]) -> SdkResult<()> {
    if lines_bytes(lines) > MAX_HOLOGRAM_TEXT_BYTES {
        return Err(SdkError::InvalidArgument(format!(
            "hologram text exceeds maximum of {MAX_HOLOGRAM_TEXT_BYTES} bytes"
        )));
    }
    Ok(())
}

fn packet_bytes(packet: &HologramPacket) -> usize {
    match packet {
        HologramPacket::SpawnTextDisplay { world, lines, .. } => {
            32 + world.as_str().len() + lines_bytes(lines)
        }
        HologramPacket::UpdateTextDisplay { lines, .. } => 24 + lines_bytes(lines),
        HologramPacket::RemoveTextDisplay { .. } => 16,
        HologramPacket::SetPlayerVisibility { .. } => 24,
    }
}

/// Reference hologram engine with owned TextDisplays, per-player visibility, dirty-diff
/// coalescing and byte budgeting.
pub struct HologramEngine {
    budget: PacketBudget,
    max_per_plugin: usize,
    max_global: usize,
    dropped_removals: u64,
    tick: u64,
    global_tokens: usize,
    used_bytes: usize,
    plugin_tokens: BTreeMap<String, usize>,
    plugin_active: BTreeMap<String, usize>,
    next_handle: u64,
    displays: BTreeMap<TextDisplayHandle, TextDisplayEntry>,
    rendered_displays: BTreeMap<TextDisplayHandle, RenderedDisplay>,
    rendered_visibility: BTreeMap<(TextDisplayHandle, PlayerId), bool>,
    dirty: BTreeSet<DirtyKey>,
    last_emit_tick: BTreeMap<DirtyKey, u64>,
    packets: Vec<HologramPacket>,
    pending_removals: VecDeque<(String, HologramPacket)>,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for HologramEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl HologramEngine {
    pub fn new() -> Self {
        Self::with_budget(PacketBudget::default())
    }

    pub fn with_budget(budget: PacketBudget) -> Self {
        Self::with_limits(budget, MAX_HOLOGRAMS_PER_PLUGIN, MAX_HOLOGRAMS_GLOBAL)
    }

    pub fn with_limits(budget: PacketBudget, max_per_plugin: usize, max_global: usize) -> Self {
        let global_tokens = budget
            .bytes_per_second
            .saturating_mul(TICKS_PER_SECOND as usize);
        Self {
            global_tokens,
            budget,
            max_per_plugin,
            max_global,
            dropped_removals: 0,
            tick: 0,
            used_bytes: 0,
            plugin_tokens: BTreeMap::new(),
            plugin_active: BTreeMap::new(),
            next_handle: 1,
            displays: BTreeMap::new(),
            rendered_displays: BTreeMap::new(),
            rendered_visibility: BTreeMap::new(),
            dirty: BTreeSet::new(),
            last_emit_tick: BTreeMap::new(),
            packets: Vec::new(),
            pending_removals: VecDeque::new(),
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn budget(&self) -> &PacketBudget {
        &self.budget
    }

    pub fn packets(&self) -> &[HologramPacket] {
        &self.packets
    }

    pub fn take_packets(&mut self) -> Vec<HologramPacket> {
        std::mem::take(&mut self.packets)
    }

    pub fn pending_updates(&self) -> usize {
        self.dirty.len()
    }

    pub fn bytes_used_in_window(&self) -> usize {
        self.used_bytes
    }

    pub fn display_count(&self) -> usize {
        self.displays.len()
    }

    pub fn pending_removals_count(&self) -> usize {
        self.pending_removals.len()
    }

    pub fn dropped_removals(&self) -> u64 {
        self.dropped_removals
    }

    pub fn text_display(&self, handle: TextDisplayHandle) -> Option<TextDisplaySnapshot> {
        self.displays.get(&handle).map(|entry| TextDisplaySnapshot {
            owner: entry.owner.clone(),
            world: entry.world.clone(),
            location: entry.location.clone(),
            lines: entry.lines.clone(),
            transform: entry.transform,
            billboard: entry.billboard,
            background: entry.background,
            line_width: entry.line_width,
            visible: entry.visible,
        })
    }

    pub fn text_display_owner(&self, handle: TextDisplayHandle) -> Option<&str> {
        self.displays.get(&handle).map(|entry| entry.owner.as_str())
    }

    pub fn text_display_lines(&self, handle: TextDisplayHandle) -> Option<&[Component]> {
        self.displays
            .get(&handle)
            .map(|entry| entry.lines.as_slice())
    }

    pub fn text_display_location(&self, handle: TextDisplayHandle) -> Option<&Location> {
        self.displays.get(&handle).map(|entry| &entry.location)
    }

    pub fn viewers(&self, handle: TextDisplayHandle) -> Vec<PlayerId> {
        self.displays
            .get(&handle)
            .map(|entry| entry.viewers.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn player_visibility(&self, handle: TextDisplayHandle, player: PlayerId) -> Option<bool> {
        self.displays
            .get(&handle)
            .and_then(|entry| entry.viewers.get(&player).copied())
    }

    pub fn is_visible_to(&self, handle: TextDisplayHandle, player: PlayerId) -> bool {
        self.displays.get(&handle).is_some_and(|entry| {
            entry.visible && entry.viewers.get(&player).copied().unwrap_or(true)
        })
    }

    /// Advances the simulated clock by one tick and emits due coalesced updates.
    pub fn tick(&mut self) {
        self.tick = self.tick.saturating_add(1);
        self.refill_tokens();
        self.drain_pending_removals();
        self.pump(false);
    }

    /// Advances the simulated clock by `ticks` ticks.
    pub fn advance_ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    /// Emits every pending update regardless of coalescing delay, as far as the byte cap allows.
    pub fn flush(&mut self) {
        self.drain_pending_removals();
        self.pump(true);
    }

    pub fn update_lines(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        lines: &[Component],
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        validate_text_bytes(lines)?;
        self.entry_mut(owner, handle)?.lines = lines.to_vec();
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_transform(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        transform: TextDisplayTransform,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?.transform = transform;
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_billboard(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        billboard: Billboard,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?.billboard = billboard;
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_background(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        background: Option<u32>,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?.background = background;
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_line_width(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        line_width: i32,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?.line_width = line_width;
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_visibility(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        visible: bool,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?.visible = visible;
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(())
    }

    pub fn update_player_visibility(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        player: PlayerId,
        visible: bool,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?;
        self.set_player_visibility(handle, player, visible)
    }

    pub(crate) fn set_player_visibility(
        &mut self,
        handle: TextDisplayHandle,
        player: PlayerId,
        visible: bool,
    ) -> SdkResult<()> {
        {
            let Some(entry) = self.displays.get_mut(&handle) else {
                return Err(SdkError::InvalidArgument(format!(
                    "unknown text display handle {}",
                    handle.0
                )));
            };
            entry.viewers.insert(player, visible);
        }
        self.mark_dirty(DirtyKey::Visibility(handle, player));
        Ok(())
    }

    /// Removes every hologram owned by `plugin` and revokes its generation.
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let handles: Vec<TextDisplayHandle> = self
            .displays
            .iter()
            .filter(|(_, entry)| entry.owner == plugin)
            .map(|(&handle, _)| handle)
            .collect();
        let mut removed = 0;
        for handle in handles {
            if self.remove_display(handle, true) {
                removed += 1;
            }
        }
        self.plugin_active.remove(plugin);
        self.plugin_tokens.remove(plugin);
        removed
    }

    /// Removes a player's visibility overrides from every hologram.
    pub fn cleanup_player_direct(&mut self, player: PlayerId) -> usize {
        let handles: Vec<(TextDisplayHandle, String)> = self
            .displays
            .iter()
            .filter(|(_, entry)| entry.viewers.contains_key(&player))
            .map(|(&handle, entry)| (handle, entry.owner.clone()))
            .collect();
        let mut removed = 0;
        for (handle, owner) in handles {
            let had = self
                .displays
                .get_mut(&handle)
                .and_then(|entry| entry.viewers.remove(&player));
            if had.is_some() {
                self.clear_visibility(handle, player);
                self.try_emit_for(
                    HologramPacket::SetPlayerVisibility {
                        handle,
                        player,
                        visible: false,
                    },
                    true,
                    &owner,
                );
                removed += 1;
            }
        }
        removed
    }

    /// Removes every hologram anchored in `chunk` of `world`.
    pub fn cleanup_chunk_direct(&mut self, world: &WorldId, chunk: ChunkPos) -> usize {
        let handles: Vec<TextDisplayHandle> = self
            .displays
            .iter()
            .filter(|(_, entry)| &entry.world == world && entry.location.chunk_pos() == chunk)
            .map(|(&handle, _)| handle)
            .collect();
        let mut removed = 0;
        for handle in handles {
            if self.remove_display(handle, true) {
                removed += 1;
            }
        }
        removed
    }

    fn take_display(&mut self, handle: TextDisplayHandle) -> Option<TextDisplayEntry> {
        let entry = self.displays.remove(&handle)?;
        self.plugin_object_removed(&entry.owner);
        Some(entry)
    }

    fn refill_tokens(&mut self) {
        let tps = TICKS_PER_SECOND as usize;
        let byte_cap = self.budget.bytes_per_second.saturating_mul(tps);
        self.global_tokens = self
            .global_tokens
            .saturating_add(self.budget.bytes_per_second)
            .min(byte_cap);
        let plugins: Vec<String> = self.plugin_tokens.keys().cloned().collect();
        for plugin in plugins {
            let cap_bytes = self.budget.bytes_per_second / self.active_plugin_count(&plugin);
            let cap = cap_bytes.saturating_mul(tps);
            if let Some(tokens) = self.plugin_tokens.get_mut(&plugin) {
                *tokens = tokens.saturating_add(cap_bytes).min(cap);
            }
        }
        self.refresh_usage();
    }

    fn refresh_usage(&mut self) {
        let tps = TICKS_PER_SECOND as usize;
        let byte_cap = self.budget.bytes_per_second.saturating_mul(tps);
        self.used_bytes = byte_cap.saturating_sub(self.global_tokens).div_ceil(tps);
    }

    fn plugin_object_added(&mut self, plugin: &str) {
        *self.plugin_active.entry(plugin.to_owned()).or_insert(0) += 1;
    }

    fn plugin_object_removed(&mut self, plugin: &str) {
        let remove = if let Some(count) = self.plugin_active.get_mut(plugin) {
            *count = count.saturating_sub(1);
            *count == 0
        } else {
            false
        };
        if remove {
            self.plugin_active.remove(plugin);
            self.plugin_tokens.remove(plugin);
        }
    }

    fn ensure_owner(&self, owner: &HologramOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn entry_mut(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
    ) -> SdkResult<&mut TextDisplayEntry> {
        let Some(entry) = self.displays.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown text display handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("hologram.text_display.{}", handle.0),
            });
        }
        Ok(entry)
    }

    fn matches_rendered(&self, key: &DirtyKey) -> bool {
        match key {
            DirtyKey::Display(handle) => match self.displays.get(handle) {
                Some(entry) => self
                    .rendered_displays
                    .get(handle)
                    .is_some_and(|rendered| rendered.matches(entry)),
                None => !self.rendered_displays.contains_key(handle),
            },
            DirtyKey::Visibility(handle, player) => {
                let desired = self
                    .displays
                    .get(handle)
                    .and_then(|entry| entry.viewers.get(player).copied());
                match desired {
                    Some(visible) => {
                        self.rendered_visibility.get(&(*handle, *player)) == Some(&visible)
                    }
                    None => !self.rendered_visibility.contains_key(&(*handle, *player)),
                }
            }
        }
    }

    fn active_plugin_count(&self, plugin: &str) -> usize {
        let total =
            self.plugin_active.len() + usize::from(!self.plugin_active.contains_key(plugin));
        total.max(1)
    }

    fn try_emit_for(&mut self, packet: HologramPacket, force: bool, plugin: &str) -> bool {
        let size = packet_bytes(&packet);
        if !force && !self.try_reserve_for(size, plugin) {
            return false;
        }
        if force {
            let cost = size.saturating_mul(TICKS_PER_SECOND as usize);
            self.global_tokens = self.global_tokens.saturating_sub(cost);
            self.refresh_usage();
        }
        self.packets.push(packet);
        true
    }

    fn try_reserve_for(&mut self, size: usize, plugin: &str) -> bool {
        let tps = TICKS_PER_SECOND as usize;
        let cost = size.saturating_mul(tps);
        let cap_bytes = self.budget.bytes_per_second / self.active_plugin_count(plugin);
        let per_plugin_cap = cap_bytes.saturating_mul(tps);
        let plugin_tokens = self
            .plugin_tokens
            .get(plugin)
            .copied()
            .unwrap_or(per_plugin_cap)
            .min(per_plugin_cap);
        if self.global_tokens < cost || plugin_tokens < cost {
            return false;
        }
        self.global_tokens -= cost;
        self.plugin_tokens
            .insert(plugin.to_owned(), plugin_tokens - cost);
        self.refresh_usage();
        true
    }

    fn emit_removal_for(&mut self, packet: HologramPacket, plugin: &str) {
        let size = packet_bytes(&packet);
        if !self.try_reserve_for(size, plugin) {
            if self.pending_removals.len() >= MAX_PENDING_HOLOGRAM_REMOVALS {
                self.dropped_removals = self.dropped_removals.saturating_add(1);
            } else {
                self.pending_removals.push_back((plugin.to_owned(), packet));
            }
            return;
        }
        self.packets.push(packet);
    }

    fn drain_pending_removals(&mut self) {
        while let Some((plugin, packet)) = self.pending_removals.pop_front() {
            let size = packet_bytes(&packet);
            if !self.try_reserve_for(size, &plugin) {
                self.pending_removals.push_front((plugin, packet));
                break;
            }
            self.packets.push(packet);
        }
    }

    fn emit_key(&mut self, key: &DirtyKey) -> bool {
        let plugin = match key {
            DirtyKey::Display(handle) | DirtyKey::Visibility(handle, _) => self
                .displays
                .get(handle)
                .map(|entry| entry.owner.clone())
                .unwrap_or_else(|| "hologram".to_owned()),
        };
        let packet = match key {
            DirtyKey::Display(handle) => {
                let handle = *handle;
                let Some(entry) = self.displays.get(&handle) else {
                    return true;
                };
                if self.rendered_displays.contains_key(&handle) {
                    HologramPacket::UpdateTextDisplay {
                        handle,
                        lines: entry.lines.clone(),
                        transform: entry.transform,
                        billboard: entry.billboard,
                        background: entry.background,
                        line_width: entry.line_width,
                        visible: entry.visible,
                    }
                } else {
                    HologramPacket::SpawnTextDisplay {
                        handle,
                        world: entry.world.clone(),
                        location: entry.location.clone(),
                        lines: entry.lines.clone(),
                        transform: entry.transform,
                        billboard: entry.billboard,
                        background: entry.background,
                        line_width: entry.line_width,
                        visible: entry.visible,
                    }
                }
            }
            DirtyKey::Visibility(handle, player) => {
                let (handle, player) = (*handle, *player);
                let Some(&visible) = self
                    .displays
                    .get(&handle)
                    .and_then(|entry| entry.viewers.get(&player))
                else {
                    return true;
                };
                HologramPacket::SetPlayerVisibility {
                    handle,
                    player,
                    visible,
                }
            }
        };
        if !self.try_emit_for(packet, false, &plugin) {
            return false;
        }
        self.record_rendered(key);
        true
    }

    fn record_rendered(&mut self, key: &DirtyKey) {
        match key {
            DirtyKey::Display(handle) => {
                if let Some(entry) = self.displays.get(handle) {
                    self.rendered_displays
                        .insert(*handle, RenderedDisplay::from_entry(entry));
                } else {
                    self.rendered_displays.remove(handle);
                }
            }
            DirtyKey::Visibility(handle, player) => {
                let desired = self
                    .displays
                    .get(handle)
                    .and_then(|entry| entry.viewers.get(player).copied());
                if let Some(visible) = desired {
                    self.rendered_visibility.insert((*handle, *player), visible);
                } else {
                    self.rendered_visibility.remove(&(*handle, *player));
                }
            }
        }
    }

    fn mark_dirty(&mut self, key: DirtyKey) {
        if self.matches_rendered(&key) {
            self.dirty.remove(&key);
            return;
        }
        let coalesce = self.budget.coalesce_ticks;
        let due = coalesce == 0
            || match self.last_emit_tick.get(&key) {
                Some(&last) => self.tick >= last.saturating_add(u64::from(coalesce)),
                None => true,
            };
        if due && self.emit_key(&key) {
            self.last_emit_tick.insert(key.clone(), self.tick);
            self.dirty.remove(&key);
            return;
        }
        self.dirty.insert(key);
    }

    fn pump(&mut self, force: bool) {
        let keys: Vec<DirtyKey> = self.dirty.iter().cloned().collect();
        for key in keys {
            if self.matches_rendered(&key) {
                self.dirty.remove(&key);
                continue;
            }
            if !force {
                let delay = u64::from(self.budget.coalesce_ticks);
                if delay > 0
                    && self
                        .last_emit_tick
                        .get(&key)
                        .is_some_and(|&last| self.tick < last.saturating_add(delay))
                {
                    continue;
                }
            }
            if self.emit_key(&key) {
                self.last_emit_tick.insert(key.clone(), self.tick);
                self.dirty.remove(&key);
            }
        }
    }

    fn clear_visibility(&mut self, handle: TextDisplayHandle, player: PlayerId) {
        let key = DirtyKey::Visibility(handle, player);
        self.dirty.remove(&key);
        self.last_emit_tick.remove(&key);
        self.rendered_visibility.remove(&(handle, player));
    }

    fn remove_display(&mut self, handle: TextDisplayHandle, force_removal: bool) -> bool {
        let Some(entry) = self.take_display(handle) else {
            return false;
        };
        let plugin = entry.owner;
        self.rendered_displays.remove(&handle);
        self.rendered_visibility.retain(|(h, _), _| *h != handle);
        self.dirty.retain(|key| match key {
            DirtyKey::Display(h) => *h != handle,
            DirtyKey::Visibility(h, _) => *h != handle,
        });
        self.last_emit_tick.retain(|key, _| match key {
            DirtyKey::Display(h) => *h != handle,
            DirtyKey::Visibility(h, _) => *h != handle,
        });
        self.pending_removals.retain(|(_, packet)| {
            !matches!(packet, HologramPacket::RemoveTextDisplay { handle: h } if *h == handle)
        });
        let packet = HologramPacket::RemoveTextDisplay { handle };
        if force_removal {
            self.try_emit_for(packet, true, &plugin);
        } else {
            self.emit_removal_for(packet, &plugin);
        }
        true
    }
}

impl HologramHost for HologramEngine {
    fn packet_budget(&self) -> &PacketBudget {
        &self.budget
    }

    fn spawn_text_display(
        &mut self,
        owner: &HologramOwner,
        world: &WorldId,
        location: &Location,
        lines: &[Component],
    ) -> SdkResult<TextDisplayHandle> {
        self.ensure_owner(owner)?;
        validate_text_bytes(lines)?;
        let plugin = owner.plugin_name();
        let owned = self
            .displays
            .values()
            .filter(|entry| entry.owner == plugin)
            .count();
        if owned >= self.max_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "hologram quota reached for plugin {plugin}: {owned}/{}",
                self.max_per_plugin
            )));
        }
        let total = self.displays.len();
        if total >= self.max_global {
            return Err(SdkError::InvalidArgument(format!(
                "global hologram quota reached: {total}/{}",
                self.max_global
            )));
        }
        let handle = TextDisplayHandle(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.displays.insert(
            handle,
            TextDisplayEntry {
                owner: owner.plugin_name().to_owned(),
                world: world.clone(),
                location: location.clone(),
                lines: lines.to_vec(),
                transform: TextDisplayTransform::default(),
                billboard: Billboard::default(),
                background: None,
                line_width: DEFAULT_TEXT_DISPLAY_LINE_WIDTH,
                visible: true,
                viewers: BTreeMap::new(),
            },
        );
        self.plugin_object_added(owner.plugin_name());
        self.mark_dirty(DirtyKey::Display(handle));
        Ok(handle)
    }

    fn update_text_display(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
        lines: &[Component],
    ) -> SdkResult<()> {
        self.update_lines(owner, handle, lines)
    }

    fn remove_text_display(
        &mut self,
        owner: &HologramOwner,
        handle: TextDisplayHandle,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.entry_mut(owner, handle)?;
        self.remove_display(handle, false);
        Ok(())
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }

    fn cleanup_player(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize {
        self.cleanup_player_direct(player)
    }

    fn cleanup_chunk(
        &mut self,
        _token: &HostTeardownToken,
        world: &WorldId,
        chunk: ChunkPos,
    ) -> usize {
        self.cleanup_chunk_direct(world, chunk)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    fn player(raw: u128) -> PlayerId {
        PlayerId::new(raw)
    }

    fn text(value: &str) -> Component {
        Component::text(value)
    }

    fn world(name: &str) -> WorldId {
        WorldId::new(name).expect("valid world id")
    }

    #[test]
    fn spawn_update_despawn_lifecycle() -> SdkResult<()> {
        let budget = PacketBudget {
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = HologramEngine::with_budget(budget);
        let owner = HologramOwner::new("holo");
        let world = world("world");
        let location = Location::at(world.clone(), 1.0, 64.0, 2.0);
        let handle = engine.spawn_text_display(&owner, &world, &location, &[text("hello")])?;
        assert_eq!(engine.packets().len(), 1);
        assert!(matches!(
            engine.packets().first(),
            Some(HologramPacket::SpawnTextDisplay { handle: h, .. }) if *h == handle
        ));
        assert_eq!(engine.text_display_owner(handle), Some("holo"));
        assert_eq!(
            engine.text_display_lines(handle),
            Some(&[text("hello")][..])
        );

        engine.update_text_display(&owner, handle, &[text("hello")])?;
        assert_eq!(engine.packets().len(), 1);
        engine.update_text_display(&owner, handle, &[text("two"), text("lines")])?;
        assert_eq!(engine.packets().len(), 2);
        let transform = TextDisplayTransform {
            translation: Vec3::new(0.0, 1.0, 0.0),
            scale: Vec3::new(2.0, 2.0, 2.0),
            yaw: 45.0,
            ..TextDisplayTransform::default()
        };
        engine.update_transform(&owner, handle, transform)?;
        engine.update_billboard(&owner, handle, Billboard::Center)?;
        engine.update_background(&owner, handle, Some(0x40000000))?;
        engine.update_line_width(&owner, handle, 120)?;
        engine.update_visibility(&owner, handle, false)?;
        assert_eq!(engine.packets().len(), 7);
        let snapshot = engine.text_display(handle).expect("display exists");
        assert_eq!(snapshot.transform, transform);
        assert_eq!(snapshot.billboard, Billboard::Center);
        assert_eq!(snapshot.background, Some(0x40000000));
        assert_eq!(snapshot.line_width, 120);
        assert!(!snapshot.visible);

        engine.remove_text_display(&owner, handle)?;
        assert_eq!(engine.packets().len(), 8);
        assert!(matches!(
            engine.packets().last(),
            Some(HologramPacket::RemoveTextDisplay { handle: h }) if *h == handle
        ));
        assert!(engine.text_display(handle).is_none());
        assert!(matches!(
            engine.remove_text_display(&owner, handle),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn dirty_diff_coalesces_updates_and_flushes() -> SdkResult<()> {
        let mut engine = HologramEngine::new();
        let owner = HologramOwner::new("holo");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let handle = engine.spawn_text_display(&owner, &world, &location, &[text("a")])?;
        assert_eq!(engine.packets().len(), 1);
        engine.update_text_display(&owner, handle, &[text("b")])?;
        engine.update_text_display(&owner, handle, &[text("c")])?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.pending_updates(), 1);
        engine.tick();
        assert_eq!(engine.packets().len(), 2);
        match engine.packets().last().expect("update packet") {
            HologramPacket::UpdateTextDisplay { lines, .. } => {
                assert_eq!(lines, &vec![text("c")]);
            }
            other => panic!("expected update packet, got {other:?}"),
        }
        assert_eq!(engine.pending_updates(), 0);
        engine.flush();
        assert_eq!(engine.packets().len(), 2);
        Ok(())
    }

    #[test]
    fn owner_isolation_and_stale_generation_rejection() -> SdkResult<()> {
        let mut engine = HologramEngine::new();
        let owner = HologramOwner::new("plugin-a");
        let intruder = HologramOwner::new("plugin-b");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let handle = engine.spawn_text_display(&owner, &world, &location, &[text("a")])?;
        assert!(matches!(
            engine.update_text_display(&intruder, handle, &[text("b")]),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.remove_text_display(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.update_transform(&intruder, handle, TextDisplayTransform::default()),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert_eq!(engine.text_display_lines(handle), Some(&[text("a")][..]));

        let stale = HologramOwner::with_generation("plugin-a", 1);
        assert_eq!(engine.cleanup_plugin_direct("plugin-a"), 1);
        assert!(matches!(
            engine.spawn_text_display(&stale, &world, &location, &[text("late")]),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = HologramOwner::new("plugin-a");
        engine.spawn_text_display(&fresh, &world, &location, &[text("fresh")])?;
        Ok(())
    }

    #[test]
    fn budget_throttles_updates_and_drains_pending_removals() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 80,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = HologramEngine::with_budget(budget.clone());
        let owner = HologramOwner::new("plugin-a");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let handle = engine.spawn_text_display(&owner, &world, &location, &[text("a")])?;
        let first = engine.packets().len();
        let mut accepted = 0;
        for index in 0..20 {
            engine.update_text_display(&owner, handle, &[text(&format!("line-{index:02}"))])?;
            if engine.packets().len() > first + accepted {
                accepted += 1;
            }
            assert!(engine.bytes_used_in_window() <= 80);
        }
        assert!(accepted > 0);
        assert!(accepted < 20);
        assert!(engine.pending_updates() > 0);
        let before_refill = engine.packets().len();
        engine.advance_ticks(TICKS_PER_SECOND);
        assert!(engine.packets().len() >= before_refill);
        assert!(engine.packets().len() > before_refill);
        assert_eq!(engine.pending_updates(), 0);
        engine.update_text_display(&owner, handle, &[text("after-refill")])?;
        assert_eq!(engine.pending_updates(), 0);

        let used = engine.bytes_used_in_window();
        let removals_before = engine
            .packets()
            .iter()
            .filter(|packet| matches!(packet, HologramPacket::RemoveTextDisplay { .. }))
            .count();
        engine.remove_text_display(&owner, handle)?;
        assert_eq!(engine.bytes_used_in_window(), used);
        assert_eq!(
            engine
                .packets()
                .iter()
                .filter(|packet| matches!(packet, HologramPacket::RemoveTextDisplay { .. }))
                .count(),
            removals_before
        );
        assert!(engine.text_display(handle).is_none());
        engine.advance_ticks(TICKS_PER_SECOND);
        assert_eq!(
            engine
                .packets()
                .iter()
                .filter(|packet| matches!(packet, HologramPacket::RemoveTextDisplay { .. }))
                .count(),
            removals_before + 1
        );
        assert!(matches!(
            engine.packets().last(),
            Some(HologramPacket::RemoveTextDisplay { handle: h }) if *h == handle
        ));
        Ok(())
    }

    #[test]
    fn visibility_coalesces_per_player_and_cleans_on_quit() -> SdkResult<()> {
        let budget = PacketBudget {
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = HologramEngine::with_budget(budget);
        let owner = HologramOwner::new("holo");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let handle = engine.spawn_text_display(&owner, &world, &location, &[text("a")])?;
        let p = player(1);
        engine.take_packets();
        engine.update_player_visibility(&owner, handle, p, false)?;
        engine.set_player_visibility(handle, p, false)?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.player_visibility(handle, p), Some(false));
        assert!(!engine.is_visible_to(handle, p));
        assert_eq!(engine.viewers(handle), vec![p]);
        engine.take_packets();
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p), 1);
        let packets = engine.take_packets();
        assert_eq!(
            packets,
            vec![HologramPacket::SetPlayerVisibility {
                handle,
                player: p,
                visible: false,
            }]
        );
        assert_eq!(engine.cleanup_player_direct(p), 0);
        assert!(engine.viewers(handle).is_empty());
        Ok(())
    }

    #[test]
    fn plugin_disable_and_chunk_unload_clean_owned_displays() -> SdkResult<()> {
        let mut engine = HologramEngine::new();
        let owner = HologramOwner::new("plugin-a");
        let other = HologramOwner::new("plugin-b");
        let world_a = world("world-a");
        let world_b = world("world-b");
        let first = engine.spawn_text_display(
            &owner,
            &world_a,
            &Location::at(world_a.clone(), 1.0, 64.0, 1.0),
            &[text("first")],
        )?;
        let second = engine.spawn_text_display(
            &owner,
            &world_a,
            &Location::at(world_a.clone(), 20.0, 64.0, 1.0),
            &[text("second")],
        )?;
        let third = engine.spawn_text_display(
            &other,
            &world_a,
            &Location::at(world_a.clone(), 2.0, 64.0, 20.0),
            &[text("other")],
        )?;
        let foreign_world = engine.spawn_text_display(
            &other,
            &world_b,
            &Location::at(world_b.clone(), 1.0, 64.0, 1.0),
            &[text("foreign")],
        )?;
        engine.take_packets();
        let chunk = ChunkPos::new(0, 0);
        assert_eq!(
            engine.cleanup_chunk(&HostTeardownToken::new(), &world_a, chunk),
            1
        );
        assert!(engine.text_display(first).is_none());
        assert!(engine.text_display(second).is_some());
        assert!(engine.text_display(third).is_some());
        assert!(engine.text_display(foreign_world).is_some());
        assert_eq!(
            engine
                .take_packets()
                .iter()
                .filter(|packet| matches!(
                    packet,
                    HologramPacket::RemoveTextDisplay { handle } if *handle == first
                ))
                .count(),
            1
        );

        let removed = engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a");
        assert_eq!(removed, 1);
        assert!(engine.text_display(second).is_none());
        assert!(engine.text_display(third).is_some());
        let packets = engine.take_packets();
        assert_eq!(
            packets,
            vec![HologramPacket::RemoveTextDisplay { handle: second }]
        );
        assert_eq!(engine.cleanup_plugin_direct("plugin-a"), 0);
        assert!(matches!(
            engine.remove_text_display(&owner, second),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        Ok(())
    }

    #[test]
    fn per_plugin_and_global_hologram_quotas_are_enforced() -> SdkResult<()> {
        let mut engine = HologramEngine::with_limits(PacketBudget::default(), 2, 3);
        let a = HologramOwner::new("plugin-a");
        let b = HologramOwner::new("plugin-b");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let first = engine.spawn_text_display(&a, &world, &location, &[text("first")])?;
        engine.spawn_text_display(&a, &world, &location, &[text("second")])?;
        assert!(matches!(
            engine.spawn_text_display(&a, &world, &location, &[text("third")]),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.spawn_text_display(&b, &world, &location, &[text("third")])?;
        assert!(matches!(
            engine.spawn_text_display(&b, &world, &location, &[text("fourth")]),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.remove_text_display(&a, first)?;
        engine.spawn_text_display(&b, &world, &location, &[text("fourth")])?;
        assert_eq!(engine.display_count(), 3);
        Ok(())
    }

    #[test]
    fn pending_hologram_removals_are_capped_and_counted() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 0,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = HologramEngine::with_budget(budget);
        let owner = HologramOwner::new("plugin-a");
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let attempts = MAX_PENDING_HOLOGRAM_REMOVALS + 7;
        for index in 0..attempts {
            let handle = engine.spawn_text_display(&owner, &world, &location, &[text("a")])?;
            engine.remove_text_display(&owner, handle)?;
            assert!(engine.pending_removals_count() <= MAX_PENDING_HOLOGRAM_REMOVALS);
            let expected_drops = index.saturating_sub(MAX_PENDING_HOLOGRAM_REMOVALS - 1) as u64;
            assert_eq!(engine.dropped_removals(), expected_drops);
        }
        assert_eq!(
            engine.pending_removals_count(),
            MAX_PENDING_HOLOGRAM_REMOVALS
        );
        assert_eq!(engine.dropped_removals(), 7);
        Ok(())
    }

    #[test]
    fn per_plugin_buckets_prevent_starvation_and_text_is_capped() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 256,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = HologramEngine::with_budget(budget);
        let world = world("world");
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        let noisy = HologramOwner::new("noisy");
        let quiet = HologramOwner::new("quiet");
        let quiet_handle = engine.spawn_text_display(&quiet, &world, &location, &[text("q")])?;
        engine.take_packets();
        let noisy_handle = engine.spawn_text_display(&noisy, &world, &location, &[text("a")])?;
        for index in 0..100 {
            engine.update_text_display(
                &noisy,
                noisy_handle,
                &[text(&format!("noise-{index:03}"))],
            )?;
        }
        engine.take_packets();
        engine.update_text_display(&quiet, quiet_handle, &[text("updated")])?;
        assert!(engine.packets().iter().any(
            |packet| matches!(packet, HologramPacket::UpdateTextDisplay { handle, .. } if *handle == quiet_handle)
        ));
        let too_big = vec![text(&"x".repeat(MAX_HOLOGRAM_TEXT_BYTES + 1))];
        assert!(matches!(
            engine.update_text_display(&quiet, quiet_handle, &too_big),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.spawn_text_display(&quiet, &world, &location, &too_big),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }
}
