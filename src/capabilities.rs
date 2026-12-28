//! Optional host capabilities, reached through typed seams.
//!
//! A capability is a trait a host *may* implement. A plugin discovers it through a typed
//! accessor on [`ServerContext`], never through a string:
//!
//! ```ignore
//! fn batch_host(&mut self) -> Option<&mut dyn BatchHost>;
//! ```
//!
//! The accessor has no default body by design. A default `-> None` would let a host inherit "this
//! host has no such capability" without ever considering it, which is how a shipped contract goes
//! dead while still compiling. Every host must answer: `Some(host)` when it can, `None` when it
//! cannot. The compiler enforces the answer; the value stays a declaration.
//!
//! # Which test pins which invariant
//!
//! | Invariant | Pinned by |
//! | --- | --- |
//! | A host that omits `batch_host` does not compile | `compile_fail,E0046` doctest on [`ServerContext::batch_host`], which stubs the whole host surface *except* the accessor |
//! | An accessor with a default `-> None` would be rejected | the same doctest: the day the accessor gains a default body the stub compiles, the expected `E0046` disappears, and the doctest fails |
//! | The capability traits stay usable behind `dyn` | the `const _` assertion at the bottom of this module: `dyn BatchHost`, and `dyn BatchHandle: Send + Sync + 'static` |
//! | [`capabilities`] is derived, never declared | `capabilities_view_follows_the_accessor` test: the view flips only when the host's accessor flips |
//! | An invalid region is refused, never normalised | `batch_region_rejects_inverted_corners` test |
//! | Overlapping regions are refused, never ordered | `BatchRegion::overlaps` tests (inclusive bounds, world-scoped) plus the [`BatchHost`] contract |
//!
//! # Core capabilities vs additive 8.x capabilities
//!
//! Core 8.0 capabilities have required [`ServerContext`] accessors with no default body, so every
//! host implementation outside this crate must answer explicitly; adding one is a major change.
//! Additive `8.x` optional capabilities instead use default `-> None` accessors plus a probe in
//! [`capabilities`], preserving the 8.0 stability guarantee: an existing 8.0 host never breaks
//! when a new optional capability lands.
//!
//! # Adding a capability (the shape the others follow)
//!
//! 1. A trait with required methods only: no defaults, no `-> false` or `-> None` helpers.
//! 2. An owner token (see [`BatchOwner`]) minted by
//!    [`PluginContext`](crate::manager::PluginContext), never constructible outside the crate, so
//!    a plugin cannot act on another plugin's behalf. It is owned and `'static`, so a command
//!    handler or a scheduled run can store it and use it later.
//! 3. A required `ServerContext` accessor `fn x_host(&mut self) -> Option<&mut dyn XHost>` with no
//!    default, plus an explicit implementation on every host (`None` is a declaration, not a
//!    default).
//! 4. A probe in [`capabilities`] so the diagnostics view cannot drift from the seam.
//!
//! # Diagnostics are not the mechanism
//!
//! [`capabilities`] exists for logs and operator tooling. It is derived by probing the typed
//! accessors and must never gate behaviour: call the accessor instead. There is no hand-written
//! list to edit, so a host cannot advertise a capability it does not implement.

use std::time::Duration;

use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::server::ServerContext;
use crate::spatial::BlockPos;
use crate::world::BlockState;
use crate::world_services::BoundingBox;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged batch token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::capabilities::BatchOwner;
    /// let _ = BatchOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::capabilities::BatchOwner;
    /// let _ = BatchOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: BatchOwner) {}
    /// ```
    BatchOwner
);

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged advancement token; only [`PluginContext`](crate::manager::PluginContext) mints one.
    AdvancementOwner
);

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged loot token; only [`PluginContext`](crate::manager::PluginContext) mints one.
    LootOwner
);

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged enchantment token; only [`PluginContext`](crate::manager::PluginContext) mints one.
    EnchantmentOwner
);

/// Host-only token that gates plugin teardown methods on the capability traits.
///
/// Only crate-internal host teardown code constructs one, so external plugins cannot call any
/// teardown method through the shared `ServerContext`.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::capabilities::HostTeardownToken;
/// let _ = HostTeardownToken::new();
/// ```
///
/// ```compile_fail
/// use sunrise_plugin_sdk::capabilities::HostTeardownToken;
/// let _ = HostTeardownToken { _private: () };
/// ```
pub struct HostTeardownToken {
    _private: (),
}

impl HostTeardownToken {
    pub(crate) fn new() -> Self {
        Self { _private: () }
    }
}

/// The block extent one batch may touch, in one world.
///
/// Bounds are inclusive. [`new`](BatchRegion::new) refuses inverted corners instead of normalising them,
/// so a request that names its box backwards fails loudly rather than silently covering a
/// different volume. The region is part of a batch's ownership: a host refuses a second batch
/// whose region [`overlaps`](BatchRegion::overlaps) a live one instead of silently ordering them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchRegion {
    world: WorldId,
    bounds: BoundingBox,
}

impl BatchRegion {
    /// The inclusive region from `min` to `max`.
    ///
    /// Fails with `SdkError::InvalidArgument` when a coordinate of `min` exceeds the matching one
    /// of `max`.
    pub fn new(world: WorldId, min: BlockPos, max: BlockPos) -> SdkResult<Self> {
        if min.x > max.x || min.y > max.y || min.z > max.z {
            return Err(SdkError::InvalidArgument(format!(
                "batch region corners must be ordered: {min:?} is not before {max:?}"
            )));
        }
        Ok(Self {
            world,
            bounds: BoundingBox::new(min, max),
        })
    }

    pub fn world(&self) -> &WorldId {
        &self.world
    }

    pub fn bounds(&self) -> &BoundingBox {
        &self.bounds
    }

    pub fn contains(&self, pos: BlockPos) -> bool {
        self.bounds.contains(pos)
    }

    /// Both regions touch the same world and share at least one block. Regions in different
    /// worlds never overlap.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.world == other.world && self.bounds.intersects(&other.bounds)
    }
}

/// Per-batch switches fixed when the batch opens.
///
/// `#[non_exhaustive]`, so outside this crate start from [`Default`] and set the switches you
/// need; a switch added later stays source-compatible.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct BatchOptions {
    /// Refuse a staged position that holds a block entity unless this is set. Default `false`.
    pub replace_block_entities: bool,
    /// Distinct positions this batch may stage; `None` keeps the host default.
    pub max_entries: Option<usize>,
    /// Emit the per-block event stream so a protection plugin can veto individual writes.
    ///
    /// `false` (the default) emits one batch event: a protection plugin can veto the batch
    /// wholesale but cannot name a single block. `true` is the expensive path - one event per
    /// staged block, the storm this capability exists to avoid - and is therefore opt-in.
    pub per_block_veto: bool,
}

