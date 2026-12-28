use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::admin::{BanList, OperatorList, Whitelist};
use crate::admin_panel::AdminConsoleHost;
use crate::advancement::AdvancementHost;
use crate::capabilities::BatchHost;
use crate::chat::ChatDeliveryHost;
use crate::chunk_world::ChunkWorldHost;
use crate::command::{CommandDispatcher, CommandHandler, CommandOwner, CommandSpec, TabCompleter};
use crate::component::Component;
use crate::config::{ConfigStore, MemoryConfigStore};
use crate::custom_entity::CustomEntityHost;
use crate::display::DisplayHost;
use crate::effect::EffectHost;
use crate::enchantment::EnchantmentHost;
use crate::entity::EntityId;
use crate::error::{SdkError, SdkResult};
use crate::escrow::EscrowHost;
use crate::event::EventBus;
use crate::feedback::FeedbackSink;
use crate::folia::{
    AsyncScheduler, EntityScheduler, FoliaHost, FoliaSchedulerHandle, GlobalRegionScheduler,
    RegionScheduler,
};
use crate::hologram::HologramHost;
use crate::identity::{PlayerId, PlayerRef, WorldId};
use crate::inventory_tx::InventoryTxHost;
use crate::lifecycle::{PluginLogger, RecordingLogger};
use crate::loot::LootHost;
use crate::network::NetworkHost;
use crate::ops::{AuditSink, FaultGovernor};
use crate::permission::{AllowAll, PermissionProvider};
use crate::player::{MockOfflinePlayer, MockPlayer, OfflinePlayer, Player};
use crate::plugin::{ServiceOwner, ServiceRegistry};
use crate::profile::PlayerProfileHost;
use crate::provenance::ActorProvenanceHost;
use crate::recipe::RecipeRegistry;
use crate::scheduler::{
    Scheduler, SchedulerOwner, TaskHandle, TaskId, TaskSchedule, TestScheduler,
};
use crate::scoreboard::Scoreboard;
use crate::server_metrics::ServerMetricsHost;
use crate::spatial::ChunkPos;
use crate::tags::RegistryLookup;
use crate::world::{ContainerWorld, MockWorld, World, WorldUuid};
use crate::world_snapshot::{WorldLifecycleHost, WorldSnapshotHost};

pub const MAX_DISPATCH_DEPTH: usize = 16;

pub const DEFAULT_WORLD_ID: &str = "overworld";

/// Phase of the host tick currently executing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TickPhase {
    #[default]
    Idle,
    PreTick,
    Tick,
    PostTick,
}

/// Owner tag for host-registered commands and services. Deliberately crate-private: hosts mint it
/// through [`CommandHost`], so no caller outside this crate can forge a host owner.
pub(crate) const HOST_OWNER: &str = "sunrise.host";

/// Dyn-compatible mirror of [`Scheduler`]; every mutating method takes the owner token so a
/// plugin reaching the host through [`ServerContext::scheduler_mut`] still cannot name another
/// plugin's [`SchedulerOwner`].
pub trait DynScheduler {
    fn schedule_without_server(
        &mut self,
        owner: &SchedulerOwner,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
    ) -> SdkResult<TaskId>;
    fn cancel(&mut self, owner: &SchedulerOwner, id: TaskId) -> SdkResult<()>;
    fn is_scheduled(&self, id: TaskId) -> bool;
    fn current_tick(&self) -> u64;
}

impl<S: Scheduler> DynScheduler for S {
    fn schedule_without_server(
        &mut self,
        owner: &SchedulerOwner,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
    ) -> SdkResult<TaskId> {
        Scheduler::schedule_without_server(self, owner, schedule, callback)
    }

    fn cancel(&mut self, owner: &SchedulerOwner, id: TaskId) -> SdkResult<()> {
        Scheduler::cancel(self, owner, id)
    }

    fn is_scheduled(&self, id: TaskId) -> bool {
        Scheduler::is_scheduled(self, id)
    }

    fn current_tick(&self) -> u64 {
        Scheduler::current_tick(self)
    }
}

pub trait Server {
    /// Runs `f` with the live view of `id`, returning `false` without calling `f` if this server
    /// has no such world.
    ///
    /// Scoped and non-reentrant: the world view is authoritative, and the server stays mutably
    /// borrowed for the call, so `with_world` cannot be nested.
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool;

    /// Runs `f` with container access for `id`, returning `false` without calling `f` when the
    /// server has no such world or its worlds cannot reach containers.
    ///
    /// Container access is its own capability ([`ContainerWorld`]), not a [`World`] method, so it
    /// is handed out as its own scoped view. A host that cannot reach containers keeps this
    /// default, which is what plugins see as "this host has no container support".
    ///
    /// Scoped and non-reentrant for the same reason as [`ServerContext::with_world`].
    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn ContainerWorld),
    ) -> bool {
        let _ = (id, f);
        false
    }

    fn world_ids(&self) -> Vec<WorldId>;
    /// Online players, id and name only. `MockServer` returns them ordered by [`PlayerId`];
    /// live adapters may return join order.
    fn online_players(&self) -> Vec<PlayerRef>;
    /// Runs `f` with the live view of `id`, returning `false` without calling `f` if no online player has that id.
    ///
    /// Non-reentrant: inside `f` no other player is reachable. `f` receives only the player view, so it cannot call `with_player` again.
    /// Authoritative: adapters keep no cached player state, writes go straight to the live player.
    fn with_player(&mut self, id: PlayerId, f: &mut dyn FnMut(&mut dyn Player)) -> bool;
    /// Resolves a name to the id of a player this host knows, ASCII case-insensitive. `None` when
    /// no known player has that name; the offline/online `OfflinePlayer` view lives on
    /// [`ServerContext::offline_player_by_name`].
    fn player_by_name(&self, name: &str) -> Option<PlayerId>;
    fn online_player_ids(&self) -> Vec<PlayerId>;
    fn broadcast(&mut self, msg: &Component);
}

