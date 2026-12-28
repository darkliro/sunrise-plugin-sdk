//! Host-rendered per-player display surface and packet budget.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::capabilities::HostTeardownToken;
use crate::component::{Component, NamedColor};
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::feedback::BossBar;
use crate::identity::PlayerId;
use crate::plugin::owner_generation_ceiling;
use crate::scoreboard::TeamOptionStatus;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged display token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::display::DisplayOwner;
    /// let _ = DisplayOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::display::DisplayOwner;
    /// let _ = DisplayOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: DisplayOwner) {}
    /// ```
    DisplayOwner
);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SidebarHandle(pub u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BossBarHandle(pub u64);

pub const MAX_PENDING_DISPLAY_REMOVALS: usize = 4096;

/// Cap applied to host-rendered display updates.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PacketBudget {
    pub max_sidebar_lines: usize,
    pub max_teams: usize,
    pub max_teams_entries: usize,
    pub bytes_per_second: usize,
    pub coalesce_ticks: u32,
}

impl Default for PacketBudget {
    fn default() -> Self {
        Self {
            max_sidebar_lines: 15,
            max_teams: 256,
            max_teams_entries: 4_096,
            bytes_per_second: 65_536,
            coalesce_ticks: 1,
        }
    }
}

impl PacketBudget {
    pub fn new() -> Self {
        Self::default()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TeamSortOrder {
    #[default]
    Ascending,
    Descending,
}

/// Host-rendered team prefix/suffix/sort update.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TeamSpec {
    pub name: String,
    pub display_name: Component,
    pub prefix: Component,
    pub suffix: Component,
    pub color: Option<NamedColor>,
    pub sort_order: TeamSortOrder,
    pub entries: Vec<String>,
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
    pub name_tag_visibility: TeamOptionStatus,
    pub collision_rule: TeamOptionStatus,
    pub death_message_visibility: TeamOptionStatus,
}

impl TeamSpec {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            display_name: Component::text(name.clone()),
            name,
            prefix: Component::empty(),
            suffix: Component::empty(),
            color: None,
            sort_order: TeamSortOrder::default(),
            entries: Vec::new(),
            friendly_fire: true,
            see_friendly_invisibles: false,
            name_tag_visibility: TeamOptionStatus::Always,
            collision_rule: TeamOptionStatus::Always,
            death_message_visibility: TeamOptionStatus::Always,
        }
    }
}

/// Host-rendered per-player stateful display surface.
pub trait DisplayHost {
    fn packet_budget(&self) -> &PacketBudget;

    fn set_sidebar(
        &mut self,
        owner: &DisplayOwner,
        player: PlayerId,
        title: &Component,
        lines: &[Component],
    ) -> SdkResult<SidebarHandle>;

    fn update_sidebar(
        &mut self,
        owner: &DisplayOwner,
        handle: SidebarHandle,
        title: &Component,
        lines: &[Component],
    ) -> SdkResult<()>;

    fn remove_sidebar(&mut self, owner: &DisplayOwner, handle: SidebarHandle) -> SdkResult<()>;

    fn set_team(&mut self, owner: &DisplayOwner, team: TeamSpec) -> SdkResult<()>;

    fn remove_team(&mut self, owner: &DisplayOwner, name: &str) -> SdkResult<()>;

    fn create_boss_bar(&mut self, owner: &DisplayOwner, bar: &BossBar) -> SdkResult<BossBarHandle>;

    fn update_boss_bar(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        bar: &BossBar,
    ) -> SdkResult<()>;

    fn remove_boss_bar(&mut self, owner: &DisplayOwner, handle: BossBarHandle) -> SdkResult<()>;

    /// Adds one viewer to an owned boss bar. Defaults to unsupported for older hosts.
    fn add_viewer(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        player: PlayerId,
    ) -> SdkResult<()> {
        let _ = (owner, handle, player);
        Err(SdkError::Unsupported(
            "boss bar viewers are not supported by this host".to_owned(),
        ))
    }

    /// Removes one viewer from an owned boss bar. Defaults to unsupported for older hosts.
    fn remove_viewer(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        player: PlayerId,
    ) -> SdkResult<()> {
        let _ = (owner, handle, player);
        Err(SdkError::Unsupported(
            "boss bar viewers are not supported by this host".to_owned(),
        ))
    }

    /// Replaces the viewer set of an owned boss bar. Defaults to unsupported for older hosts.
    fn set_viewers(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        players: &[PlayerId],
    ) -> SdkResult<()> {
        let _ = (owner, handle, players);
        Err(SdkError::Unsupported(
            "boss bar viewers are not supported by this host".to_owned(),
        ))
    }

    /// BossBar shim used by [`crate::feedback::FeedbackSink::show_boss_bar`] when a host owns a
    /// display surface; takes precedence over the server-global scoreboard.
    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar) -> SdkResult<()>;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;

    fn cleanup_player(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize;
}

pub const TICKS_PER_SECOND: u32 = 20;

/// Maximum number of boss bars a single plugin may own.
pub const MAX_BOSS_BARS_PER_PLUGIN: usize = 32;

/// Maximum number of boss bars across all plugins.
pub const MAX_BOSS_BARS_GLOBAL: usize = 512;

/// One host-rendered display mutation emitted by [`DisplayEngine`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DisplayPacket {
    Sidebar {
        player: PlayerId,
        handle: SidebarHandle,
        title: Component,
        lines: Vec<Component>,
    },
    ResetSidebar {
        player: PlayerId,
    },
    Team {
        team: Box<TeamSpec>,
    },
    RemoveTeam {
        name: String,
    },
    BossBar {
        handle: BossBarHandle,
        bar: BossBar,
    },
    RemoveBossBar {
        handle: BossBarHandle,
    },
    ShowBossBar {
        player: PlayerId,
        bar: BossBar,
    },
    ResetBossBar {
        player: PlayerId,
    },
}

#[derive(Clone, Debug)]
struct SidebarEntry {
    owner: String,
    player: PlayerId,
    title: Component,
    lines: Vec<Component>,
}

