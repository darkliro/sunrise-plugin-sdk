//! Optional host capabilities, reached through typed seams.
//!
//! A capability is a trait a host *may* implement (today: [`BatchHost`]). A plugin discovers it
//! through a required accessor on [`ServerContext`], never through a string:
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
//! # SemVer: adding a capability is a MAJOR change
//!
//! Every capability adds a required method to [`ServerContext`], so every host implementation
//! outside this crate stops compiling until it answers. That ripple *is* the mechanism - a host
//! cannot silently lack a capability - which is why a capability lands only in a major release.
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

use std::sync::Arc;
use std::time::Duration;

use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::server::ServerContext;
use crate::spatial::BlockPos;
use crate::world::BlockState;
use crate::world_services::BoundingBox;

/// Owner token for one plugin's batches, minted by
/// [`PluginContext::batch_owner`](crate::manager::PluginContext::batch_owner).
///
/// Owns its plugin name and is `Clone + 'static`, so a caller can store it and keep using it after
/// the [`PluginContext`](crate::manager::PluginContext) that minted it is gone. That is what lets a
/// command handler (a WorldEdit paste) or a scheduled run (a Chunky pre-generation) open, flush and
/// revoke batches. The constructor stays crate-private, mirroring
/// [`SchedulerOwner`](crate::scheduler::SchedulerOwner): a plugin can only name itself, so it
/// cannot flush or revoke a batch another plugin opened.
#[derive(Clone, Debug)]
pub struct BatchOwner {
    plugin: Arc<str>,
}

impl BatchOwner {
    pub(crate) fn new(plugin: &str) -> Self {
        Self {
            plugin: Arc::from(plugin),
        }
    }

    /// Name of the plugin this token was minted for.
    pub fn plugin_name(&self) -> &str {
        &self.plugin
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
}

/// Names of the optional capabilities `host` answers, derived by probing the typed accessors.
///
/// Diagnostics only: logs, startup banners, operator tooling. Never use it to decide whether an
/// operation is possible - call the accessor ([`ServerContext::batch_host`]). The view cannot be
/// declared by hand, so it cannot advertise a capability the host does not implement, and it must
/// never become a feature gate that diverges from the seam.
pub fn capabilities(host: &mut dyn ServerContext) -> Vec<&'static str> {
    let mut names = Vec::new();
    if host.batch_host().is_some() {
        names.push("batch");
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

    fn object_safe(_accessor: Option<&mut dyn BatchHost>) {}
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
        BatchHandle, BatchHost, BatchOptions, BatchOwner, BatchRegion, BatchReport, capabilities,
    };

    /// A host that answers `batch_host` from a field, so the diagnostics view can be flipped.
    struct TestHost {
        batch: Option<TestBatchHost>,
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
    }

    impl ServerContext for TestHost {
        fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
            self.batch.as_mut().map(|host| host as &mut dyn BatchHost)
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
        let mut without = TestHost { batch: None };
        assert!(capabilities(&mut without).is_empty());

        let mut with = TestHost {
            batch: Some(TestBatchHost),
        };
        let view = capabilities(&mut with);
        assert_eq!(view.len(), 1);
        assert_eq!(view[0], "batch");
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