// Strictly object-safe server context passed to event handlers, Folia tasks, and plugins.
pub trait ServerContext {
    /// Runs `f` with the live view of `id`, returning `false` without calling `f` if this server
    /// has no such world.
    ///
    /// Scoped and non-reentrant: the world view is authoritative, and the server stays mutably
    /// borrowed for the call, so `with_world` cannot be nested.
    ///
    /// v3.2.0 migration: replace `world(id)`/`world_mut(id)` with `with_world(id, &mut |world| ..)`.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    ///
    /// let mut host = LiveServerHost::new();
    /// let world = WorldId::new("overworld").unwrap();
    /// let _ = host.plugin_context("demo").server().world(&world);
    /// let _ = host.plugin_context("demo").server().world_mut(&world);
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    ///
    /// let mut host = LiveServerHost::new();
    /// let world = WorldId::new("overworld").unwrap();
    /// let other = world.clone();
    /// ServerContext::with_world(&mut host, &world, &mut |_world| {
    ///     ServerContext::with_world(&mut host, &other, &mut |_inner| {});
    /// });
    /// ```
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool;

    /// Runs `f` with container access for `id`, returning `false` without calling `f` when the
    /// server has no such world or its worlds cannot reach containers.
    ///
    /// Container access is its own capability ([`ContainerWorld`]), not a [`World`] method, so it
    /// is handed out as its own scoped view. A host that cannot reach containers keeps this
    /// default, which is what plugins see as "this host has no container support".
    ///
    /// Scoped and non-reentrant for the same reason as [`ServerContext::with_world`].
    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn ContainerWorld),
    ) -> bool {
        let _ = (id, f);
        false
    }

    /// Typed discovery seam for the optional batch capability ([`BatchHost`]).
    ///
    /// `None` means this host has no batch engine; `Some(host)` is the only way to open a batch.
    /// The method is required on purpose. A default `-> None` would let a host inherit "no batch
    /// support" without ever considering it, and that silence is how a shipped contract goes dead.
    /// `None` here is a declaration, not a default - a host that forgets the method does not
    /// compile.
    ///
    /// The `compile_fail` example below pins that: it stubs the whole host surface *except*
    /// `batch_host`, so it must be rejected with `E0046`. The day a default `-> None` body lands on
    /// this method the stub compiles, the expected error disappears, and the doctest fails.
    ///
    /// Adding another capability adds another required method here, so a capability lands only in
    /// a major release; see [`crate::capabilities`].
    ///
    /// ```compile_fail,E0046
    /// use std::path::Path;
    /// use sunrise_plugin_sdk::folia::{
    ///     AsyncScheduler, EntityScheduler, GlobalRegionScheduler, RegionScheduler,
    /// };
    /// use sunrise_plugin_sdk::prelude::*;
    /// use sunrise_plugin_sdk::server::DynScheduler;
    ///
    /// struct NoBatchHost;
    ///
    /// impl ServerContext for NoBatchHost {
    /// fn with_world(&mut self, _id: &WorldId, _f: &mut dyn FnMut(&mut dyn World)) -> bool { unimplemented!() }
    /// fn world_ids(&self) -> Vec<WorldId> { unimplemented!() }
    /// fn online_players(&self) -> Vec<PlayerRef> { unimplemented!() }
    /// fn with_player(&mut self, _id: PlayerId, _f: &mut dyn FnMut(&mut dyn Player)) -> bool { unimplemented!() }
    /// fn player_by_name(&self, _name: &str) -> Option<PlayerId> { unimplemented!() }
    /// fn online_player_ids(&self) -> Vec<PlayerId> { unimplemented!() }
    /// fn offline_player(&self, _id: PlayerId) -> Option<&dyn OfflinePlayer> { unimplemented!() }
    /// fn offline_player_by_name(&self, _name: &str) -> Option<&dyn OfflinePlayer> { unimplemented!() }
    /// fn broadcast(&mut self, _msg: &Component) { unimplemented!() }
    /// fn feedback_mut(&mut self) -> &mut dyn FeedbackSink { unimplemented!() }
    /// fn permissions(&self) -> &dyn PermissionProvider { unimplemented!() }
    /// fn permissions_mut(&mut self) -> &mut dyn PermissionProvider { unimplemented!() }
    /// fn config(&self) -> &dyn ConfigStore { unimplemented!() }
    /// fn logger(&self) -> &dyn PluginLogger { unimplemented!() }
    /// fn data_dir(&self) -> &Path { unimplemented!() }
    /// fn folia_handle(&self) -> FoliaSchedulerHandle { unimplemented!() }
    /// fn scheduler_mut(&mut self) -> &mut dyn DynScheduler { unimplemented!() }
    /// fn services(&self) -> &ServiceRegistry { unimplemented!() }
    /// fn services_mut(&mut self) -> &mut ServiceRegistry { unimplemented!() }
    /// fn scoreboard(&self) -> &Scoreboard { unimplemented!() }
    /// fn scoreboard_mut(&mut self) -> &mut Scoreboard { unimplemented!() }
    /// fn ban_list_mut(&mut self) -> &mut BanList { unimplemented!() }
    /// fn whitelist_mut(&mut self) -> &mut Whitelist { unimplemented!() }
    /// fn operators_mut(&mut self) -> &mut OperatorList { unimplemented!() }
    /// fn register_command(
    ///     &mut self,
    ///     _owner: CommandOwner<'_>,
    ///     _spec: CommandSpec,
    ///     _handler: CommandHandler,
    /// ) -> SdkResult<()> {
    ///     unimplemented!()
    /// }
    /// fn register_command_with_completer(
    ///     &mut self,
    ///     _owner: CommandOwner<'_>,
    ///     _spec: CommandSpec,
    ///     _handler: CommandHandler,
    ///     _completer: TabCompleter,
    /// ) -> SdkResult<()> {
    ///     unimplemented!()
    /// }
    /// fn recipes_mut(&mut self) -> &mut RecipeRegistry { unimplemented!() }
    /// fn event_bus(&self) -> &EventBus { unimplemented!() }
    /// fn event_bus_mut(&mut self) -> &mut EventBus { unimplemented!() }
    /// fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler { unimplemented!() }
    /// fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler { unimplemented!() }
    /// fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler { unimplemented!() }
    /// fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler { unimplemented!() }
    /// fn dispatch_depth(&self) -> usize { unimplemented!() }
    /// fn enter_dispatch(&mut self) -> SdkResult<()> { unimplemented!() }
    /// fn exit_dispatch(&mut self) { unimplemented!() }
    /// fn chunk_world_host(&mut self) -> Option<&mut dyn ChunkWorldHost> { None }
    /// fn display_host(&mut self) -> Option<&mut dyn DisplayHost> { None }
    /// fn inventory_tx_host(&mut self) -> Option<&mut dyn InventoryTxHost> { None }
    /// fn network_host(&mut self) -> Option<&mut dyn NetworkHost> { None }
    /// fn custom_entity_host(&mut self) -> Option<&mut dyn CustomEntityHost> { None }
    /// fn effect_host(&mut self) -> Option<&mut dyn EffectHost> { None }
    /// fn hologram_host(&mut self) -> Option<&mut dyn HologramHost> { None }
    /// fn player_by_entity(&self, _id: EntityId) -> Option<PlayerId> { None }
    /// fn is_primary_thread(&self) -> bool { false }
    /// fn tick_phase(&self) -> TickPhase { TickPhase::Idle }
    ///     // `batch_host` is deliberately absent: a required accessor has no default, so this
    ///     // host cannot compile. A default `-> None` would make it compile and fail this test.
    /// }
    /// ```
    fn batch_host(&mut self) -> Option<&mut dyn BatchHost>;

    /// Required chunk/world capability accessor; no default body, so every host answers.
    fn chunk_world_host(&mut self) -> Option<&mut dyn ChunkWorldHost>;

    /// Required display capability accessor; no default body, so every host answers.
    fn display_host(&mut self) -> Option<&mut dyn DisplayHost>;

    /// Required inventory-transaction capability accessor; no default body.
    fn inventory_tx_host(&mut self) -> Option<&mut dyn InventoryTxHost>;

    /// Required network capability accessor; no default body.
    fn network_host(&mut self) -> Option<&mut dyn NetworkHost>;

    /// Required custom-entity capability accessor; no default body.
    fn custom_entity_host(&mut self) -> Option<&mut dyn CustomEntityHost>;

    /// Required effect capability accessor; no default body.
    fn effect_host(&mut self) -> Option<&mut dyn EffectHost>;

    /// Required hologram capability accessor; no default body.
    fn hologram_host(&mut self) -> Option<&mut dyn HologramHost>;

    /// Additive 8.x advancement capability accessor; defaults to `None` for 8.0 hosts.
    fn advancement_host(&mut self) -> Option<&mut dyn AdvancementHost> {
        None
    }

    /// Additive 8.x loot capability accessor; defaults to `None` for 8.0 hosts.
    fn loot_host(&mut self) -> Option<&mut dyn LootHost> {
        None
    }

    /// Additive 8.x enchantment capability accessor; defaults to `None` for 8.0 hosts.
    fn enchantment_host(&mut self) -> Option<&mut dyn EnchantmentHost> {
        None
    }

    /// Additive 8.2 metrics capability accessor; defaults to `None` for 8.0 hosts.
    fn server_metrics_host(&mut self) -> Option<&mut dyn ServerMetricsHost> {
        None
    }

    /// Additive 8.2 world snapshot capability accessor; defaults to `None` for 8.0 hosts.
    fn world_snapshot_host(&mut self) -> Option<&mut dyn WorldSnapshotHost> {
        None
    }

    /// Additive 8.2 world lifecycle capability accessor; defaults to `None` for 8.0 hosts.
    fn world_lifecycle_host(&mut self) -> Option<&mut dyn WorldLifecycleHost> {
        None
    }

    /// Additive 8.2 registry lookup accessor; defaults to `None` for 8.0 hosts.
    fn registry_lookup(&mut self) -> Option<&mut dyn RegistryLookup> {
        None
    }

    /// Additive 8.2 chat delivery accessor; defaults to `None` for 8.0 hosts.
    fn chat_delivery_host(&mut self) -> Option<&mut dyn ChatDeliveryHost> {
        None
    }

    /// Additive 8.2 escrow accessor; defaults to `None` for 8.0 hosts.
    fn escrow_host(&mut self) -> Option<&mut dyn EscrowHost> {
        None
    }

    /// Additive 8.2 player profile accessor; defaults to `None` for 8.0 hosts.
    fn player_profile_host(&mut self) -> Option<&mut dyn PlayerProfileHost> {
        None
    }

    /// Additive 8.2 actor provenance accessor; defaults to `None` for 8.0 hosts.
    fn actor_provenance_host(&mut self) -> Option<&mut dyn ActorProvenanceHost> {
        None
    }

    /// Additive 8.2 fault governor accessor; defaults to `None` for 8.0 hosts.
    fn fault_governor(&mut self) -> Option<&mut dyn FaultGovernor> {
        None
    }

    /// Additive 8.2 audit sink accessor; defaults to `None` for 8.0 hosts.
    fn audit_sink(&mut self) -> Option<&mut dyn AuditSink> {
        None
    }

    /// Additive 8.2 admin console accessor; defaults to `None` for 8.0 hosts.
    fn admin_console_host(&mut self) -> Option<&mut dyn AdminConsoleHost> {
        None
    }

    /// Resolves a runtime entity id to a player id in O(1) when it is a player entity.
    fn player_by_entity(&self, id: EntityId) -> Option<PlayerId>;

    /// True when the caller is running on the host's primary server thread.
    fn is_primary_thread(&self) -> bool;

    /// The tick phase the host is currently executing.
    fn tick_phase(&self) -> TickPhase;

    fn world_ids(&self) -> Vec<WorldId>;
    /// Online players, id and name only. `MockServer` returns them ordered by [`PlayerId`];
    /// live adapters may return join order.
    fn online_players(&self) -> Vec<PlayerRef>;
    /// Runs `f` with the live view of `id`, returning `false` without calling `f` if no online player has that id.
    ///
    /// Non-reentrant: inside `f` no other player is reachable. `f` receives only the player view, so it cannot call `with_player` again.
    /// Authoritative: adapters keep no cached player state, writes go straight to the live player.
    fn with_player(&mut self, id: PlayerId, f: &mut dyn FnMut(&mut dyn Player)) -> bool;
    fn player_by_name(&self, name: &str) -> Option<PlayerId>;
    fn online_player_ids(&self) -> Vec<PlayerId>;
    /// Returns the offline view of `id`: the registered offline player if the host has one, else
    /// the online player with that id. `None` when the host knows no such player.
    fn offline_player(&self, id: PlayerId) -> Option<&dyn OfflinePlayer>;
    /// Resolves `name` among the offline players the host has registered, then among online
    /// players; ASCII case-insensitive. `None` when no known player has that name.
    ///
    /// The SDK keeps no persistent name-to-id index, so a player the host neither has online nor
    /// has registered stays invisible. Persisting one is host work: the host loads it at boot and
    /// registers each entry, which is what the Sunrise host does. A plugin can also record the
    /// [`PlayerRef`] from join events and resolve names from its own state.
    fn offline_player_by_name(&self, name: &str) -> Option<&dyn OfflinePlayer>;
    fn broadcast(&mut self, msg: &Component);
    /// Sends a raw plugin-channel payload to one online player; hosts without client messaging
    /// return `SdkError::Unsupported`.
    fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        let _ = (player, channel, data);
        Err(SdkError::Unsupported(
            "send_plugin_message is not supported by this host".to_owned(),
        ))
    }
    fn feedback_mut(&mut self) -> &mut dyn FeedbackSink;
    fn permissions(&self) -> &dyn PermissionProvider;
    fn permissions_mut(&mut self) -> &mut dyn PermissionProvider;
    fn config(&self) -> &dyn ConfigStore;
    fn logger(&self) -> &dyn PluginLogger;
    fn data_dir(&self) -> &Path;
    /// Submissions are unowned and survive plugin disable; plugins must use
    /// [`PluginContext::folia_handle`](crate::manager::PluginContext::folia_handle).
    fn folia_handle(&self) -> FoliaSchedulerHandle;
    /// The host must drive the tick (see `LiveServerHost::tick_scheduler`); a downstream host
    /// that never ticks leaves registered tasks silent. Mutations take a [`SchedulerOwner`]:
    /// plugins get one from
    /// [`PluginContext::scheduler_owner`](crate::manager::PluginContext::scheduler_owner).
    fn scheduler_mut(&mut self) -> &mut dyn DynScheduler;
    fn services(&self) -> &ServiceRegistry;
    fn services_mut(&mut self) -> &mut ServiceRegistry;
    fn scoreboard(&self) -> &Scoreboard;
    fn scoreboard_mut(&mut self) -> &mut Scoreboard;
    fn ban_list_mut(&mut self) -> &mut BanList;
    fn whitelist_mut(&mut self) -> &mut Whitelist;
    fn operators_mut(&mut self) -> &mut OperatorList;
    /// Registration is owner-bound and there is deliberately no way to remove or replace
    /// another plugin's commands from the plugin surface.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    ///
    /// let mut host = LiveServerHost::new();
    /// let mut ctx = host.plugin_context("rogue");
    /// let _ = ctx.server().commands_mut();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    ///
    /// let mut host = LiveServerHost::new();
    /// let mut ctx = host.plugin_context("rogue");
    /// let _ = ctx.server().register_command(
    ///     "economy",
    ///     CommandSpec::new("pay"),
    ///     Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
    /// );
    /// ```
    fn register_command(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()>;
    fn register_command_with_completer(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()>;
    fn recipes_mut(&mut self) -> &mut RecipeRegistry;
    fn event_bus(&self) -> &EventBus;
    fn event_bus_mut(&mut self) -> &mut EventBus;
    fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler;
    fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler;
    fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler;
    fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler;
    fn dispatch_depth(&self) -> usize;
    fn enter_dispatch(&mut self) -> SdkResult<()>;
    fn exit_dispatch(&mut self);
}

/// Host-only registry mutation for plugin shutdown; plugins only ever receive [`ServerContext`].
///
/// Host owners are minted inside this crate, so nothing outside can name them:
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = CommandOwner::host();
/// ```
///
/// The generic service method is `Self: Sized` so this trait stays usable as `dyn PluginHost`.
pub trait CommandHost: ServerContext {
    fn commands_mut(&mut self) -> &mut CommandDispatcher;

    /// Registers a command owned by the host rather than by a plugin.
    fn register_host_command(
        &mut self,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        self.register_command(CommandOwner::host(), spec, handler)
    }

    /// Host-owned command registration with a tab completer; see [`Self::register_host_command`].
    fn register_host_command_with_completer(
        &mut self,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        self.register_command_with_completer(CommandOwner::host(), spec, handler, completer)
    }

    /// Registers a service owned by the host; a plugin cannot replace it by registering the same
    /// type, because the registry rejects a different owner.
    fn register_host_service<T: Send + Sync + 'static>(&mut self, service: Arc<T>) -> SdkResult<()>
    where
        Self: Sized,
    {
        self.services_mut().register(ServiceOwner::host(), service)
    }

    /// Removes every host-registered command, mirroring plugin teardown.
    fn unregister_host_commands(&mut self) -> usize {
        self.commands_mut().unregister_plugin(HOST_OWNER)
    }

    /// Removes every host-registered service, mirroring plugin teardown.
    fn unregister_host_services(&mut self) -> usize {
        self.services_mut().unregister_plugin(HOST_OWNER)
    }
}

/// Host-side surface the plugin manager drives; deliberately not implemented for mocks.
///
/// `cancel_plugin_tasks` is the scheduler twin of
/// [`FoliaHost::cancel_plugin`]: a host tears down every
/// task a plugin owns by name, while plugins can only cancel tasks authorised by their own
/// [`SchedulerOwner`].
pub trait PluginHost: ServerContext + CommandHost + FoliaHost {
    /// Drops every task registered under `name`, returning how many were removed.
    fn cancel_plugin_tasks(&mut self, name: &str) -> usize;

    /// Revokes every owner generation minted for `name`; tokens from before this call are stale.
    fn revoke_plugin_generations(&mut self, name: &str);
}

/// The mutex lets `MockServer` stay `Sync` even though ticking a task needs `&mut` on the
/// queue: concurrent callers take turns, and `Scheduler::schedule_without_server` callbacks are
/// `Send + Sync`, so the guarded `TestScheduler` is `Sync` too.
struct SharedTestScheduler(Mutex<TestScheduler>);

impl SharedTestScheduler {
    fn new() -> Self {
        Self(Mutex::new(TestScheduler::new()))
    }

    fn lock(&self) -> MutexGuard<'_, TestScheduler> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancel_plugin_tasks(&self, plugin: &str) -> usize {
        self.lock().cancel_plugin_tasks(plugin)
    }
}