/// One open, staged batch handed out by [`BatchHost::open_batch`].
///
/// The handle is owned and `Send + Sync + 'static`, so it may outlive the host borrow and span
/// ticks. [`set_block`](Self::set_block) never reaches the world; only
/// [`BatchHost::flush_batch`] applies the staged writes.
///
/// A concrete handle releases its region lease when dropped, so an abandoned batch never blocks
/// the region forever: a flush consumes the handle, and dropping one without flushing is a no-op
/// on the world.
pub trait BatchHandle: Send + Sync + 'static {
    /// Region this batch was leased for; staging outside it is an `SdkError::InvalidArgument`.
    fn region(&self) -> &BatchRegion;

    /// Number of staged writes (distinct positions).
    fn len(&self) -> usize;

    /// Whether nothing is staged.
    fn is_empty(&self) -> bool;

    /// Stages one write without touching the world. Later writes to the same position win.
    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()>;

    /// Hands the staged writes to the host, in staging order, for the atomic flush.
    ///
    /// Host plumbing: plugins flush through [`BatchHost::flush_batch`].
    fn take_blocks(self: Box<Self>) -> Vec<(BlockPos, BlockState)>;
}

/// Outcome of one committed batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchReport {
    /// Writes applied to the world.
    pub applied: usize,
    /// Staged writes whose new state already matched the world.
    pub unchanged: usize,
    /// Staged writes that replaced a block entity.
    pub block_entities_replaced: usize,
    /// Wall time spent inside the flush; the operator budget is measured off this.
    pub elapsed: Duration,
}

/// Hosts that can apply many block writes as one atomic batch.
///
/// The contract a host signs up to when it implements this trait:
///
/// 1. **Staged, then committed.** [`BatchHandle::set_block`] never touches the world;
///    [`flush_batch`](Self::flush_batch) applies every staged write or none of them.
/// 2. **Panic-safe flush.** A panic during the flush leaves the world exactly as it was before the
///    flush started; a partially applied batch is a contract violation.
/// 3. **One pre-commit event, per-block veto on request.** A flush dispatches one batch event
///    before any write, not one per block, unless [`BatchOptions::per_block_veto`] asks for the
///    per-block stream. A veto - whole-batch or per-block - aborts the flush with zero writes.
/// 4. **Overlapping batches are refused.** Opening a region that
///    [`overlaps`](BatchRegion::overlaps) a live batch fails with `SdkError::InvalidArgument`;
///    overlapping batches are never silently ordered.
/// 5. **Ownership is token plus region.** The owned, `'static` token and the region are recorded
///    when the batch opens; [`flush_batch`](Self::flush_batch) takes the same token by reference
///    (so a stored token opens the next batch) and refuses a different owner with
///    `SdkError::PermissionDenied`, and [`revoke_batches`](Self::revoke_batches) releases
///    everything one owner holds.
pub trait BatchHost {
    /// Opens a staged batch over `region` for `owner`; nothing is written yet.
    ///
    /// Takes `owner` by reference, so the caller keeps the token for the next batch. Fails with
    /// `SdkError::InvalidArgument` when `region` is invalid or overlaps a live batch, and with
    /// `SdkError::Unsupported` when the host cannot honour the contract right now.
    fn open_batch(
        &mut self,
        owner: &BatchOwner,
        region: BatchRegion,
        options: BatchOptions,
    ) -> SdkResult<Box<dyn BatchHandle>>;

    /// Atomically applies the staged writes and returns what happened.
    ///
    /// All or nothing: on `Err` or a panic the world keeps its pre-flush state. `elapsed` in the
    /// report covers this call. A handle that this host did not mint, or whose batch was revoked,
    /// fails. Takes `owner` by reference so a stored token can flush more than once.
    fn flush_batch(
        &mut self,
        owner: &BatchOwner,
        batch: Box<dyn BatchHandle>,
    ) -> SdkResult<BatchReport>;

    /// Releases every batch `owner` has open, marks their handles stale, and returns how many were
    /// revoked.
    ///
    /// This is the host-side bulk path on plugin teardown, mirroring
    /// [`PluginHost::cancel_plugin_tasks`](crate::server::PluginHost::cancel_plugin_tasks). A later
    /// flush of a revoked handle fails; the world is untouched.
    fn revoke_batches(&mut self, owner: &BatchOwner) -> usize;