#[derive(Clone, Debug)]
struct TeamEntry {
    owner: String,
    spec: TeamSpec,
}

#[derive(Clone, Debug)]
struct BossBarEntry {
    owner: String,
    bar: BossBar,
    viewers: BTreeSet<PlayerId>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DirtyKey {
    Sidebar(PlayerId),
    Team(String),
    BossBar(BossBarHandle),
    Shim(PlayerId),
}

fn component_bytes(component: &Component) -> usize {
    2 + component.to_plain_text().len()
}

fn packet_bytes(packet: &DisplayPacket) -> usize {
    match packet {
        DisplayPacket::Sidebar { title, lines, .. } => {
            16 + component_bytes(title)
                + lines
                    .iter()
                    .map(|line| 2 + component_bytes(line))
                    .sum::<usize>()
        }
        DisplayPacket::ResetSidebar { .. } => 8,
        DisplayPacket::Team { team } => {
            16 + team.name.len()
                + component_bytes(&team.display_name)
                + component_bytes(&team.prefix)
                + component_bytes(&team.suffix)
                + team
                    .entries
                    .iter()
                    .map(|entry| 2 + entry.len())
                    .sum::<usize>()
        }
        DisplayPacket::RemoveTeam { name } => 8 + name.len(),
        DisplayPacket::BossBar { bar, .. } => 16 + component_bytes(bar.title()),
        DisplayPacket::RemoveBossBar { .. } => 8,
        DisplayPacket::ShowBossBar { bar, .. } => 12 + component_bytes(bar.title()),
        DisplayPacket::ResetBossBar { .. } => 8,
    }
}

/// Reference display engine with per-player state, dirty-diff coalescing and byte budgeting.
///
/// The host-side sidebar owns its players' sidebar slot, so any sidebar written through this
/// surface takes precedence over the server-global [`crate::scoreboard::Scoreboard`] sidebar.
pub struct DisplayEngine {
    budget: PacketBudget,
    tick: u64,
    global_tokens: usize,
    used_bytes: usize,
    plugin_tokens: BTreeMap<String, usize>,
    plugin_active: BTreeMap<String, usize>,
    dropped_removals: u64,
    next_sidebar: u64,
    next_boss_bar: u64,
    sidebars: BTreeMap<SidebarHandle, SidebarEntry>,
    active_sidebar: BTreeMap<PlayerId, SidebarHandle>,
    teams: BTreeMap<String, TeamEntry>,
    boss_bars: BTreeMap<BossBarHandle, BossBarEntry>,
    player_bars: BTreeMap<PlayerId, BossBar>,
    rendered_sidebars: BTreeMap<PlayerId, (Component, Vec<Component>)>,
    rendered_teams: BTreeMap<String, TeamSpec>,
    rendered_boss_bars: BTreeMap<BossBarHandle, BossBar>,
    rendered_player_bars: BTreeMap<PlayerId, BossBar>,
    dirty: BTreeSet<DirtyKey>,
    last_emit_tick: BTreeMap<DirtyKey, u64>,
    packets: Vec<DisplayPacket>,
    pending_removals: VecDeque<(String, DisplayPacket)>,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for DisplayEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DisplayEngine {
    pub fn new() -> Self {
        Self::with_budget(PacketBudget::default())
    }

    pub fn with_budget(budget: PacketBudget) -> Self {
        let global_tokens = budget
            .bytes_per_second
            .saturating_mul(TICKS_PER_SECOND as usize);
        Self {
            global_tokens,
            budget,
            tick: 0,
            used_bytes: 0,
            plugin_tokens: BTreeMap::new(),
            plugin_active: BTreeMap::new(),
            dropped_removals: 0,
            next_sidebar: 1,
            next_boss_bar: 1,
            sidebars: BTreeMap::new(),
            active_sidebar: BTreeMap::new(),
            teams: BTreeMap::new(),
            boss_bars: BTreeMap::new(),
            player_bars: BTreeMap::new(),
            rendered_sidebars: BTreeMap::new(),
            rendered_teams: BTreeMap::new(),
            rendered_boss_bars: BTreeMap::new(),
            rendered_player_bars: BTreeMap::new(),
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

    pub fn packets(&self) -> &[DisplayPacket] {
        &self.packets
    }

    pub fn take_packets(&mut self) -> Vec<DisplayPacket> {
        std::mem::take(&mut self.packets)
    }

    pub fn pending_updates(&self) -> usize {
        self.dirty.len()
    }

    pub fn bytes_used_in_window(&self) -> usize {
        self.used_bytes
    }

    pub fn pending_removals_count(&self) -> usize {
        self.pending_removals.len()
    }

    pub fn dropped_removals(&self) -> u64 {
        self.dropped_removals
    }

    pub fn active_sidebar(&self, player: PlayerId) -> Option<SidebarHandle> {
        self.active_sidebar.get(&player).copied()
    }

    pub fn sidebar_title(&self, handle: SidebarHandle) -> Option<&Component> {
        self.sidebars.get(&handle).map(|entry| &entry.title)
    }

    pub fn sidebar_lines(&self, handle: SidebarHandle) -> Option<&[Component]> {
        self.sidebars
            .get(&handle)
            .map(|entry| entry.lines.as_slice())
    }

    pub fn team(&self, name: &str) -> Option<&TeamSpec> {
        self.teams.get(name).map(|entry| &entry.spec)
    }

    pub fn team_owner(&self, name: &str) -> Option<&str> {
        self.teams.get(name).map(|entry| entry.owner.as_str())
    }

    pub fn boss_bar(&self, handle: BossBarHandle) -> Option<&BossBar> {
        self.boss_bars.get(&handle).map(|entry| &entry.bar)
    }

    pub fn boss_bar_viewers(&self, handle: BossBarHandle) -> Option<&BTreeSet<PlayerId>> {
        self.boss_bars.get(&handle).map(|entry| &entry.viewers)
    }

    pub fn boss_bar_owner(&self, handle: BossBarHandle) -> Option<&str> {
        self.boss_bars
            .get(&handle)
            .map(|entry| entry.owner.as_str())
    }

    pub fn player_boss_bar(&self, player: PlayerId) -> Option<&BossBar> {
        self.player_bars.get(&player)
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

    fn ensure_owner(&self, owner: &DisplayOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn check_sidebar_lines(&self, lines: &[Component]) -> SdkResult<()> {
        if lines.len() > self.budget.max_sidebar_lines {
            return Err(SdkError::InvalidArgument(format!(
                "sidebar has {} lines; budget allows {}",
                lines.len(),
                self.budget.max_sidebar_lines
            )));
        }
        Ok(())
    }

    fn matches_rendered(&self, key: &DirtyKey) -> bool {
        match key {
            DirtyKey::Sidebar(player) => {
                let Some(handle) = self.active_sidebar.get(player) else {
                    return !self.rendered_sidebars.contains_key(player);
                };
                let Some(entry) = self.sidebars.get(handle) else {
                    return !self.rendered_sidebars.contains_key(player);
                };
                self.rendered_sidebars
                    .get(player)
                    .is_some_and(|(title, lines)| title == &entry.title && lines == &entry.lines)
            }
            DirtyKey::Team(name) => match self.teams.get(name) {
                Some(entry) => self.rendered_teams.get(name) == Some(&entry.spec),
                None => !self.rendered_teams.contains_key(name),
            },
            DirtyKey::BossBar(handle) => match self.boss_bars.get(handle) {
                Some(entry) => self.rendered_boss_bars.get(handle) == Some(&entry.bar),
                None => !self.rendered_boss_bars.contains_key(handle),
            },
            DirtyKey::Shim(player) => match self.player_bars.get(player) {
                Some(bar) => self.rendered_player_bars.get(player) == Some(bar),
                None => !self.rendered_player_bars.contains_key(player),
            },
        }
    }

    fn key_plugin(&self, key: &DirtyKey) -> String {
        match key {
            DirtyKey::Sidebar(player) => self
                .active_sidebar
                .get(player)
                .and_then(|handle| self.sidebars.get(handle))
                .map(|entry| entry.owner.clone()),
            DirtyKey::Team(name) => self.teams.get(name).map(|entry| entry.owner.clone()),
            DirtyKey::BossBar(handle) => {
                self.boss_bars.get(handle).map(|entry| entry.owner.clone())
            }
            DirtyKey::Shim(_) => Some("shim".to_owned()),
        }
        .unwrap_or_else(|| "display".to_owned())
    }

    fn packet_plugin(&self, packet: &DisplayPacket) -> String {
        match packet {
            DisplayPacket::ResetSidebar { player } => self
                .active_sidebar
                .get(player)
                .and_then(|handle| self.sidebars.get(handle))
                .map(|entry| entry.owner.clone()),
            DisplayPacket::RemoveTeam { name } => {
                self.teams.get(name).map(|entry| entry.owner.clone())
            }
            DisplayPacket::RemoveBossBar { handle } => {
                self.boss_bars.get(handle).map(|entry| entry.owner.clone())
            }
            DisplayPacket::ShowBossBar { .. } | DisplayPacket::ResetBossBar { .. } => {
                Some("shim".to_owned())
            }
            _ => None,
        }
        .unwrap_or_else(|| "display".to_owned())
    }

    fn active_plugin_count(&self, plugin: &str) -> usize {
        let total =
            self.plugin_active.len() + usize::from(!self.plugin_active.contains_key(plugin));
        total.max(1)
    }

    fn try_emit(&mut self, packet: DisplayPacket, force: bool) -> bool {
        let plugin = self.packet_plugin(&packet);
        self.try_emit_for(packet, force, &plugin)
    }

    fn try_emit_for(&mut self, packet: DisplayPacket, force: bool, plugin: &str) -> bool {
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

    fn emit_removal(&mut self, packet: DisplayPacket) {
        let plugin = self.packet_plugin(&packet);
        let size = packet_bytes(&packet);
        if !self.try_reserve_for(size, &plugin) {
            if self.pending_removals.len() >= MAX_PENDING_DISPLAY_REMOVALS {
                self.dropped_removals = self.dropped_removals.saturating_add(1);
            } else {
                self.pending_removals.push_back((plugin, packet));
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
        let packet = match key {
            DirtyKey::Sidebar(player) => {
                let Some(handle) = self.active_sidebar.get(player).copied() else {
                    return true;
                };
                let Some(entry) = self.sidebars.get(&handle) else {
                    return true;
                };
                DisplayPacket::Sidebar {
                    player: *player,
                    handle,
                    title: entry.title.clone(),
                    lines: entry.lines.clone(),
                }
            }
            DirtyKey::Team(name) => {
                let Some(entry) = self.teams.get(name) else {
                    return true;
                };
                DisplayPacket::Team {
                    team: Box::new(entry.spec.clone()),
                }
            }
            DirtyKey::BossBar(handle) => {
                let Some(entry) = self.boss_bars.get(handle) else {
                    return true;
                };
                DisplayPacket::BossBar {
                    handle: *handle,
                    bar: entry.bar.clone(),
                }
            }
            DirtyKey::Shim(player) => {
                let Some(bar) = self.player_bars.get(player) else {
                    return true;
                };
                DisplayPacket::ShowBossBar {
                    player: *player,
                    bar: bar.clone(),
                }
            }
        };
        let plugin = self.key_plugin(key);
        if !self.try_emit_for(packet, false, &plugin) {
            return false;
        }
        self.record_rendered(key);
        true
    }

    fn record_rendered(&mut self, key: &DirtyKey) {
        match key {
            DirtyKey::Sidebar(player) => {
                let Some(handle) = self.active_sidebar.get(player).copied() else {
                    self.rendered_sidebars.remove(player);
                    return;
                };
                let Some(entry) = self.sidebars.get(&handle) else {
                    self.rendered_sidebars.remove(player);
                    return;
                };
                self.rendered_sidebars
                    .insert(*player, (entry.title.clone(), entry.lines.clone()));
            }
            DirtyKey::Team(name) => {
                if let Some(entry) = self.teams.get(name) {
                    self.rendered_teams.insert(name.clone(), entry.spec.clone());
                } else {
                    self.rendered_teams.remove(name);
                }
            }
            DirtyKey::BossBar(handle) => {
                if let Some(entry) = self.boss_bars.get(handle) {
                    self.rendered_boss_bars.insert(*handle, entry.bar.clone());
                } else {
                    self.rendered_boss_bars.remove(handle);
                }
            }
            DirtyKey::Shim(player) => {
                if let Some(bar) = self.player_bars.get(player) {
                    self.rendered_player_bars.insert(*player, bar.clone());
                } else {
                    self.rendered_player_bars.remove(player);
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

    fn clear_sidebar_player(&mut self, player: PlayerId) {
        self.rendered_sidebars.remove(&player);
        let key = DirtyKey::Sidebar(player);
        self.dirty.remove(&key);
        self.last_emit_tick.remove(&key);
    }

    fn clear_team(&mut self, name: &str) {
        self.rendered_teams.remove(name);
        let key = DirtyKey::Team(name.to_owned());
        self.dirty.remove(&key);
        self.last_emit_tick.remove(&key);
    }

    fn clear_boss_bar(&mut self, handle: BossBarHandle) {
        self.rendered_boss_bars.remove(&handle);
        let key = DirtyKey::BossBar(handle);
        self.dirty.remove(&key);
        self.last_emit_tick.remove(&key);
    }

    fn clear_shim(&mut self, player: PlayerId) {
        self.rendered_player_bars.remove(&player);
        let key = DirtyKey::Shim(player);
        self.dirty.remove(&key);
        self.last_emit_tick.remove(&key);
    }

    /// Removes every display object owned by `plugin` and revokes its generation.
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let mut removed = 0;
        let sidebars: Vec<(SidebarHandle, PlayerId)> = self
            .sidebars
            .iter()
            .filter(|(_, entry)| entry.owner == plugin)
            .map(|(&handle, entry)| (handle, entry.player))
            .collect();
        for (handle, player) in sidebars {
            self.sidebars.remove(&handle);
            self.plugin_object_removed(plugin);
            if self.active_sidebar.get(&player) == Some(&handle) {
                self.active_sidebar.remove(&player);
            }
            self.clear_sidebar_player(player);
            self.try_emit(DisplayPacket::ResetSidebar { player }, true);
            removed += 1;
        }
        let teams: Vec<String> = self
            .teams
            .iter()
            .filter(|(_, entry)| entry.owner == plugin)
            .map(|(name, _)| name.clone())
            .collect();
        for name in teams {
            self.teams.remove(&name);
            self.plugin_object_removed(plugin);
            self.clear_team(&name);
            self.try_emit(DisplayPacket::RemoveTeam { name }, true);
            removed += 1;
        }
        let boss_bars: Vec<BossBarHandle> = self
            .boss_bars
            .iter()
            .filter(|(_, entry)| entry.owner == plugin)
            .map(|(&handle, _)| handle)
            .collect();
        for handle in boss_bars {
            self.boss_bars.remove(&handle);
            self.plugin_object_removed(plugin);
            self.clear_boss_bar(handle);
            self.try_emit(DisplayPacket::RemoveBossBar { handle }, true);
            removed += 1;
        }
        self.plugin_active.remove(plugin);
        self.plugin_tokens.remove(plugin);
        removed
    }

    /// Removes a player's active sidebar and shim boss bar.
    pub fn cleanup_player_direct(&mut self, player: PlayerId) -> usize {
        let mut removed = 0;
        if let Some(handle) = self.active_sidebar.remove(&player) {
            if let Some(entry) = self.sidebars.remove(&handle) {
                self.plugin_object_removed(&entry.owner);
            }
            self.clear_sidebar_player(player);
            self.try_emit(DisplayPacket::ResetSidebar { player }, true);
            removed += 1;
        }
        if self.player_bars.remove(&player).is_some() {
            self.clear_shim(player);
            self.try_emit(DisplayPacket::ResetBossBar { player }, true);
            removed += 1;
        }
        removed
    }
}

impl DisplayHost for DisplayEngine {
    fn packet_budget(&self) -> &PacketBudget {
        &self.budget
    }

    fn set_sidebar(
        &mut self,
        owner: &DisplayOwner,
        player: PlayerId,
        title: &Component,
        lines: &[Component],
    ) -> SdkResult<SidebarHandle> {
        self.ensure_owner(owner)?;
        self.check_sidebar_lines(lines)?;
        if let Some(old) = self.active_sidebar.remove(&player)
            && let Some(entry) = self.sidebars.remove(&old)
        {
            self.plugin_object_removed(&entry.owner);
        }
        let handle = SidebarHandle(self.next_sidebar);
        self.next_sidebar = self.next_sidebar.saturating_add(1);
        self.sidebars.insert(
            handle,
            SidebarEntry {
                owner: owner.plugin_name().to_owned(),
                player,
                title: title.clone(),
                lines: lines.to_vec(),
            },
        );
        self.active_sidebar.insert(player, handle);
        self.plugin_object_added(owner.plugin_name());
        self.mark_dirty(DirtyKey::Sidebar(player));
        Ok(handle)
    }

    fn update_sidebar(
        &mut self,
        owner: &DisplayOwner,
        handle: SidebarHandle,
        title: &Component,
        lines: &[Component],
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        self.check_sidebar_lines(lines)?;
        let Some(entry) = self.sidebars.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown sidebar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.sidebar.{}", handle.0),
            });
        }
        let player = entry.player;
        entry.title = title.clone();
        entry.lines = lines.to_vec();
        self.mark_dirty(DirtyKey::Sidebar(player));
        Ok(())
    }

    fn remove_sidebar(&mut self, owner: &DisplayOwner, handle: SidebarHandle) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.sidebars.get(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown sidebar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.sidebar.{}", handle.0),
            });
        }
        let player = entry.player;
        let plugin = entry.owner.clone();
        self.sidebars.remove(&handle);
        self.plugin_object_removed(&plugin);
        if self.active_sidebar.get(&player) == Some(&handle) {
            self.active_sidebar.remove(&player);
        }
        self.clear_sidebar_player(player);
        self.emit_removal(DisplayPacket::ResetSidebar { player });
        Ok(())
    }

    fn set_team(&mut self, owner: &DisplayOwner, team: TeamSpec) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        if team.name.trim().is_empty() {
            return Err(SdkError::InvalidArgument(
                "team name must not be empty".to_owned(),
            ));
        }
        if let Some(existing) = self.teams.get(&team.name) {
            if existing.owner != owner.plugin_name() {
                return Err(SdkError::PermissionDenied {
                    node: format!("display.team.{}", team.name),
                });
            }
        } else if self.teams.len() >= self.budget.max_teams {
            return Err(SdkError::InvalidArgument(format!(
                "team limit {} reached",
                self.budget.max_teams
            )));
        }
        let mut entries = team.entries.clone();
        entries.sort();
        entries.dedup();
        let mut spec = team;
        spec.entries = entries;
        let other_entries: usize = self
            .teams
            .iter()
            .filter(|(name, _)| name.as_str() != spec.name)
            .map(|(_, entry)| entry.spec.entries.len())
            .sum();
        if other_entries.saturating_add(spec.entries.len()) > self.budget.max_teams_entries {
            return Err(SdkError::InvalidArgument(format!(
                "team entries cap {} reached",
                self.budget.max_teams_entries
            )));
        }
        let name = spec.name.clone();
        let replaced = self.teams.insert(
            name.clone(),
            TeamEntry {
                owner: owner.plugin_name().to_owned(),
                spec,
            },
        );
        if replaced.is_none() {
            self.plugin_object_added(owner.plugin_name());
        }
        self.mark_dirty(DirtyKey::Team(name));
        Ok(())
    }

    fn remove_team(&mut self, owner: &DisplayOwner, name: &str) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.teams.get(name) else {
            return Err(SdkError::InvalidArgument(format!("unknown team '{name}'")));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.team.{name}"),
            });
        }
        self.teams.remove(name);
        self.plugin_object_removed(owner.plugin_name());
        self.clear_team(name);
        self.emit_removal(DisplayPacket::RemoveTeam {
            name: name.to_owned(),
        });
        Ok(())
    }

    fn create_boss_bar(&mut self, owner: &DisplayOwner, bar: &BossBar) -> SdkResult<BossBarHandle> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name();
        if self.boss_bars.len() >= MAX_BOSS_BARS_GLOBAL {
            return Err(SdkError::InvalidArgument(format!(
                "global boss bar limit {MAX_BOSS_BARS_GLOBAL} reached"
            )));
        }
        let owned = self
            .boss_bars
            .values()
            .filter(|entry| entry.owner == plugin)
            .count();
        if owned >= MAX_BOSS_BARS_PER_PLUGIN {
            return Err(SdkError::InvalidArgument(format!(
                "per-plugin boss bar limit {MAX_BOSS_BARS_PER_PLUGIN} reached"
            )));
        }
        let handle = BossBarHandle(self.next_boss_bar);
        self.next_boss_bar = self.next_boss_bar.saturating_add(1);
        self.boss_bars.insert(
            handle,
            BossBarEntry {
                owner: owner.plugin_name().to_owned(),
                bar: bar.clone(),
                viewers: BTreeSet::new(),
            },
        );
        self.plugin_object_added(owner.plugin_name());
        self.mark_dirty(DirtyKey::BossBar(handle));
        Ok(handle)
    }