impl DynScheduler for SharedTestScheduler {
    fn schedule_without_server(
        &mut self,
        owner: &SchedulerOwner,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
    ) -> SdkResult<TaskId> {
        Scheduler::schedule_without_server(&mut *self.lock(), owner, schedule, callback)
    }

    fn cancel(&mut self, owner: &SchedulerOwner, id: TaskId) -> SdkResult<()> {
        Scheduler::cancel(&mut *self.lock(), owner, id)
    }

    fn is_scheduled(&self, id: TaskId) -> bool {
        Scheduler::is_scheduled(&*self.lock(), id)
    }

    fn current_tick(&self) -> u64 {
        Scheduler::current_tick(&*self.lock())
    }
}

pub struct MockServer {
    worlds: BTreeMap<WorldId, MockWorld>,
    entity_ids: Arc<AtomicU64>,
    players: BTreeMap<PlayerId, MockPlayer>,
    offline_players: BTreeMap<PlayerId, MockOfflinePlayer>,
    permissions: Box<dyn PermissionProvider>,
    config: MemoryConfigStore,
    logger: RecordingLogger,
    data_dir: PathBuf,
    folia_handle: FoliaSchedulerHandle,
    retired_entities: Arc<Mutex<BTreeSet<EntityId>>>,
    scheduler: SharedTestScheduler,
    broadcasts: Vec<Component>,
    plugin_messages: Vec<(PlayerId, String, Vec<u8>)>,
}