    /// Host-side teardown: releases every batch held by any generation of `plugin`, marks their
    /// handles stale, and returns how many were revoked.
    fn revoke_plugin_batches(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

/// Names of the optional capabilities `host` answers, derived by probing the typed accessors.
///
/// Diagnostics only: logs, startup banners, operator tooling. Never use it to decide whether an
/// operation is possible - call the accessor ([`ServerContext::batch_host`]). The view cannot be
/// declared by hand, so it cannot advertise a capability the host does not implement, and it must
/// never become a feature gate that diverges from the seam.
pub fn capabilities(host: &mut dyn ServerContext) -> Vec<&'static str> {
    let mut names = Vec::new();
    if host.actor_provenance_host().is_some() {
        names.push("actor_provenance");
    }
    if host.admin_console_host().is_some() {
        names.push("admin_console");
    }
    if host.advancement_host().is_some() {
        names.push("advancement");
    }
    if host.audit_sink().is_some() {
        names.push("audit_sink");
    }
    if host.batch_host().is_some() {
        names.push("batch");
    }
    if host.chat_delivery_host().is_some() {
        names.push("chat_delivery");
    }
    if host.chunk_world_host().is_some() {
        names.push("chunk_world");
    }
    if host.custom_entity_host().is_some() {
        names.push("custom_entity");
    }
    if host.display_host().is_some() {
        names.push("display");
    }
    if host.effect_host().is_some() {
        names.push("effect");
    }
    if host.enchantment_host().is_some() {
        names.push("enchantment");
    }
    if host.escrow_host().is_some() {
        names.push("escrow");
    }
    if host.fault_governor().is_some() {
        names.push("fault_governor");
    }
    if host.hologram_host().is_some() {
        names.push("hologram");
    }
    if host.inventory_tx_host().is_some() {
        names.push("inventory_tx");
    }
    if host.loot_host().is_some() {
        names.push("loot");
    }
    if host.network_host().is_some() {
        names.push("network");
    }
    if host.player_profile_host().is_some() {
        names.push("player_profile");
    }
    if host.registry_lookup().is_some() {
        names.push("registry_lookup");
    }
    if host.server_metrics_host().is_some() {
        names.push("server_metrics");
    }
    if host.world_lifecycle_host().is_some() {
        names.push("world_lifecycle");
    }
    if host.world_snapshot_host().is_some() {
        names.push("world_snapshot");
    }
    names
}

// Compile-time pin in the `assert_send_sync` style: the capability seam is usable behind `dyn`,
// and the owned batch handle crosses ticks and threads the way `EventBus` does.
const _: fn() = || {
    fn assert_send_sync<T: ?Sized + Send + Sync>() {}
    assert_send_sync::<dyn BatchHandle>();

    // The token is owned and `'static`: a command handler or a scheduled run stores it after the
    // context that minted it is gone.
    fn assert_owned<T: Clone + Send + Sync + 'static>() {}
    assert_owned::<BatchOwner>();
    assert_owned::<AdvancementOwner>();
    assert_owned::<LootOwner>();
    assert_owned::<EnchantmentOwner>();

    #[allow(clippy::too_many_arguments)]
    fn object_safe(
        _actor_provenance: Option<&mut dyn crate::provenance::ActorProvenanceHost>,
        _admin_console: Option<&mut dyn crate::admin_panel::AdminConsoleHost>,
        _advancement: Option<&mut dyn crate::advancement::AdvancementHost>,
        _audit_sink: Option<&mut dyn crate::ops::AuditSink>,
        _batch: Option<&mut dyn BatchHost>,
        _chat_delivery: Option<&mut dyn crate::chat::ChatDeliveryHost>,
        _enchantment: Option<&mut dyn crate::enchantment::EnchantmentHost>,
        _escrow: Option<&mut dyn crate::escrow::EscrowHost>,
        _fault_governor: Option<&mut dyn crate::ops::FaultGovernor>,
        _loot: Option<&mut dyn crate::loot::LootHost>,
        _player_profile: Option<&mut dyn crate::profile::PlayerProfileHost>,
        _registry_lookup: Option<&mut dyn crate::tags::RegistryLookup>,
        _server_metrics: Option<&mut dyn crate::server_metrics::ServerMetricsHost>,
        _world_lifecycle: Option<&mut dyn crate::world_snapshot::WorldLifecycleHost>,
        _world_snapshot: Option<&mut dyn crate::world_snapshot::WorldSnapshotHost>,
    ) {
    }
    let _ = object_safe;
};

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::admin::{BanList, OperatorList, Whitelist};
    use crate::command::{CommandHandler, CommandOwner, CommandSpec, TabCompleter};
    use crate::component::Component;
    use crate::config::ConfigStore;
    use crate::error::{SdkError, SdkResult};
    use crate::event::EventBus;
    use crate::feedback::FeedbackSink;
    use crate::folia::{
        AsyncScheduler, EntityScheduler, FoliaSchedulerHandle, GlobalRegionScheduler,
        RegionScheduler,
    };
    use crate::identity::{PlayerId, PlayerRef, WorldId};
    use crate::lifecycle::PluginLogger;
    use crate::live_host::LiveServerHost;
    use crate::permission::PermissionProvider;
    use crate::player::{OfflinePlayer, Player};
    use crate::plugin::ServiceRegistry;
    use crate::recipe::RecipeRegistry;
    use crate::scoreboard::Scoreboard;
    use crate::server::{DynScheduler, ServerContext};
    use crate::spatial::BlockPos;
    use crate::world::{BlockState, World};

    use super::{
        AdvancementOwner, BatchHandle, BatchHost, BatchOptions, BatchOwner, BatchRegion,
        BatchReport, EnchantmentOwner, HostTeardownToken, LootOwner, capabilities,
    };

    /// A host that answers `batch_host` from a field, so the diagnostics view can be flipped.
    struct TestHost {
        batch: Option<TestBatchHost>,
        seams: bool,
        dummy: SeamDummy,
    }

    struct SeamDummy;

