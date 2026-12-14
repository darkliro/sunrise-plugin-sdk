//! Host-rendered per-player display surface and packet budget.

use crate::component::{Component, NamedColor};
use crate::error::SdkResult;
use crate::feedback::BossBar;
use crate::identity::PlayerId;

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

    /// BossBar shim used by [`crate::feedback::FeedbackSink::show_boss_bar`] when a host owns a
    /// display surface; takes precedence over the server-global scoreboard.
    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar) -> SdkResult<()>;

    fn cleanup_plugin(&mut self, plugin: &str) -> usize;

    fn cleanup_player(&mut self, player: PlayerId) -> usize;
}