impl Default for MockServer {
    fn default() -> Self {
        Self::new()
    }
}

impl MockServer {
    /// Builds a mock host whose permission provider is [`AllowAll`].
    ///
    /// That default is deliberate - most tests never touch permissions - but it is a trap for
    /// permission tests: a plugin's permission gate compiles, runs, and always allows, so a
    /// "denied" assertion goes false-green. Install a provider before asserting a denial:
    ///
    /// ```
    /// use sunrise_plugin_sdk::prelude::*;
    ///
    /// let mut server = MockServer::new();
    /// server.set_permission_provider(Box::new(DenyAll));
    /// // A populated MapPermissionProvider answers node by node instead of denying all.
    /// ```
    pub fn new() -> Self {
        Self {
            worlds: BTreeMap::new(),
            entity_ids: Arc::new(AtomicU64::new(1)),
            players: BTreeMap::new(),
            offline_players: BTreeMap::new(),
            permissions: Box::new(AllowAll),
            config: MemoryConfigStore::new(),
            logger: RecordingLogger::new(),
            data_dir: PathBuf::from("plugins"),
            folia_handle: FoliaSchedulerHandle::new(),
            retired_entities: Arc::new(Mutex::new(BTreeSet::new())),
            scheduler: SharedTestScheduler::new(),
            broadcasts: Vec::new(),
            plugin_messages: Vec::new(),
        }
    }