    impl crate::chunk_world::ChunkWorldHost for SeamDummy {
        fn create_world(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: &WorldId,
            _: crate::chunk_world::WorldCreateOptions,
        ) -> SdkResult<crate::world::WorldUuid> {
            unimplemented!()
        }
        fn load_world(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: &WorldId,
        ) -> SdkResult<crate::world::WorldUuid> {
            unimplemented!()
        }
        fn unload_world(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: &WorldId,
        ) -> SdkResult<bool> {
            unimplemented!()
        }
        fn delete_world(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: &WorldId,
        ) -> SdkResult<bool> {
            unimplemented!()
        }
        fn world_uuid(&self, _: &WorldId) -> Option<crate::world::WorldUuid> {
            unimplemented!()
        }
        fn world_id_by_uuid(&self, _: &crate::world::WorldUuid) -> Option<WorldId> {
            unimplemented!()
        }
        fn with_world_by_uuid(
            &mut self,
            _: &crate::world::WorldUuid,
            _: &mut dyn FnMut(&mut dyn World),
        ) -> bool {
            unimplemented!()
        }
        fn add_chunk_ticket(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: &WorldId,
            _: crate::spatial::ChunkPos,
        ) -> SdkResult<crate::chunk_world::ChunkTicketId> {
            unimplemented!()
        }
        fn remove_chunk_ticket(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: crate::chunk_world::ChunkTicketId,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn ticket_count(&self, _: &crate::chunk_world::ChunkTicketOwner) -> usize {
            0
        }
        fn is_chunk_generated(&self, _: &WorldId, _: crate::spatial::ChunkPos) -> bool {
            false
        }
        fn loaded_chunks(&self, _: &WorldId) -> Vec<crate::spatial::ChunkPos> {
            Vec::new()
        }
        fn start_pregen(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: crate::chunk_world::PregenRequest,
        ) -> SdkResult<crate::chunk_world::PregenJobId> {
            unimplemented!()
        }
        fn cancel_pregen(
            &mut self,
            _: &crate::chunk_world::ChunkTicketOwner,
            _: crate::chunk_world::PregenJobId,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn pregen_status(
            &self,
            _: crate::chunk_world::PregenJobId,
        ) -> Option<crate::chunk_world::PregenStatus> {
            None
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::display::DisplayHost for SeamDummy {
        fn packet_budget(&self) -> &crate::display::PacketBudget {
            unimplemented!()
        }
        fn set_sidebar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: PlayerId,
            _: &Component,
            _: &[Component],
        ) -> SdkResult<crate::display::SidebarHandle> {
            unimplemented!()
        }
        fn update_sidebar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: crate::display::SidebarHandle,
            _: &Component,
            _: &[Component],
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn remove_sidebar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: crate::display::SidebarHandle,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn set_team(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: crate::display::TeamSpec,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn remove_team(&mut self, _: &crate::display::DisplayOwner, _: &str) -> SdkResult<()> {
            unimplemented!()
        }
        fn create_boss_bar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: &crate::feedback::BossBar,
        ) -> SdkResult<crate::display::BossBarHandle> {
            unimplemented!()
        }
        fn update_boss_bar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: crate::display::BossBarHandle,
            _: &crate::feedback::BossBar,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn remove_boss_bar(
            &mut self,
            _: &crate::display::DisplayOwner,
            _: crate::display::BossBarHandle,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn show_boss_bar(&mut self, _: PlayerId, _: &crate::feedback::BossBar) -> SdkResult<()> {
            unimplemented!()
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
        fn cleanup_player(&mut self, _: &HostTeardownToken, _: PlayerId) -> usize {
            0
        }
    }

    impl crate::hologram::HologramHost for SeamDummy {
        fn packet_budget(&self) -> &crate::display::PacketBudget {
            unimplemented!()
        }
        fn spawn_text_display(
            &mut self,
            _: &crate::hologram::HologramOwner,
            _: &WorldId,
            _: &crate::spatial::Location,
            _: &[Component],
        ) -> SdkResult<crate::hologram::TextDisplayHandle> {
            unimplemented!()
        }
        fn update_text_display(
            &mut self,
            _: &crate::hologram::HologramOwner,
            _: crate::hologram::TextDisplayHandle,
            _: &[Component],
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn remove_text_display(
            &mut self,
            _: &crate::hologram::HologramOwner,
            _: crate::hologram::TextDisplayHandle,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
        fn cleanup_player(&mut self, _: &HostTeardownToken, _: PlayerId) -> usize {
            0
        }
        fn cleanup_chunk(
            &mut self,
            _: &HostTeardownToken,
            _: &WorldId,
            _: crate::spatial::ChunkPos,
        ) -> usize {
            0
        }
    }

    impl crate::effect::EffectHost for SeamDummy {
        fn packet_budget(&self) -> &crate::display::PacketBudget {
            unimplemented!()
        }
        fn spawn_particle(
            &mut self,
            _: &crate::effect::EffectOwner,
            _: &crate::spatial::Location,
            _: &crate::feedback::Particle,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn play_sound(
            &mut self,
            _: &crate::effect::EffectOwner,
            _: PlayerId,
            _: &crate::feedback::Sound,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::custom_entity::CustomEntityHost for SeamDummy {
        fn spawn_nbt_entity(
            &mut self,
            _: &crate::custom_entity::CustomEntityOwner,
            _: &WorldId,
            _: &crate::spatial::Location,
            _: &crate::nbt::NbtCompound,
        ) -> SdkResult<crate::custom_entity::CustomEntityHandle> {
            unimplemented!()
        }
        fn remove_nbt_entity(
            &mut self,
            _: &crate::custom_entity::CustomEntityOwner,
            _: crate::custom_entity::CustomEntityHandle,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn custom_entity_count(&self, _: &crate::custom_entity::CustomEntityOwner) -> usize {
            0
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::advancement::AdvancementHost for SeamDummy {
        fn award_advancement(
            &mut self,
            _: &AdvancementOwner,
            _: crate::advancement::AdvancementRequest,
        ) -> SdkResult<crate::advancement::AdvancementHandle> {
            unimplemented!()
        }
        fn revoke_advancement(
            &mut self,
            _: &AdvancementOwner,
            _: crate::advancement::AdvancementHandle,
        ) -> SdkResult<bool> {
            unimplemented!()
        }
        fn advancement_progress(
            &self,
            _: &AdvancementOwner,
            _: PlayerId,
            _: &crate::pdc::NamespacedKey,
        ) -> Option<crate::progression::AdvancementProgress> {
            None
        }
        fn advancement_count(&self, _: &AdvancementOwner) -> usize {
            0
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::loot::LootHost for SeamDummy {
        fn generate_loot(
            &mut self,
            _: &LootOwner,
            _: crate::loot::LootRequest,
        ) -> SdkResult<crate::loot::LootHandle> {
            unimplemented!()
        }
        fn take_loot(
            &mut self,
            _: &LootOwner,
            _: crate::loot::LootHandle,
        ) -> SdkResult<Vec<crate::item::ItemStack>> {
            unimplemented!()
        }
        fn pending_loot_count(&self, _: &LootOwner) -> usize {
            0
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::enchantment::EnchantmentHost for SeamDummy {
        fn apply_enchantment(
            &mut self,
            _: &EnchantmentOwner,
            _: crate::enchantment::EnchantmentRequest,
        ) -> SdkResult<crate::enchantment::EnchantmentHandle> {
            unimplemented!()
        }
        fn remove_enchantment(
            &mut self,
            _: &EnchantmentOwner,
            _: crate::enchantment::EnchantmentHandle,
        ) -> SdkResult<bool> {
            unimplemented!()
        }
        fn enchanted_item(
            &self,
            _: &EnchantmentOwner,
            _: crate::enchantment::EnchantmentHandle,
        ) -> Option<crate::item::ItemStack> {
            None
        }
        fn enchantment_count(&self, _: &EnchantmentOwner) -> usize {
            0
        }
        fn cleanup_plugin(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    impl crate::inventory_tx::InventoryTxHost for SeamDummy {
        fn begin_transaction(
            &mut self,
            _: &crate::inventory_tx::InventoryTxOwner,
        ) -> Result<Box<dyn crate::inventory_tx::InventoryTx>, crate::inventory_tx::TxError>
        {
            unimplemented!()
        }
        fn transaction_count(&self, _: &crate::inventory_tx::InventoryTxOwner) -> usize {
            0
        }
        fn abort_plugin_transactions(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
        fn on_player_disconnect(&mut self, _: &HostTeardownToken, _: PlayerId) -> usize {
            0
        }
    }

    impl crate::network::NetworkHost for SeamDummy {
        fn register_channel(&mut self, _: &crate::network::NetworkOwner, _: &str) -> SdkResult<()> {
            unimplemented!()
        }
        fn unregister_channel(
            &mut self,
            _: &crate::network::NetworkOwner,
            _: &str,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn send_plugin_message(
            &mut self,
            _: &crate::network::NetworkOwner,
            _: PlayerId,
            _: &str,
            _: &[u8],
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn transfer_player(
            &mut self,
            _: &crate::network::NetworkOwner,
            _: PlayerId,
            _: &str,
        ) -> SdkResult<()> {
            unimplemented!()
        }
        fn unregister_plugin_channels(&mut self, _: &HostTeardownToken, _: &str) -> usize {
            0
        }
    }

    struct TestBatchHost;

    impl BatchHost for TestBatchHost {
        fn open_batch(
            &mut self,
            _owner: &BatchOwner,
            _region: BatchRegion,
            _options: BatchOptions,
        ) -> SdkResult<Box<dyn BatchHandle>> {
            unimplemented!()
        }

        fn flush_batch(
            &mut self,
            _owner: &BatchOwner,
            _batch: Box<dyn BatchHandle>,
        ) -> SdkResult<BatchReport> {
            unimplemented!()
        }

        fn revoke_batches(&mut self, _owner: &BatchOwner) -> usize {
            unimplemented!()
        }

        fn revoke_plugin_batches(&mut self, _token: &HostTeardownToken, _plugin: &str) -> usize {
            unimplemented!()
        }
    }

    impl ServerContext for TestHost {
        fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
            self.batch.as_mut().map(|host| host as &mut dyn BatchHost)
        }

        fn chunk_world_host(&mut self) -> Option<&mut dyn crate::chunk_world::ChunkWorldHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn display_host(&mut self) -> Option<&mut dyn crate::display::DisplayHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn inventory_tx_host(&mut self) -> Option<&mut dyn crate::inventory_tx::InventoryTxHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn network_host(&mut self) -> Option<&mut dyn crate::network::NetworkHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn custom_entity_host(
            &mut self,
        ) -> Option<&mut dyn crate::custom_entity::CustomEntityHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn effect_host(&mut self) -> Option<&mut dyn crate::effect::EffectHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn hologram_host(&mut self) -> Option<&mut dyn crate::hologram::HologramHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn advancement_host(&mut self) -> Option<&mut dyn crate::advancement::AdvancementHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn loot_host(&mut self) -> Option<&mut dyn crate::loot::LootHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn enchantment_host(&mut self) -> Option<&mut dyn crate::enchantment::EnchantmentHost> {
            self.seams.then_some(&mut self.dummy)
        }

        fn player_by_entity(&self, _id: crate::entity::EntityId) -> Option<PlayerId> {
            None
        }

        fn is_primary_thread(&self) -> bool {
            true
        }

        fn tick_phase(&self) -> crate::server::TickPhase {
            crate::server::TickPhase::Idle
        }

        fn with_world(&mut self, _id: &WorldId, _f: &mut dyn FnMut(&mut dyn World)) -> bool {
            unimplemented!()
        }

        fn world_ids(&self) -> Vec<WorldId> {
            unimplemented!()
        }

        fn online_players(&self) -> Vec<PlayerRef> {
            unimplemented!()
        }

        fn with_player(&mut self, _id: PlayerId, _f: &mut dyn FnMut(&mut dyn Player)) -> bool {
            unimplemented!()
        }

        fn player_by_name(&self, _name: &str) -> Option<PlayerId> {
            unimplemented!()
        }

        fn online_player_ids(&self) -> Vec<PlayerId> {
            unimplemented!()
        }

        fn offline_player(&self, _id: PlayerId) -> Option<&dyn OfflinePlayer> {
            unimplemented!()
        }

        fn offline_player_by_name(&self, _name: &str) -> Option<&dyn OfflinePlayer> {
            unimplemented!()
        }

        fn broadcast(&mut self, _msg: &Component) {
            unimplemented!()
        }

        fn feedback_mut(&mut self) -> &mut dyn FeedbackSink {
            unimplemented!()
        }

        fn permissions(&self) -> &dyn PermissionProvider {
            unimplemented!()
        }

        fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
            unimplemented!()
        }

        fn config(&self) -> &dyn ConfigStore {
            unimplemented!()
        }

        fn logger(&self) -> &dyn PluginLogger {
            unimplemented!()
        }

        fn data_dir(&self) -> &Path {
            unimplemented!()
        }

        fn folia_handle(&self) -> FoliaSchedulerHandle {
            unimplemented!()
        }

        fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
            unimplemented!()
        }

        fn services(&self) -> &ServiceRegistry {
            unimplemented!()
        }

        fn services_mut(&mut self) -> &mut ServiceRegistry {
            unimplemented!()
        }

        fn scoreboard(&self) -> &Scoreboard {
            unimplemented!()
        }

        fn scoreboard_mut(&mut self) -> &mut Scoreboard {
            unimplemented!()
        }

        fn ban_list_mut(&mut self) -> &mut BanList {
            unimplemented!()
        }

        fn whitelist_mut(&mut self) -> &mut Whitelist {
            unimplemented!()
        }

        fn operators_mut(&mut self) -> &mut OperatorList {
            unimplemented!()
        }

        fn register_command(
            &mut self,
            _owner: CommandOwner<'_>,
            _spec: CommandSpec,
            _handler: CommandHandler,
        ) -> SdkResult<()> {
            unimplemented!()
        }

        fn register_command_with_completer(
            &mut self,
            _owner: CommandOwner<'_>,
            _spec: CommandSpec,
            _handler: CommandHandler,
            _completer: TabCompleter,
        ) -> SdkResult<()> {
            unimplemented!()
        }

        fn recipes_mut(&mut self) -> &mut RecipeRegistry {
            unimplemented!()
        }

        fn event_bus(&self) -> &EventBus {
            unimplemented!()
        }

        fn event_bus_mut(&mut self) -> &mut EventBus {
            unimplemented!()
        }

        fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler {
            unimplemented!()
        }

        fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler {
            unimplemented!()
        }

        fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler {
            unimplemented!()
        }

        fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler {
            unimplemented!()
        }

        fn dispatch_depth(&self) -> usize {
            unimplemented!()
        }

        fn enter_dispatch(&mut self) -> SdkResult<()> {
            unimplemented!()
        }

        fn exit_dispatch(&mut self) {
            unimplemented!()
        }
    }

    /// The simplest possible handle: keeps staging order in a vector, which is enough to exercise
    /// `set_block`/`take_blocks` through `Box<dyn BatchHandle>`.
    struct VecBatch {
        region: BatchRegion,
        blocks: Vec<(BlockPos, BlockState)>,
    }

    impl BatchHandle for VecBatch {
        fn region(&self) -> &BatchRegion {
            &self.region
        }

        fn len(&self) -> usize {
            self.blocks.len()
        }

        fn is_empty(&self) -> bool {
            self.blocks.is_empty()
        }

        fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
            self.blocks.push((pos, state));
            Ok(())
        }

        fn take_blocks(self: Box<Self>) -> Vec<(BlockPos, BlockState)> {
            self.blocks
        }
    }

    /// Minimal host that records which token each call presented, so the stored-token test can
    /// prove two calls saw the same owner.
    #[derive(Default)]
    struct RecordingBatchHost {
        seen: Vec<String>,
    }

    impl BatchHost for RecordingBatchHost {
        fn open_batch(
            &mut self,
            owner: &BatchOwner,
            region: BatchRegion,
            _options: BatchOptions,
        ) -> SdkResult<Box<dyn BatchHandle>> {
            self.seen.push(owner.plugin_name().to_owned());
            Ok(Box::new(VecBatch {
                region,
                blocks: Vec::new(),
            }))
        }

        fn flush_batch(
            &mut self,
            owner: &BatchOwner,
            batch: Box<dyn BatchHandle>,
        ) -> SdkResult<BatchReport> {
            self.seen.push(owner.plugin_name().to_owned());
            let applied = batch.take_blocks().len();
            Ok(BatchReport {
                applied,
                ..BatchReport::default()
            })
        }

        fn revoke_batches(&mut self, owner: &BatchOwner) -> usize {
            self.seen.push(owner.plugin_name().to_owned());
            0
        }

        fn revoke_plugin_batches(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
            self.seen.push(plugin.to_owned());
            0
        }
    }

    #[test]
    fn staged_writes_round_trip_through_the_dyn_handle() -> SdkResult<()> {
        let region = BatchRegion::new(
            WorldId::new("overworld")?,
            BlockPos::new(0, 0, 0),
            BlockPos::new(15, 15, 15),
        )?;
        let mut batch: Box<dyn BatchHandle> = Box::new(VecBatch {
            region,
            blocks: Vec::new(),
        });
        assert!(batch.is_empty());
        batch.set_block(BlockPos::new(1, 2, 3), BlockState::air())?;
        assert_eq!(batch.len(), 1);

        let staged = batch.take_blocks();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].0, BlockPos::new(1, 2, 3));
        Ok(())
    }

    #[test]
    fn batch_options_default_to_wholesale_veto_and_are_settable() {
        assert!(!BatchOptions::default().per_block_veto);

        let opted_in = BatchOptions {
            per_block_veto: true,
            ..BatchOptions::default()
        };
        assert!(opted_in.per_block_veto);
    }

    #[test]
    fn capabilities_view_follows_the_accessor() -> SdkResult<()> {
        let mut without = TestHost {
            batch: None,
            seams: false,
            dummy: SeamDummy,
        };
        assert!(capabilities(&mut without).is_empty());

        let mut with = TestHost {
            batch: Some(TestBatchHost),
            seams: false,
            dummy: SeamDummy,
        };
        let view = capabilities(&mut with);
        assert_eq!(view.len(), 1);
        assert_eq!(view[0], "batch");

        let mut all = TestHost {
            batch: Some(TestBatchHost),
            seams: true,
            dummy: SeamDummy,
        };
        assert_eq!(
            capabilities(&mut all),
            vec![
                "advancement",
                "batch",
                "chunk_world",
                "custom_entity",
                "display",
                "effect",
                "enchantment",
                "hologram",
                "inventory_tx",
                "loot",
                "network",
            ]
        );
        Ok(())
    }

    #[test]
    fn batch_region_rejects_inverted_corners() -> SdkResult<()> {
        let inverted = BatchRegion::new(
            WorldId::new("overworld")?,
            BlockPos::new(8, 70, 8),
            BlockPos::new(0, 64, 0),
        );
        assert!(matches!(inverted, Err(SdkError::InvalidArgument(_))));
        Ok(())
    }

    #[test]
    fn batch_regions_overlap_only_in_the_same_world() -> SdkResult<()> {
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        let first = BatchRegion::new(
            overworld.clone(),
            BlockPos::new(0, 0, 0),
            BlockPos::new(15, 15, 15),
        )?;
        let shares_face = BatchRegion::new(
            overworld.clone(),
            BlockPos::new(15, 0, 0),
            BlockPos::new(31, 15, 15),
        )?;
        let apart = BatchRegion::new(
            overworld,
            BlockPos::new(16, 0, 0),
            BlockPos::new(31, 15, 15),
        )?;
        let other_world =
            BatchRegion::new(nether, BlockPos::new(0, 0, 0), BlockPos::new(15, 15, 15))?;
        assert!(first.overlaps(&shares_face), "inclusive bounds share x=15");
        assert!(!first.overlaps(&apart));
        assert!(!first.overlaps(&other_world));
        Ok(())
    }

    #[test]
    fn batch_region_contains_its_inclusive_bounds_only() -> SdkResult<()> {
        let region = BatchRegion::new(
            WorldId::new("overworld")?,
            BlockPos::new(0, 64, 0),
            BlockPos::new(15, 80, 15),
        )?;
        assert!(region.contains(BlockPos::new(0, 64, 0)));
        assert!(region.contains(BlockPos::new(15, 80, 15)));
        assert!(!region.contains(BlockPos::new(16, 80, 15)));
        Ok(())
    }

    #[test]
    fn batch_owner_names_the_plugin_it_was_minted_for() {
        let owner = BatchOwner::new("worldedit");
        assert_eq!(owner.plugin_name(), "worldedit");
    }

    #[test]
    fn batch_owner_is_owned_clone_static_and_send_sync() {
        fn assert_owner<T: Clone + Send + Sync + 'static>() {}
        assert_owner::<BatchOwner>();

        let owner = BatchOwner::new("worldedit");
        let clone = owner.clone();
        assert_eq!(clone.plugin_name(), owner.plugin_name());
    }

    #[test]
    fn stored_batch_owner_outlives_the_context_and_serves_two_calls() -> SdkResult<()> {
        // The block is the plugin's enable: the token must survive the context going away.
        let stored = {
            let mut server = LiveServerHost::new();
            let ctx = server.plugin_context("worldedit");
            ctx.batch_owner()
        };

        let mut host = RecordingBatchHost::default();
        let region = BatchRegion::new(
            WorldId::new("overworld")?,
            BlockPos::new(0, 0, 0),
            BlockPos::new(15, 15, 15),
        )?;
        let batch = host.open_batch(&stored, region, BatchOptions::default())?;
        let report = host.flush_batch(&stored, batch)?;

        assert_eq!(report.applied, 0);
        assert_eq!(host.seen.len(), 2);
        assert!(host.seen.iter().all(|seen| seen == "worldedit"));
        Ok(())
    }
}

#[cfg(test)]
mod wave0_contracts {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::path::Path;

    use super::BatchHost;
    use crate::admin::BanList;
    use crate::chunk_world::{ChunkTicketOwner, WorldCreateOptions};
    use crate::command::{CommandHandler, CommandOwner, CommandSpec, TabCompleter};
    use crate::component::Component;
    use crate::config::ConfigStore;
    use crate::display::DisplayOwner;
    use crate::error::{ScheduleError, SdkError, SdkResult};
    use crate::event::EventBus;
    use crate::feedback::FeedbackSink;
    use crate::folia::{
        AsyncOnceTask, AsyncRepeatingTask, AsyncScheduler, EntityScheduler, FoliaOwner,
        FoliaSchedulerHandle, FoliaTaskId, GlobalRegionScheduler, MAX_PENDING_TASKS, OnceTask,
        RegionScheduler, RepeatingTask, TestFoliaScheduler,
    };
    use crate::identity::{PlayerId, PlayerRef, WorldId};
    use crate::inventory_tx::{InventoryTxHost, InventoryTxOwner};
    use crate::lifecycle::PluginLogger;
    use crate::live_host::LiveServerHost;
    use crate::manager::{Plugin, PluginContext, PluginManager, PluginState};
    use crate::network::{NetworkHost, NetworkOwner};
    use crate::permission::PermissionProvider;
    use crate::player::{OfflinePlayer, Player};
    use crate::plugin::{ApiVersion, ServiceRegistry, ThreadingMode};
    use crate::recipe::RecipeRegistry;
    use crate::scheduler::{Scheduler, SchedulerOwner, TaskHandle, TaskSchedule, TestScheduler};
    use crate::scoreboard::Scoreboard;
    use crate::server::{CommandHost, DynScheduler, ServerContext, TickPhase};
    use crate::spatial::BlockPos;
    use crate::world::{BlockState, World};

    struct UnusedHost;

    impl ServerContext for UnusedHost {
        fn with_world(&mut self, _: &WorldId, _: &mut dyn FnMut(&mut dyn World)) -> bool {
            false
        }
        fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
            None
        }
        fn chunk_world_host(&mut self) -> Option<&mut dyn crate::chunk_world::ChunkWorldHost> {
            None
        }
        fn display_host(&mut self) -> Option<&mut dyn crate::display::DisplayHost> {
            None
        }
        fn inventory_tx_host(&mut self) -> Option<&mut dyn InventoryTxHost> {
            None
        }
        fn network_host(&mut self) -> Option<&mut dyn NetworkHost> {
            None
        }
        fn custom_entity_host(
            &mut self,
        ) -> Option<&mut dyn crate::custom_entity::CustomEntityHost> {
            None
        }
        fn effect_host(&mut self) -> Option<&mut dyn crate::effect::EffectHost> {
            None
        }
        fn hologram_host(&mut self) -> Option<&mut dyn crate::hologram::HologramHost> {
            None
        }
        fn player_by_entity(&self, _: crate::entity::EntityId) -> Option<PlayerId> {
            None
        }
        fn is_primary_thread(&self) -> bool {
            true
        }
        fn tick_phase(&self) -> TickPhase {
            TickPhase::Idle
        }
        fn world_ids(&self) -> Vec<WorldId> {
            Vec::new()
        }
        fn online_players(&self) -> Vec<PlayerRef> {
            Vec::new()
        }
        fn with_player(&mut self, _: PlayerId, _: &mut dyn FnMut(&mut dyn Player)) -> bool {
            false
        }
        fn player_by_name(&self, _: &str) -> Option<PlayerId> {
            None
        }
        fn online_player_ids(&self) -> Vec<PlayerId> {
            Vec::new()
        }
        fn offline_player(&self, _: PlayerId) -> Option<&dyn OfflinePlayer> {
            None
        }
        fn offline_player_by_name(&self, _: &str) -> Option<&dyn OfflinePlayer> {
            None
        }
        fn broadcast(&mut self, _: &Component) {}
        fn feedback_mut(&mut self) -> &mut dyn FeedbackSink {
            unimplemented!()
        }
        fn permissions(&self) -> &dyn PermissionProvider {
            unimplemented!()
        }
        fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
            unimplemented!()
        }
        fn config(&self) -> &dyn ConfigStore {
            unimplemented!()
        }
        fn logger(&self) -> &dyn PluginLogger {
            unimplemented!()
        }
        fn data_dir(&self) -> &Path {
            Path::new(".")
        }
        fn folia_handle(&self) -> FoliaSchedulerHandle {
            FoliaSchedulerHandle::new()
        }
        fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
            unimplemented!()
        }
        fn services(&self) -> &ServiceRegistry {
            unimplemented!()
        }
        fn services_mut(&mut self) -> &mut ServiceRegistry {
            unimplemented!()
        }
        fn scoreboard(&self) -> &Scoreboard {
            unimplemented!()
        }
        fn scoreboard_mut(&mut self) -> &mut Scoreboard {
            unimplemented!()
        }
        fn ban_list_mut(&mut self) -> &mut BanList {
            unimplemented!()
        }
        fn whitelist_mut(&mut self) -> &mut crate::admin::Whitelist {
            unimplemented!()
        }
        fn operators_mut(&mut self) -> &mut crate::admin::OperatorList {
            unimplemented!()
        }
        fn register_command(
            &mut self,
            _: CommandOwner<'_>,
            _: CommandSpec,
            _: CommandHandler,
        ) -> SdkResult<()> {
            Ok(())
        }
        fn register_command_with_completer(
            &mut self,
            _: CommandOwner<'_>,
            _: CommandSpec,
            _: CommandHandler,
            _: TabCompleter,
        ) -> SdkResult<()> {
            Ok(())
        }
        fn recipes_mut(&mut self) -> &mut RecipeRegistry {
            unimplemented!()
        }
        fn event_bus(&self) -> &EventBus {
            unimplemented!()
        }
        fn event_bus_mut(&mut self) -> &mut EventBus {
            unimplemented!()
        }
        fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler {
            unimplemented!()
        }
        fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler {
            unimplemented!()
        }
        fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler {
            unimplemented!()
        }
        fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler {
            unimplemented!()
        }
        fn dispatch_depth(&self) -> usize {
            0
        }
        fn enter_dispatch(&mut self) -> SdkResult<()> {
            Ok(())
        }
        fn exit_dispatch(&mut self) {}
    }

    impl CommandHost for UnusedHost {
        fn commands_mut(&mut self) -> &mut crate::command::CommandDispatcher {
            unimplemented!()
        }
    }

    struct TokenSink {
        scheduler: SchedulerOwner,
        folia: FoliaOwner,
        chunk: ChunkTicketOwner,
        display: DisplayOwner,
        inventory: InventoryTxOwner,
        network: NetworkOwner,
        advancement: crate::capabilities::AdvancementOwner,
        loot: crate::capabilities::LootOwner,
        enchantment: crate::capabilities::EnchantmentOwner,
    }

    struct TokenPlugin {
        meta: crate::plugin::PluginMeta,
        tokens: std::sync::Arc<std::sync::Mutex<Option<TokenSink>>>,
        disables: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Plugin for TokenPlugin {
        fn meta(&self) -> &crate::plugin::PluginMeta {
            &self.meta
        }
        fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            *self.tokens.lock().unwrap_or_else(|e| e.into_inner()) = Some(TokenSink {
                scheduler: ctx.scheduler_owner(),
                folia: ctx.folia_owner(),
                chunk: ctx.chunk_ticket_owner(),
                display: ctx.display_owner(),
                inventory: ctx.inventory_tx_owner(),
                network: ctx.network_owner(),
                advancement: ctx.advancement_owner(),
                loot: ctx.loot_owner(),
                enchantment: ctx.enchantment_owner(),
            });
            Ok(())
        }
        fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            self.disables
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn all_owner_tokens_are_owned_clone_static_send_sync() {
        fn assert_owner<T: Clone + Send + Sync + 'static>() {}
        assert_owner::<SchedulerOwner>();
        assert_owner::<FoliaOwner>();
        assert_owner::<crate::capabilities::BatchOwner>();
        assert_owner::<ChunkTicketOwner>();
        assert_owner::<DisplayOwner>();
        assert_owner::<InventoryTxOwner>();
        assert_owner::<NetworkOwner>();
        assert_owner::<crate::capabilities::AdvancementOwner>();
        assert_owner::<crate::capabilities::LootOwner>();
        assert_owner::<crate::capabilities::EnchantmentOwner>();
    }

    #[test]
    fn stale_generation_is_rejected_and_fresh_generation_works() -> SdkResult<()> {
        let mut scheduler = TestScheduler::new();
        let old = SchedulerOwner::new("alpha");
        let old_id = Scheduler::schedule_without_server(
            &mut scheduler,
            &old,
            TaskSchedule::Delayed(5),
            Box::new(|_: &mut TaskHandle| {}),
        )?;
        scheduler.cancel_plugin_tasks("alpha");
        assert_eq!(
            Scheduler::cancel(&mut scheduler, &old, old_id),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        );
        assert!(matches!(
            Scheduler::schedule_without_server(
                &mut scheduler,
                &old,
                TaskSchedule::Immediate,
                Box::new(|_| {})
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = SchedulerOwner::new("alpha");
        Scheduler::schedule_without_server(
            &mut scheduler,
            &fresh,
            TaskSchedule::Immediate,
            Box::new(|_| {}),
        )?;

        let mut folia = TestFoliaScheduler::new();
        let old = FoliaOwner::new("alpha");
        let old_id = GlobalRegionScheduler::run(&mut folia, &old, Box::new(|_| {}))?;
        assert_eq!(folia.cancel_all_for_plugin("alpha"), 1);
        assert!(matches!(
            GlobalRegionScheduler::cancel(&mut folia, &old, old_id),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            GlobalRegionScheduler::run(&mut folia, &old, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = FoliaOwner::new("alpha");
        GlobalRegionScheduler::run(&mut folia, &fresh, Box::new(|_| {}))?;
        Ok(())
    }

    #[test]
    fn queue_full_is_the_typed_schedule_error() -> SdkResult<()> {
        let mut folia = TestFoliaScheduler::new();
        let owner = FoliaOwner::new("hog");
        for _ in 0..MAX_PENDING_TASKS {
            GlobalRegionScheduler::run(&mut folia, &owner, Box::new(|_| {}))?;
        }
        assert!(matches!(
            GlobalRegionScheduler::run(&mut folia, &owner, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::QueueFull { pending, cap }))
                if pending == MAX_PENDING_TASKS && cap == MAX_PENDING_TASKS
        ));
        let _ = (
            Box::new(|_: &mut dyn ServerContext| {}) as OnceTask,
            Box::new(|_: &mut dyn ServerContext, _: &mut crate::folia::FoliaTaskHandle| {})
                as RepeatingTask,
            Box::new(|_: &FoliaSchedulerHandle| {}) as AsyncOnceTask,
            Box::new(|_: &mut crate::folia::FoliaTaskHandle, _: &FoliaSchedulerHandle| {})
                as AsyncRepeatingTask,
            FoliaTaskId(0),
            BlockState::air(),
            BlockPos::new(0, 0, 0),
        );
        Ok(())
    }

    #[test]
    fn manager_double_disable_is_idempotent_and_stale_tokens_reject() -> SdkResult<()> {
        let tokens = std::sync::Arc::new(std::sync::Mutex::new(None));
        let disables = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut manager = PluginManager::new();
        manager.register(Box::new(TokenPlugin {
            meta: crate::plugin::PluginMeta::new("alpha", "1.0.0")
                .with_api_version(ApiVersion::new(8, 0))
                .with_threading(ThreadingMode::Serialized),
            tokens: std::sync::Arc::clone(&tokens),
            disables: std::sync::Arc::clone(&disables),
        }))?;
        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        let old = tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("tokens");
        manager.disable_plugin("alpha", &mut host)?;
        manager.disable_plugin("alpha", &mut host)?;
        assert_eq!(disables.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(manager.state("alpha"), Some(&PluginState::Disabled));

        // Old-generation tokens are rejected across every seam.
        assert!(matches!(
            host.scheduler_mut().schedule_without_server(
                &old.scheduler,
                TaskSchedule::Immediate,
                Box::new(|_| {})
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            GlobalRegionScheduler::run(
                host.runtime_mut().folia_mut(),
                &old.folia,
                Box::new(|_| {})
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            host.chunk_world_host()
                .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
                .create_world(
                    &old.chunk,
                    &WorldId::new("old-world")?,
                    WorldCreateOptions::new()
                ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        Ok(())
    }

    #[test]
    fn fresh_generation_reenable_mints_usable_tokens() -> SdkResult<()> {
        let tokens = std::sync::Arc::new(std::sync::Mutex::new(None));
        let disables = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut manager = PluginManager::new();
        manager.register(Box::new(TokenPlugin {
            meta: crate::plugin::PluginMeta::new("alpha", "1.0.0")
                .with_api_version(ApiVersion::new(8, 0)),
            tokens: std::sync::Arc::clone(&tokens),
            disables: std::sync::Arc::clone(&disables),
        }))?;
        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        let old = tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("tokens");
        manager.disable_plugin("alpha", &mut host)?;
        manager.enable_plugin("alpha", &mut host)?;
        let fresh = tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("tokens");
        let _ = (
            old.display,
            old.inventory,
            old.network,
            old.folia,
            old.advancement,
            old.loot,
            old.enchantment,
        );
        host.scheduler_mut().schedule_without_server(
            &fresh.scheduler,
            TaskSchedule::Immediate,
            Box::new(|_| {}),
        )?;
        host.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .create_world(
                &fresh.chunk,
                &WorldId::new("fresh-world")?,
                WorldCreateOptions::new(),
            )?;
        assert_eq!(manager.state("alpha"), Some(&PluginState::Enabled));
        let _ = UnusedHost;
        Ok(())
    }
}