    fn update_boss_bar(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        bar: &BossBar,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.boss_bars.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown boss bar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.boss_bar.{}", handle.0),
            });
        }
        entry.bar = bar.clone();
        self.mark_dirty(DirtyKey::BossBar(handle));
        Ok(())
    }

    fn remove_boss_bar(&mut self, owner: &DisplayOwner, handle: BossBarHandle) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.boss_bars.get(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown boss bar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.boss_bar.{}", handle.0),
            });
        }
        self.boss_bars.remove(&handle);
        self.plugin_object_removed(owner.plugin_name());
        self.clear_boss_bar(handle);
        self.emit_removal(DisplayPacket::RemoveBossBar { handle });
        Ok(())
    }

    fn add_viewer(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        player: PlayerId,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.boss_bars.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown boss bar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.boss_bar.{}", handle.0),
            });
        }
        entry.viewers.insert(player);
        Ok(())
    }

    fn remove_viewer(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        player: PlayerId,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.boss_bars.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown boss bar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.boss_bar.{}", handle.0),
            });
        }
        entry.viewers.remove(&player);
        Ok(())
    }

    fn set_viewers(
        &mut self,
        owner: &DisplayOwner,
        handle: BossBarHandle,
        players: &[PlayerId],
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let Some(entry) = self.boss_bars.get_mut(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown boss bar handle {}",
                handle.0
            )));
        };
        if entry.owner != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("display.boss_bar.{}", handle.0),
            });
        }
        entry.viewers = players.iter().copied().collect();
        Ok(())
    }

    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar) -> SdkResult<()> {
        if self.player_bars.get(&player) == Some(bar) {
            return Ok(());
        }
        self.player_bars.insert(player, bar.clone());
        self.mark_dirty(DirtyKey::Shim(player));
        Ok(())
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }

    fn cleanup_player(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize {
        self.cleanup_player_direct(player)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;
    use crate::feedback::{BossBarColor, BossBarStyle};

    fn player(raw: u128) -> PlayerId {
        PlayerId::new(raw)
    }

    fn text(value: &str) -> Component {
        Component::text(value)
    }

    fn bar(title: &str) -> BossBar {
        BossBar::new(text(title), BossBarColor::Red, BossBarStyle::Progress, 0.5)
            .expect("valid boss bar")
    }

    #[test]
    fn sidebar_line_cap_is_enforced() -> SdkResult<()> {
        let budget = PacketBudget {
            max_sidebar_lines: 2,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget);
        let owner = DisplayOwner::new("board");
        let lines = [text("one"), text("two"), text("three")];
        assert!(matches!(
            engine.set_sidebar(&owner, player(1), &text("title"), &lines),
            Err(SdkError::InvalidArgument(_))
        ));
        let handle = engine.set_sidebar(&owner, player(1), &text("title"), &lines[..2])?;
        assert!(matches!(
            engine.update_sidebar(&owner, handle, &text("title"), &lines),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.sidebar_lines(handle).map(|l| l.len()), Some(2));
        Ok(())
    }

    #[test]
    fn team_caps_are_enforced() -> SdkResult<()> {
        let budget = PacketBudget {
            max_teams: 2,
            max_teams_entries: 3,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget);
        let owner = DisplayOwner::new("teams");
        engine.set_team(&owner, TeamSpec::new("alpha"))?;
        let mut beta = TeamSpec::new("beta");
        beta.entries = vec!["p1".to_owned(), "p2".to_owned(), "p2".to_owned()];
        engine.set_team(&owner, beta)?;
        let mut gamma = TeamSpec::new("gamma");
        assert!(matches!(
            engine.set_team(&owner, gamma.clone()),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.remove_team(&owner, "alpha")?;
        gamma.entries = vec!["p1".to_owned(), "p2".to_owned()];
        assert!(matches!(
            engine.set_team(&owner, gamma.clone()),
            Err(SdkError::InvalidArgument(_))
        ));
        gamma.entries = vec!["p3".to_owned()];
        engine.set_team(&owner, gamma)?;
        assert_eq!(engine.team("beta").map(|t| t.entries.len()), Some(2));
        Ok(())
    }

    #[test]
    fn dirty_diff_and_per_player_coalescing() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("board");
        let target = player(1);
        let handle = engine.set_sidebar(&owner, target, &text("t"), &[text("a")])?;
        assert_eq!(engine.packets().len(), 1);
        engine.update_sidebar(&owner, handle, &text("t"), &[text("a")])?;
        assert_eq!(engine.packets().len(), 1);
        engine.flush();
        assert_eq!(engine.packets().len(), 1);
        engine.update_sidebar(&owner, handle, &text("t"), &[text("b")])?;
        engine.update_sidebar(&owner, handle, &text("t"), &[text("c")])?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.pending_updates(), 1);
        engine.tick();
        assert_eq!(engine.packets().len(), 2);
        match engine.packets().last().expect("second packet") {
            DisplayPacket::Sidebar { lines, .. } => {
                assert_eq!(lines, &vec![text("c")]);
            }
            other => panic!("expected sidebar packet, got {other:?}"),
        }
        engine.update_sidebar(&owner, handle, &text("t"), &[text("d")])?;
        engine.update_sidebar(&owner, handle, &text("t"), &[text("c")])?;
        engine.tick();
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(engine.pending_updates(), 0);
        Ok(())
    }

    #[test]
    fn coalesce_ticks_zero_emits_updates_immediately() -> SdkResult<()> {
        let budget = PacketBudget {
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget);
        let owner = DisplayOwner::new("board");
        let handle = engine.set_sidebar(&owner, player(1), &text("t"), &[text("a")])?;
        engine.update_sidebar(&owner, handle, &text("t"), &[text("b")])?;
        engine.update_sidebar(&owner, handle, &text("t"), &[text("c")])?;
        assert_eq!(engine.packets().len(), 3);
        Ok(())
    }

    #[test]
    fn bytes_per_second_cap_defers_then_refills() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 64,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget);
        let owner = DisplayOwner::new("board");
        let handle = engine.set_sidebar(&owner, player(1), &text("t"), &[text("a")])?;
        let first = engine.packets().len();
        let mut accepted = 0;
        for index in 0..20 {
            engine.update_sidebar(
                &owner,
                handle,
                &text("t"),
                &[text(&format!("line-{index:02}"))],
            )?;
            if engine.packets().len() > first + accepted {
                accepted += 1;
            }
            assert!(engine.bytes_used_in_window() <= 64);
        }
        assert!(accepted > 0);
        assert!(accepted < 20);
        assert!(engine.pending_updates() > 0);
        let before_refill = engine.packets().len();
        engine.advance_ticks(TICKS_PER_SECOND);
        assert!(engine.packets().len() > before_refill);
        assert!(engine.packets().len() > before_refill);
        assert_eq!(engine.pending_updates(), 0);
        assert!(engine.bytes_used_in_window() <= 64);
        Ok(())
    }

    #[test]
    fn plugin_disable_cleans_owned_objects_and_emits_resets() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("plugin-a");
        let other = DisplayOwner::new("plugin-b");
        let p1 = player(1);
        let p2 = player(2);
        let p3 = player(3);
        engine.set_sidebar(&owner, p1, &text("t"), &[text("a")])?;
        engine.set_sidebar(&owner, p2, &text("t"), &[text("b")])?;
        engine.set_team(&owner, TeamSpec::new("team-a"))?;
        let handle = engine.create_boss_bar(&owner, &bar("boss"))?;
        engine.set_sidebar(&other, p3, &text("other"), &[text("x")])?;
        engine.set_team(&other, TeamSpec::new("team-b"))?;
        engine.take_packets();
        let removed = engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a");
        assert_eq!(removed, 4);
        let packets = engine.take_packets();
        assert_eq!(
            packets
                .iter()
                .filter(|packet| matches!(packet, DisplayPacket::ResetSidebar { .. }))
                .count(),
            2
        );
        assert!(packets.iter().any(
            |packet| matches!(packet, DisplayPacket::RemoveTeam { name } if name == "team-a")
        ));
        assert!(packets.iter().any(
            |packet| matches!(packet, DisplayPacket::RemoveBossBar { handle: h } if *h == handle)
        ));
        assert!(engine.team("team-a").is_none());
        assert!(engine.team("team-b").is_some());
        assert!(engine.boss_bar(handle).is_none());
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-a"),
            0
        );
        assert!(matches!(
            engine.set_team(&owner, TeamSpec::new("late")),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = DisplayOwner::new("plugin-a");
        engine.set_team(&fresh, TeamSpec::new("late"))?;
        Ok(())
    }

    #[test]
    fn player_quit_cleans_sidebar_and_shim_bossbar() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("board");
        let p = player(9);
        engine.set_sidebar(&owner, p, &text("t"), &[text("line")])?;
        engine.show_boss_bar(p, &bar("shim"))?;
        engine.take_packets();
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p), 2);
        let packets = engine.take_packets();
        assert_eq!(
            packets,
            vec![
                DisplayPacket::ResetSidebar { player: p },
                DisplayPacket::ResetBossBar { player: p },
            ]
        );
        assert!(engine.active_sidebar(p).is_none());
        assert!(engine.player_boss_bar(p).is_none());
        engine.take_packets();
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p), 0);
        assert!(engine.packets().is_empty());
        Ok(())
    }

    #[test]
    fn foreign_owner_cannot_update_or_remove_objects() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("plugin-a");
        let intruder = DisplayOwner::new("plugin-b");
        let p = player(3);
        let sidebar = engine.set_sidebar(&owner, p, &text("t"), &[text("a")])?;
        let team = TeamSpec::new("shared");
        engine.set_team(&owner, team.clone())?;
        let boss = engine.create_boss_bar(&owner, &bar("boss"))?;
        assert!(matches!(
            engine.update_sidebar(&intruder, sidebar, &text("t"), &[text("b")]),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.remove_sidebar(&intruder, sidebar),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.set_team(&intruder, team),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.remove_team(&intruder, "shared"),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.update_boss_bar(&intruder, boss, &bar("stolen")),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.remove_boss_bar(&intruder, boss),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert_eq!(engine.sidebar_lines(sidebar), Some(&[text("a")][..]));
        assert_eq!(engine.team_owner("shared"), Some("plugin-a"));
        assert_eq!(engine.boss_bar(boss), Some(&bar("boss")));
        Ok(())
    }

    #[test]
    fn teams_and_bossbars_dirty_diff_and_remove() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("plugin-a");
        let mut spec = TeamSpec::new("red");
        spec.prefix = text("[R]");
        spec.suffix = text("!");
        spec.entries = vec!["alice".to_owned(), "alice".to_owned()];
        engine.set_team(&owner, spec.clone())?;
        assert_eq!(engine.packets().len(), 1);
        engine.set_team(&owner, spec.clone())?;
        assert_eq!(engine.packets().len(), 1);
        let mut changed = spec.clone();
        changed.sort_order = TeamSortOrder::Descending;
        engine.set_team(&owner, changed)?;
        engine.flush();
        assert_eq!(engine.packets().len(), 2);
        let handle = engine.create_boss_bar(&owner, &bar("one"))?;
        assert_eq!(engine.packets().len(), 3);
        engine.update_boss_bar(&owner, handle, &bar("one"))?;
        assert_eq!(engine.packets().len(), 3);
        engine.update_boss_bar(&owner, handle, &bar("two"))?;
        engine.flush();
        assert_eq!(engine.packets().len(), 4);
        engine.remove_boss_bar(&owner, handle)?;
        engine.remove_team(&owner, "red")?;
        assert_eq!(engine.packets().len(), 6);
        assert!(matches!(
            engine.remove_boss_bar(&owner, handle),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.show_boss_bar(player(1), &bar("shim"))?;
        let before = engine.packets().len();
        engine.show_boss_bar(player(1), &bar("shim"))?;
        assert_eq!(engine.packets().len(), before);
        Ok(())
    }

    #[test]
    fn removing_sidebar_falls_back_to_reset_packet() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("board");
        let p = player(4);
        let handle = engine.set_sidebar(&owner, p, &text("t"), &[text("a")])?;
        engine.update_sidebar(&owner, handle, &text("t"), &[text("b")])?;
        engine.flush();
        let before = engine.packets().len();
        engine.remove_sidebar(&owner, handle)?;
        assert_eq!(engine.packets().len(), before + 1);
        assert_eq!(
            engine.packets().last(),
            Some(&DisplayPacket::ResetSidebar { player: p })
        );
        assert!(engine.active_sidebar(p).is_none());
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p), 0);
        Ok(())
    }

    #[test]
    fn plugin_removals_respect_byte_budget_while_teardown_forces_resets() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 28,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget.clone());
        let owner = DisplayOwner::new("plugin-a");
        let p = player(1);
        let sidebar = engine.set_sidebar(&owner, p, &text("t"), &[text("a")])?;
        assert_eq!(engine.packets().len(), 1);
        let used = engine.bytes_used_in_window();
        engine.remove_sidebar(&owner, sidebar)?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.bytes_used_in_window(), used);
        assert!(matches!(
            engine.remove_sidebar(&owner, sidebar),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.advance_ticks(TICKS_PER_SECOND);
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(
            engine.packets().last(),
            Some(&DisplayPacket::ResetSidebar { player: p })
        );

        let mut engine = DisplayEngine::with_budget(budget.clone());
        let owner = DisplayOwner::new("plugin-b");
        engine.set_team(&owner, TeamSpec::new("t"))?;
        assert_eq!(engine.packets().len(), 1);
        let used = engine.bytes_used_in_window();
        engine.remove_team(&owner, "t")?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.bytes_used_in_window(), used);
        engine.advance_ticks(TICKS_PER_SECOND);
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(
            engine.packets().last(),
            Some(&DisplayPacket::RemoveTeam {
                name: "t".to_owned()
            })
        );

        let boss_budget = PacketBudget {
            bytes_per_second: 24,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(boss_budget);
        let owner = DisplayOwner::new("plugin-c");
        let handle = engine.create_boss_bar(&owner, &bar("b"))?;
        assert_eq!(engine.packets().len(), 1);
        let used = engine.bytes_used_in_window();
        engine.remove_boss_bar(&owner, handle)?;
        assert_eq!(engine.packets().len(), 1);
        assert_eq!(engine.bytes_used_in_window(), used);
        engine.advance_ticks(TICKS_PER_SECOND);
        assert_eq!(engine.packets().len(), 2);
        assert_eq!(
            engine.packets().last(),
            Some(&DisplayPacket::RemoveBossBar { handle })
        );

        let zero = PacketBudget {
            bytes_per_second: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(zero.clone());
        let owner = DisplayOwner::new("plugin-d");
        let p = player(2);
        engine.set_sidebar(&owner, p, &text("t"), &[text("a")])?;
        engine.set_team(&owner, TeamSpec::new("team-d"))?;
        let handle = engine.create_boss_bar(&owner, &bar("boss"))?;
        engine.take_packets();
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-d"),
            3
        );
        assert_eq!(engine.take_packets().len(), 3);
        assert!(engine.boss_bar(handle).is_none());

        let mut engine = DisplayEngine::with_budget(zero);
        let owner = DisplayOwner::new("plugin-e");
        engine.set_sidebar(&owner, p, &text("t"), &[text("a")])?;
        engine.show_boss_bar(p, &bar("shim"))?;
        engine.take_packets();
        assert_eq!(engine.cleanup_player(&HostTeardownToken::new(), p), 2);
        assert_eq!(engine.take_packets().len(), 2);
        Ok(())
    }

    #[test]
    fn per_plugin_buckets_prevent_cross_plugin_starvation() -> SdkResult<()> {
        let budget = PacketBudget {
            bytes_per_second: 256,
            coalesce_ticks: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(budget);
        let noisy = DisplayOwner::new("noisy");
        let quiet = DisplayOwner::new("quiet");
        let quiet_player = player(2);
        let quiet_handle = engine.set_sidebar(&quiet, quiet_player, &text("t"), &[text("q")])?;
        engine.take_packets();
        let noisy_handle = engine.set_sidebar(&noisy, player(1), &text("t"), &[text("a")])?;
        for index in 0..100 {
            engine.update_sidebar(
                &noisy,
                noisy_handle,
                &text("t"),
                &[text(&format!("noise-{index:03}"))],
            )?;
        }
        engine.take_packets();
        engine.update_sidebar(&quiet, quiet_handle, &text("t"), &[text("updated")])?;
        assert!(engine.packets().iter().any(
            |packet| matches!(packet, DisplayPacket::Sidebar { player, .. } if *player == quiet_player)
        ));
        Ok(())
    }

    #[test]
    fn pending_display_removals_are_capped_and_counted() -> SdkResult<()> {
        let zero = PacketBudget {
            bytes_per_second: 0,
            ..PacketBudget::default()
        };
        let mut engine = DisplayEngine::with_budget(zero);
        let owner = DisplayOwner::new("remover");
        for index in 0..MAX_PENDING_DISPLAY_REMOVALS + 5 {
            let name = format!("t{index:x}");
            engine.set_team(&owner, TeamSpec::new(&name))?;
            engine.remove_team(&owner, &name)?;
        }
        assert_eq!(
            engine.pending_removals_count(),
            MAX_PENDING_DISPLAY_REMOVALS
        );
        assert_eq!(engine.dropped_removals(), 5);
        Ok(())
    }
    #[test]
    fn active_plugin_count_tracks_objects_without_scanning() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let owner = DisplayOwner::new("plugin-a");
        assert_eq!(engine.active_plugin_count("plugin-a"), 1);
        assert_eq!(engine.active_plugin_count("plugin-b"), 1);
        let sidebar = engine.set_sidebar(&owner, player(1), &text("t"), &[text("a")])?;
        let bar_handle = engine.create_boss_bar(&owner, &bar("b"))?;
        engine.set_team(&owner, TeamSpec::new("t"))?;
        assert_eq!(engine.active_plugin_count("plugin-a"), 1);
        let other = DisplayOwner::new("plugin-b");
        engine.set_team(&other, TeamSpec::new("t2"))?;
        assert_eq!(engine.active_plugin_count("plugin-a"), 2);
        assert_eq!(engine.active_plugin_count("plugin-c"), 3);
        engine.remove_sidebar(&owner, sidebar)?;
        engine.remove_boss_bar(&owner, bar_handle)?;
        engine.remove_team(&owner, "t")?;
        assert_eq!(engine.active_plugin_count("plugin-a"), 2);
        engine.remove_team(&other, "t2")?;
        assert_eq!(engine.active_plugin_count("plugin-a"), 1);
        Ok(())
    }

    #[test]
    fn boss_bar_quotas_are_enforced_per_plugin_and_globally() -> SdkResult<()> {
        let mut engine = DisplayEngine::new();
        let first = DisplayOwner::new("plugin-a");
        for _ in 0..MAX_BOSS_BARS_PER_PLUGIN {
            engine.create_boss_bar(&first, &bar("b"))?;
        }
        assert!(matches!(
            engine.create_boss_bar(&first, &bar("b")),
            Err(SdkError::InvalidArgument(_))
        ));
        let second = DisplayOwner::new("plugin-b");
        engine.create_boss_bar(&second, &bar("b"))?;

        let mut full = DisplayEngine::new();
        let names = [
            "p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9", "p10", "p11", "p12", "p13",
            "p14", "p15",
        ];
        for name in names {
            let owner = DisplayOwner::new(name);
            for _ in 0..MAX_BOSS_BARS_PER_PLUGIN {
                full.create_boss_bar(&owner, &bar("b"))?;
            }
        }
        let overflow = DisplayOwner::new("overflow");
        assert!(matches!(
            full.create_boss_bar(&overflow, &bar("b")),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }
}