    /// Shares the host scheduler queue and retired-entity set; a bare `MockServer` queues submissions that only a host tick drains.
    pub(crate) fn with_folia_handle(
        handle: FoliaSchedulerHandle,
        retired_entities: Arc<Mutex<BTreeSet<EntityId>>>,
    ) -> Self {
        let mut server = Self::new();
        server.folia_handle = handle;
        server.retired_entities = retired_entities;
        server
    }

    /// Attaches `world` and renumbers any entity it already holds through the server-wide
    /// allocator, so ids are unique across worlds. Attach worlds before spawning if you need
    /// ids that stay stable.
    pub fn add_world(&mut self, mut world: MockWorld) {
        let id = world.id().clone();
        world.share_retired_entities(Arc::clone(&self.retired_entities));
        world.share_entity_ids(Arc::clone(&self.entity_ids));
        world.renumber_entities();
        self.worlds.insert(id, world);
    }

    /// Inserts a fresh empty world, rejecting an id that is already loaded.
    pub fn create_world(&mut self, id: &WorldId) -> SdkResult<()> {
        if self.worlds.contains_key(id) {
            return Err(SdkError::InvalidArgument(format!(
                "world already loaded: {id}"
            )));
        }
        self.add_world(MockWorld::new(id.clone()));
        Ok(())
    }

    /// Detaches a non-default world; the mock keeps no disk state, so unloading only drops it.
    pub fn unload_world(&mut self, id: &WorldId) -> SdkResult<bool> {
        if id.as_str().eq_ignore_ascii_case(DEFAULT_WORLD_ID) {
            return Ok(false);
        }
        Ok(self.worlds.remove(id).is_some())
    }

    /// Detaches a non-default world and its contents; the default overworld cannot be deleted.
    pub fn delete_world(&mut self, id: &WorldId) -> SdkResult<bool> {
        if id.as_str().eq_ignore_ascii_case(DEFAULT_WORLD_ID) {
            return Err(SdkError::InvalidArgument(
                "cannot delete the default overworld".to_owned(),
            ));
        }
        Ok(self.worlds.remove(id).is_some())
    }

    pub fn add_player(&mut self, player: MockPlayer) {
        self.players.insert(player.id(), player);
    }

    pub fn add_offline_player(&mut self, player: MockOfflinePlayer) {
        self.offline_players.insert(player.id(), player);
    }

    pub fn set_permission_provider(&mut self, provider: Box<dyn PermissionProvider>) {
        self.permissions = provider;
    }

    pub fn set_data_dir(&mut self, dir: impl Into<PathBuf>) {
        self.data_dir = dir.into();
    }

    pub fn config(&self) -> &MemoryConfigStore {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut MemoryConfigStore {
        &mut self.config
    }

    pub fn logger(&self) -> &RecordingLogger {
        &self.logger
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn permissions(&self) -> &dyn PermissionProvider {
        self.permissions.as_ref()
    }

    pub fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
        self.permissions.as_mut()
    }

    /// `ServerContext::offline_player` for the mock: registered offline players first, then online ones.
    pub fn offline_player(&self, id: PlayerId) -> Option<&dyn OfflinePlayer> {
        if let Some(player) = self.offline_players.get(&id) {
            return Some(player as &dyn OfflinePlayer);
        }
        self.players
            .get(&id)
            .map(|player| player as &dyn OfflinePlayer)
    }

    /// `ServerContext::offline_player_by_name` for the mock: ASCII case-insensitive, offline
    /// registrations win over online players with the same name.
    pub fn offline_player_by_name(&self, name: &str) -> Option<&dyn OfflinePlayer> {
        if let Some(player) = self
            .offline_players
            .values()
            .find(|player| player.name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
        {
            return Some(player as &dyn OfflinePlayer);
        }
        self.players
            .values()
            .find(|player| player.name().eq_ignore_ascii_case(name))
            .map(|player| player as &dyn OfflinePlayer)
    }

    /// Host handle: submissions are untagged, so disabling a plugin never withdraws them.
    pub fn folia_handle(&self) -> FoliaSchedulerHandle {
        self.folia_handle.clone()
    }

    pub fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
        &mut self.scheduler
    }

    pub fn tick_scheduler(&mut self, now: u64) -> usize {
        self.scheduler.lock().tick_at(now)
    }

    /// Host-only scheduler teardown by plugin name; `LiveServerHost` forwards
    /// [`PluginHost::cancel_plugin_tasks`] here.
    pub(crate) fn cancel_plugin_tasks(&mut self, name: &str) -> usize {
        self.scheduler.cancel_plugin_tasks(name)
    }

    pub fn broadcasts(&self) -> &[Component] {
        &self.broadcasts
    }

    /// Every plugin-channel payload sent through [`ServerContext::send_plugin_message`], in order.
    pub fn plugin_messages(&self) -> &[(PlayerId, String, Vec<u8>)] {
        &self.plugin_messages
    }

    /// Records a client-bound plugin-channel payload, rejecting offline recipients.
    pub fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        if !self.players.get(&player).is_some_and(|p| p.is_online()) {
            return Err(SdkError::InvalidArgument(format!(
                "no online player {player} for plugin channel {channel}"
            )));
        }
        self.plugin_messages
            .push((player, channel.to_owned(), data.to_vec()));
        Ok(())
    }

    pub fn mock_world(&self, id: &WorldId) -> Option<&MockWorld> {
        self.worlds.get(id)
    }

    pub(crate) fn player_by_entity(&self, id: EntityId) -> Option<PlayerId> {
        self.worlds
            .values()
            .find_map(|world| world.player_by_entity(id))
    }

    pub(crate) fn set_chunk_loaded(&mut self, id: &WorldId, chunk: ChunkPos, loaded: bool) {
        if let Some(world) = self.worlds.get_mut(id) {
            if loaded {
                world.load_chunk(chunk);
            } else {
                world.unload_chunk(chunk);
            }
        }
    }

    pub(crate) fn world_by_uuid(&self, uuid: WorldUuid) -> Option<WorldId> {
        self.worlds
            .iter()
            .find(|(_, world)| world.uuid() == uuid)
            .map(|(id, _)| id.clone())
    }

    pub fn mock_player(&self, id: PlayerId) -> Option<&MockPlayer> {
        self.players.get(&id)
    }
}

impl Server for MockServer {
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        let Some(world) = self.worlds.get_mut(id) else {
            return false;
        };
        f(world as &mut dyn World);
        true
    }

    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn ContainerWorld),
    ) -> bool {
        let Some(world) = self.worlds.get_mut(id) else {
            return false;
        };
        f(world as &mut dyn ContainerWorld);
        true
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.worlds.keys().cloned().collect()
    }

    fn online_players(&self) -> Vec<PlayerRef> {
        self.players
            .values()
            .filter(|player| player.is_online())
            .map(|player| PlayerRef::new(player.id(), player.name()))
            .collect()
    }

    fn with_player(&mut self, id: PlayerId, f: &mut dyn FnMut(&mut dyn Player)) -> bool {
        let Some(player) = self
            .players
            .get_mut(&id)
            .filter(|player| player.is_online())
        else {
            return false;
        };
        f(player as &mut dyn Player);
        true
    }

    fn player_by_name(&self, name: &str) -> Option<PlayerId> {
        self.players
            .iter()
            .find(|(_, player)| player.name().eq_ignore_ascii_case(name))
            .map(|(id, _)| *id)
    }

    fn online_player_ids(&self) -> Vec<PlayerId> {
        self.players
            .values()
            .filter(|player| player.is_online())
            .map(Player::id)
            .collect()
    }

    fn broadcast(&mut self, msg: &Component) {
        self.broadcasts.push(msg.clone());
        for player in self.players.values_mut() {
            if player.is_online() {
                player.send_component(msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::actor::{CommandActor, VecMessageSink};
    use crate::inventory::{Inventory, InventoryKind};
    use crate::item::MaterialId;
    use crate::live_host::LiveServerHost;
    use crate::plugin::CommandResult;
    use crate::spatial::{BlockPos, Location};
    use crate::world::BlockState;

    #[test]
    fn host_registers_and_tears_down_its_own_command() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        host.register_host_command(
            CommandSpec::new("sunrise").alias("sr"),
            Box::new(move |_ctx, _server, _sink| {
                counted.fetch_add(1, Ordering::SeqCst);
                CommandResult::Ok(Some("host".to_owned()))
            }),
        )?;

        let takeover = host.plugin_context("rogue").register_command(
            CommandSpec::new("sunrise"),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );
        assert!(matches!(takeover, Err(SdkError::PluginError(_))));

        let dispatcher = std::mem::take(host.commands_mut());
        let mut sink = VecMessageSink::new();
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut host, "/sr", &mut sink),
            Ok(CommandResult::Ok(Some("host".to_owned())))
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        *host.commands_mut() = dispatcher;
        assert_eq!(host.commands().command_count(), 1);
        assert_eq!(host.unregister_host_commands(), 1);
        assert_eq!(host.commands().command_count(), 0);
        Ok(())
    }

    #[test]
    fn host_registers_and_tears_down_its_own_service() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        host.register_host_service(Arc::new(7u32))?;
        assert_eq!(host.services().get::<u32>(), Some(Arc::new(7u32)));

        let replaced = host
            .plugin_context("rogue")
            .register_service(Arc::new(9u32));
        assert!(matches!(replaced, Err(SdkError::PluginError(_))));
        assert_eq!(host.services().get::<u32>(), Some(Arc::new(7u32)));

        assert_eq!(host.unregister_host_services(), 1);
        assert!(!host.services().contains::<u32>());
        Ok(())
    }

    #[test]
    fn mock_server_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<MockServer>();
    }

    #[test]
    fn default_world_guard_is_case_insensitive() -> SdkResult<()> {
        let mut server = MockServer::new();
        let mixed_case = WorldId::new("OverWorld")?;

        server.create_world(&mixed_case)?;
        assert!(
            !server.unload_world(&mixed_case)?,
            "the default overworld is never unloaded"
        );
        assert_eq!(server.worlds.len(), 1);
        assert!(matches!(
            server.delete_world(&mixed_case),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn mock_server_shares_injected_folia_queue() {
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::folia::{FoliaTaskTarget, TestFoliaScheduler};

        let mut sched = TestFoliaScheduler::new();
        let server = MockServer::with_folia_handle(sched.folia_handle(), sched.retired_entities());
        let hits = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&hits);
        assert!(
            server
                .folia_handle()
                .submit(
                    FoliaTaskTarget::Global,
                    Box::new(move |_ctx| {
                        counted.fetch_add(1, Ordering::SeqCst);
                    }),
                )
                .is_ok()
        );

        let mut host = crate::live_host::LiveServerHost::new();
        sched.tick_with(&mut host);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn offline_player_lookup_resolves_offline_online_and_unknown() -> SdkResult<()> {
        let mut server = MockServer::new();
        let world = WorldId::new("overworld")?;
        let dana = PlayerId::new(7);
        let carol = PlayerId::new(9);
        server.add_offline_player(MockOfflinePlayer::new(dana, Some("Dana".to_owned())));
        server.add_player(MockPlayer::new(
            carol,
            "Carol",
            Location::at(world, 0.0, 64.0, 0.0),
        ));

        // Offline registrations resolve by name, case-insensitively, and stay offline.
        assert_eq!(
            server.offline_player_by_name("dana").map(|p| p.id()),
            Some(dana)
        );
        assert_eq!(
            server.offline_player_by_name("DaNa").map(|p| p.is_online()),
            Some(false)
        );
        // Online players come back through the same handle, already online.
        assert_eq!(
            server.offline_player_by_name("carol").map(|p| p.id()),
            Some(carol)
        );
        assert_eq!(
            server.offline_player(carol).map(|p| (p.id(), p.name())),
            Some((carol, Some("Carol")))
        );
        assert_eq!(
            server
                .offline_player_by_name("Carol")
                .map(|p| p.is_online()),
            Some(true)
        );
        // Unknown names and ids are `None`, not an error.
        assert!(server.offline_player_by_name("nobody").is_none());
        assert!(server.offline_player(PlayerId::new(404)).is_none());
        Ok(())
    }

    #[test]
    fn mock_server_worlds_and_players() -> SdkResult<()> {
        let mut server = MockServer::new();
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        server.add_world(MockWorld::new(overworld.clone()));
        server.add_world(MockWorld::new(nether.clone()));

        assert_eq!(server.world_ids(), vec![nether.clone(), overworld.clone()]);
        let mut present = false;
        assert!(server.with_world(&overworld, &mut |_world| present = true));
        assert!(present);

        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        let mut result: SdkResult<()> = Ok(());
        assert!(server.with_world(&overworld, &mut |world| {
            result = world.set_block(BlockPos::new(0, 64, 0), stone.clone());
        }));
        result?;
        let mut block = None;
        assert!(server.with_world(&overworld, &mut |world| {
            block = Some(world.get_block(BlockPos::new(0, 64, 0)));
        }));
        assert_eq!(block, Some(stone));

        let p1 = PlayerId::new(1);
        let p2 = PlayerId::new(2);
        server.add_player(MockPlayer::new(
            p1,
            "Alice",
            Location::at(overworld.clone(), 0.0, 64.0, 0.0),
        ));
        server.add_player(MockPlayer::new(
            p2,
            "Bob",
            Location::at(overworld, 10.0, 64.0, 0.0),
        ));

        assert_eq!(server.player_by_name("alice"), Some(p1));
        assert_eq!(server.player_by_name("missing"), None);
        assert_eq!(server.online_player_ids(), vec![p1, p2]);
        assert_eq!(
            server.online_players(),
            vec![PlayerRef::new(p1, "Alice"), PlayerRef::new(p2, "Bob")]
        );

        assert!(server.with_player(p2, &mut |bob| {
            bob.kick(&Component::text("bye"));
        }));
        assert_eq!(server.online_player_ids(), vec![p1]);

        let mut reached_kicked = false;
        assert!(!server.with_player(p2, &mut |_bob| {
            reached_kicked = true;
        }));
        assert!(!reached_kicked);

        let announcement = Component::text("Hello server!");
        server.broadcast(&announcement);
        assert_eq!(server.broadcasts(), std::slice::from_ref(&announcement));
        assert_eq!(
            server.mock_player(p1).map(MockPlayer::sent_components),
            Some(std::slice::from_ref(&announcement))
        );
        assert_eq!(
            server.mock_player(p2).map(MockPlayer::sent_components),
            Some(&[][..])
        );
        Ok(())
    }

    #[test]
    fn mock_server_world_lifecycle_guards_duplicates_and_default_world() -> SdkResult<()> {
        let mut server = MockServer::new();
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        server.add_world(MockWorld::new(overworld.clone()));

        server.create_world(&nether)?;
        assert!(server.mock_world(&nether).is_some());
        assert!(matches!(
            server.create_world(&nether),
            Err(SdkError::InvalidArgument(_))
        ));

        assert!(server.unload_world(&nether)?);
        assert!(!server.unload_world(&nether)?);
        assert!(!server.unload_world(&overworld)?);
        assert!(server.mock_world(&overworld).is_some());

        server.create_world(&nether)?;
        assert!(server.delete_world(&nether)?);
        assert!(!server.delete_world(&nether)?);
        assert!(matches!(
            server.delete_world(&overworld),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(server.mock_world(&overworld).is_some());
        Ok(())
    }

    #[test]
    fn online_players_follow_the_documented_player_id_order() -> SdkResult<()> {
        let mut server = MockServer::new();
        let world = WorldId::new("overworld")?;
        for (raw, name) in [(9, "Nine"), (3, "Three"), (7, "Seven")] {
            server.add_player(MockPlayer::new(
                PlayerId::new(raw),
                name,
                Location::at(world.clone(), 0.0, 64.0, 0.0),
            ));
        }

        assert_eq!(
            server.online_players(),
            vec![
                PlayerRef::new(PlayerId::new(3), "Three"),
                PlayerRef::new(PlayerId::new(7), "Seven"),
                PlayerRef::new(PlayerId::new(9), "Nine"),
            ]
        );
        Ok(())
    }

    #[test]
    fn mock_server_offline_players_permissions_and_context() -> SdkResult<()> {
        use crate::permission::{MapPermissionProvider, Tristate};

        let mut server = MockServer::new();
        let alice = PlayerId::new(7);
        server.add_offline_player(MockOfflinePlayer::new(alice, Some("Alice".to_owned())));

        assert_eq!(
            server.offline_player(alice).map(|player| player.id()),
            Some(alice)
        );
        assert_eq!(
            server
                .offline_player_by_name("aLiCe")
                .and_then(|player| player.name()),
            Some("Alice")
        );
        assert!(server.offline_player(PlayerId::new(8)).is_none());
        assert!(server.offline_player_by_name("Nobody").is_none());

        assert!(server.permissions().has_permission(alice, "anything"));
        let mut perms = MapPermissionProvider::new();
        perms.set(alice, "sunrise.fly", Tristate::False);
        server.set_permission_provider(Box::new(perms));
        assert_eq!(
            server.permissions().check_permission(alice, "sunrise.fly"),
            Tristate::False
        );
        assert!(
            !server
                .permissions_mut()
                .has_permission(alice, "sunrise.fly")
        );

        assert_eq!(server.config().load_raw("missing.toml")?, None);
        assert_eq!(server.data_dir(), Path::new("plugins"));
        server.set_data_dir("srv/plugins");
        assert_eq!(server.data_dir(), Path::new("srv/plugins"));
        assert!(server.logger().entries().is_empty());
        assert!(server.folia_handle().is_empty());
        Ok(())
    }

    #[test]
    fn with_container_world_hands_out_the_container_capability() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let pos = BlockPos::new(4, 64, 4);
        let mut world = MockWorld::new(world_id.clone());
        world.set_container(pos, Inventory::new(InventoryKind::Chest(3)));
        let mut server = MockServer::new();
        server.add_world(world);

        let mut reached = false;
        assert!(server.with_container_world(&world_id, &mut |view| {
            reached = view.with_container(pos, &mut |inventory| {
                assert_eq!(inventory.kind(), InventoryKind::Chest(3));
            });
        }));
        assert!(
            reached,
            "the container capability must reach the stored chest"
        );

        let mut absent_called = false;
        assert!(
            !server.with_container_world(&WorldId::new("nowhere")?, &mut |_view| {
                absent_called = true;
            })
        );
        assert!(!absent_called, "an unknown world must not run the closure");
        Ok(())
    }
}
