use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::admin::{BanList, BanType, OperatorList, Whitelist};
use crate::capabilities::{BatchHost, HostTeardownToken};
use crate::chunk_world::{
    ChunkTicketId, ChunkTicketOwner, ChunkWorldHost, PregenJobId, PregenRequest, PregenStatus,
    WorldCreateOptions,
};
use crate::command::{CommandDispatcher, CommandHandler, CommandOwner, CommandSpec, TabCompleter};
use crate::component::Component;
use crate::config::ConfigStore;
use crate::display::DisplayHost;
use crate::entity::EntityId;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::event::{Cancellable, EventBus, EventOwner, EventPriority, FaultRecord, SubscriptionId};
use crate::feedback::{BossBar, FeedbackSink, Particle, RecordingFeedbackSink, Sound, Title};
use crate::folia::{
    AsyncOnceTask, AsyncRepeatingTask, AsyncScheduler, EntityScheduler, FoliaHost, FoliaOwner,
    FoliaSchedulerHandle, FoliaTaskHandle, FoliaTaskId, GlobalRegionScheduler, OnceTask,
    RegionScheduler, RepeatingTask, TestFoliaScheduler, TickTaskCallback,
};
use crate::identity::{PlayerId, PlayerRef, WorldId};
use crate::inventory_tx::InventoryTxHost;
use crate::lifecycle::{LifecycleEventManager, PluginLogger};
use crate::manager::PluginManager;
use crate::network::NetworkHost;
use crate::permission::PermissionProvider;
use crate::player::{OfflinePlayer, Player};
use crate::plugin::{ServiceOwner, ServiceRegistry, owner_generation_ceiling};
use crate::recipe::RecipeRegistry;
use crate::scoreboard::Scoreboard;
use crate::server::{
    CommandHost, DynScheduler, MockServer, PluginHost, Server, ServerContext, TickPhase,
};
use crate::spatial::{ChunkPos, Location};
use crate::world::{ContainerWorld, MockWorld, World, WorldUuid};

pub trait LiveServerBackend:
    Server + FeedbackSink + GlobalRegionScheduler + RegionScheduler + EntityScheduler + AsyncScheduler
{
}

pub struct PluginRuntime {
    event_bus: EventBus,
    folia: TestFoliaScheduler,
    lifecycle: LifecycleEventManager,
    plugins: PluginManager,
    commands: CommandDispatcher,
    ban_list: BanList,
    whitelist: Whitelist,
    operators: OperatorList,
    recipes: RecipeRegistry,
    scoreboard: Scoreboard,
    services: ServiceRegistry,
}

impl Default for PluginRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRuntime {
    pub fn new() -> Self {
        Self {
            event_bus: EventBus::new(),
            folia: TestFoliaScheduler::new(),
            lifecycle: LifecycleEventManager::new(),
            plugins: PluginManager::new(),
            commands: CommandDispatcher::new(),
            ban_list: BanList::new(BanType::Name),
            whitelist: Whitelist::new(false),
            operators: OperatorList::new(),
            recipes: RecipeRegistry::new(),
            scoreboard: Scoreboard::new(),
            services: ServiceRegistry::new(),
        }
    }

    pub fn event_bus(&self) -> &EventBus {
        &self.event_bus
    }

    pub fn event_bus_mut(&mut self) -> &mut EventBus {
        &mut self.event_bus
    }

    pub fn folia(&self) -> &TestFoliaScheduler {
        &self.folia
    }

    pub fn folia_mut(&mut self) -> &mut TestFoliaScheduler {
        &mut self.folia
    }

    pub fn lifecycle(&self) -> &LifecycleEventManager {
        &self.lifecycle
    }

    pub fn lifecycle_mut(&mut self) -> &mut LifecycleEventManager {
        &mut self.lifecycle
    }

    pub fn plugins(&self) -> &PluginManager {
        &self.plugins
    }

    pub fn plugins_mut(&mut self) -> &mut PluginManager {
        &mut self.plugins
    }

    pub fn commands(&self) -> &CommandDispatcher {
        &self.commands
    }

    pub fn commands_mut(&mut self) -> &mut CommandDispatcher {
        &mut self.commands
    }

    pub fn ban_list(&self) -> &BanList {
        &self.ban_list
    }

    pub fn ban_list_mut(&mut self) -> &mut BanList {
        &mut self.ban_list
    }

    pub fn whitelist(&self) -> &Whitelist {
        &self.whitelist
    }

    pub fn whitelist_mut(&mut self) -> &mut Whitelist {
        &mut self.whitelist
    }

    pub fn operators(&self) -> &OperatorList {
        &self.operators
    }

    pub fn operators_mut(&mut self) -> &mut OperatorList {
        &mut self.operators
    }

    pub fn recipes(&self) -> &RecipeRegistry {
        &self.recipes
    }

    pub fn recipes_mut(&mut self) -> &mut RecipeRegistry {
        &mut self.recipes
    }

    pub fn scoreboard(&self) -> &Scoreboard {
        &self.scoreboard
    }

    pub fn scoreboard_mut(&mut self) -> &mut Scoreboard {
        &mut self.scoreboard
    }

    pub fn services(&self) -> &ServiceRegistry {
        &self.services
    }

    pub fn services_mut(&mut self) -> &mut ServiceRegistry {
        &mut self.services
    }

    pub fn dispatch_depth(&self) -> usize {
        self.event_bus.dispatch_depth()
    }

    /// Contained handler faults recorded on this runtime's bus (bounded, oldest first).
    pub fn faults(&self) -> Vec<FaultRecord> {
        self.event_bus.faults()
    }

    pub fn enter_dispatch(&mut self) -> SdkResult<()> {
        self.event_bus.enter_dispatch()
    }

    pub fn exit_dispatch(&mut self) {
        self.event_bus.exit_dispatch();
    }
}

/// Reference in-process host: a [`MockServer`] behind the full host surface, plus a
/// [`PluginRuntime`] and a recording [`RecordingFeedbackSink`].
///
/// # Logging and fault inspection are the embedder's obligations
///
/// Out of the box this host answers `ServerContext::logger` with the `MockServer`'s
/// [`crate::lifecycle::RecordingLogger`]. That recorder is the **test and diagnostic default**: it
/// keeps entries in memory so tests can read them back, and it writes nowhere. An operator sees
/// nothing that lands there.
///
/// A host that wants operator-readable plugin output injects a real [`PluginLogger`] with
/// [`LiveServerHost::with_logger`] (or [`LiveServerHost::set_logger`]) - for example a
/// [`crate::lifecycle::LineLogger`] over stdout, stderr, or a log file, or any platform logger.
/// The injected sink is what `ServerContext::logger` returns, so it is also what
/// `PluginContext::logger` and the contained-fault reporter write to; a plugin's `info`/`warn`
/// lines and the SDK's own fault lines then leave the process the same way. Bootstrap-time lines
/// use the same sink when the embedder hands the same [`Arc`] to
/// [`crate::lifecycle::BootstrapContext::new`]. [`LiveServerHost::clear_logger`] drops the
/// injection and puts the in-memory recorder back, so the default is never lost.
///
/// This seam sits on the host, not on [`MockServer`]: a bare `MockServer` still answers
/// `logger()` with its own recorder, and code that reads `server().logger()` (as the SDK's own
/// tests do) keeps seeing the recorder after an injection. Embedders register the sink once, at
/// wiring time, and hand the host out as a `&mut dyn ServerContext`.
///
/// Contained handler panics are reported through the same sink, and every recorded fault stays
/// readable afterwards through [`LiveServerHost::faults`] so an operator surface can list what
/// crashed without parsing the log.
pub struct LiveServerHost {
    server: MockServer,
    feedback: RecordingFeedbackSink,
    runtime: PluginRuntime,
    /// `None` forwards the `MockServer`'s recorder, so a default host behaves exactly as it did
    /// before injection existed. `Some` replaces only what `ServerContext::logger` returns.
    logger: Option<Arc<dyn PluginLogger>>,
    revoked_before: BTreeMap<String, u64>,
    chunk_tickets: BTreeMap<ChunkTicketId, (String, u64, WorldId, crate::spatial::ChunkPos)>,
    next_chunk_ticket: u64,
}

impl Default for LiveServerHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveServerHost {
    /// Builds the reference host with in-memory defaults: a [`MockServer`] whose
    /// [`crate::lifecycle::RecordingLogger`] is a test/diagnostic recorder rather than a
    /// production log sink (see the type-level note), a [`RecordingFeedbackSink`], and a fresh
    /// [`PluginRuntime`]. An embedder that needs operator-visible plugin logs injects a sink with
    /// [`LiveServerHost::with_logger`].
    pub fn new() -> Self {
        let runtime = PluginRuntime::new();
        let server = MockServer::with_folia_handle(
            runtime.folia().folia_handle(),
            runtime.folia().retired_entities(),
        );
        Self {
            server,
            feedback: RecordingFeedbackSink::new(),
            runtime,
            logger: None,
            revoked_before: BTreeMap::new(),
            chunk_tickets: BTreeMap::new(),
            next_chunk_ticket: 1,
        }
    }

    /// Routes `ServerContext::logger` to `logger`, replacing any previous injection.
    ///
    /// This is the host-level seam: plugins reach it through `PluginContext::logger`, and
    /// contained handler faults are reported through it. Pass an [`Arc`] so the embedder can
    /// keep writing to the same sink (and flush it) after the host has taken ownership; passing
    /// that same handle to [`crate::lifecycle::BootstrapContext::new`] routes bootstrap lines to
    /// it as well. Returns the sink it replaced, if any.
    pub fn set_logger(&mut self, logger: Arc<dyn PluginLogger>) -> Option<Arc<dyn PluginLogger>> {
        self.logger.replace(logger)
    }

    /// Builder form of [`LiveServerHost::set_logger`], for wiring a host in one expression.
    #[must_use]
    pub fn with_logger(mut self, logger: Arc<dyn PluginLogger>) -> Self {
        self.set_logger(logger);
        self
    }

    /// Drops the injected sink so `ServerContext::logger` forwards the `MockServer`'s in-memory
    /// recorder again. Returns the sink that was removed, if any.
    pub fn clear_logger(&mut self) -> Option<Arc<dyn PluginLogger>> {
        self.logger.take()
    }

    /// The sink plugins see right now: the injected logger, or the mock's recorder.
    pub fn plugin_logger(&self) -> &dyn PluginLogger {
        match self.logger.as_deref() {
            Some(logger) => logger,
            None => self.server.logger() as &dyn PluginLogger,
        }
    }

    /// Contained handler faults this host's event bus has recorded, oldest first.
    ///
    /// The runtime's bus keeps a bounded ring (64 records, oldest dropped on overflow) so a
    /// plugin that panics in a hot loop cannot grow host memory. Reading clones the ring and
    /// never clears it, so an operator surface can poll it without racing another reporter.
    /// Folia callback panics are contained by the host tick and are not event faults, so they do
    /// not appear here.
    pub fn faults(&self) -> Vec<FaultRecord> {
        self.runtime.event_bus().faults()
    }

    pub fn server(&self) -> &MockServer {
        &self.server
    }

    pub fn server_mut(&mut self) -> &mut MockServer {
        &mut self.server
    }

    pub fn feedback(&self) -> &RecordingFeedbackSink {
        &self.feedback
    }

    pub fn feedback_mut(&mut self) -> &mut RecordingFeedbackSink {
        &mut self.feedback
    }

    pub fn runtime(&self) -> &PluginRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut PluginRuntime {
        &mut self.runtime
    }

    pub fn event_bus(&self) -> &EventBus {
        self.runtime.event_bus()
    }

    pub fn event_bus_mut(&mut self) -> &mut EventBus {
        self.runtime.event_bus_mut()
    }

    /// Host-side owner minting for direct bus access; plugins get tokens from their context.
    pub fn event_owner<'a>(&self, plugin: &'a str) -> EventOwner<'a> {
        EventOwner::new(plugin)
    }

    pub fn service_owner<'a>(&self, plugin: &'a str) -> ServiceOwner<'a> {
        ServiceOwner::new(plugin)
    }

    pub fn folia_owner(&self, plugin: &str) -> FoliaOwner {
        FoliaOwner::new(plugin)
    }

    pub fn subscribe<E: 'static>(
        &mut self,
        plugin: &str,
        priority: EventPriority,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(plugin);
        self.event_bus_mut().subscribe(owner, priority, handler)
    }

    pub fn subscribe_cancellable<E: Cancellable + 'static>(
        &mut self,
        plugin: &str,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(plugin);
        self.event_bus_mut()
            .subscribe_cancellable(owner, priority, ignore_cancelled, handler)
    }

    pub fn folia(&self) -> &TestFoliaScheduler {
        self.runtime.folia()
    }

    pub fn folia_mut(&mut self) -> &mut TestFoliaScheduler {
        self.runtime.folia_mut()
    }

    pub fn lifecycle(&self) -> &LifecycleEventManager {
        self.runtime.lifecycle()
    }

    pub fn lifecycle_mut(&mut self) -> &mut LifecycleEventManager {
        self.runtime.lifecycle_mut()
    }

    pub fn plugins(&self) -> &PluginManager {
        self.runtime.plugins()
    }

    pub fn plugins_mut(&mut self) -> &mut PluginManager {
        self.runtime.plugins_mut()
    }

    pub fn commands(&self) -> &CommandDispatcher {
        self.runtime.commands()
    }

    pub fn commands_mut(&mut self) -> &mut CommandDispatcher {
        self.runtime.commands_mut()
    }

    pub fn ban_list(&self) -> &BanList {
        self.runtime.ban_list()
    }

    pub fn ban_list_mut(&mut self) -> &mut BanList {
        self.runtime.ban_list_mut()
    }

    pub fn whitelist(&self) -> &Whitelist {
        self.runtime.whitelist()
    }

    pub fn whitelist_mut(&mut self) -> &mut Whitelist {
        self.runtime.whitelist_mut()
    }

    pub fn operators(&self) -> &OperatorList {
        self.runtime.operators()
    }

    pub fn operators_mut(&mut self) -> &mut OperatorList {
        self.runtime.operators_mut()
    }

    pub fn recipes(&self) -> &RecipeRegistry {
        self.runtime.recipes()
    }

    pub fn recipes_mut(&mut self) -> &mut RecipeRegistry {
        self.runtime.recipes_mut()
    }

    pub fn scoreboard(&self) -> &Scoreboard {
        self.runtime.scoreboard()
    }

    pub fn scoreboard_mut(&mut self) -> &mut Scoreboard {
        self.runtime.scoreboard_mut()
    }

    pub fn services(&self) -> &ServiceRegistry {
        self.runtime.services()
    }

    pub fn services_mut(&mut self) -> &mut ServiceRegistry {
        self.runtime.services_mut()
    }

    pub fn tick_folia(&mut self) {
        let submitted = self.runtime.folia.folia_handle().drain();
        self.runtime.folia.begin_batch(&submitted);
        let (now, retired, due_tasks) = self.runtime.folia.drain_due_tick_tasks();

        for entry in retired {
            if !self
                .runtime
                .folia
                .generation_valid(&entry.plugin, entry.generation)
            {
                continue;
            }
            if self.runtime.folia.is_over_budget(&entry.plugin) {
                self.runtime.folia.record_skip(&entry.plugin);
                self.runtime.folia.defer_retired(entry);
                continue;
            }
            let plugin = entry.plugin.clone();
            let started = Instant::now();
            let _ = catch_unwind(AssertUnwindSafe(|| (entry.task)(self)));
            self.runtime.folia.record_run(&plugin, started.elapsed());
        }

        for (id, mut task) in due_tasks {
            let plugin = task.plugin().to_owned();
            if !self
                .runtime
                .folia
                .generation_valid(&plugin, task.generation())
            {
                self.runtime.folia.clear_task(id);
                continue;
            }
            if self.runtime.folia.is_over_budget(&plugin) {
                self.runtime.folia.record_skip(&plugin);
                self.runtime.folia.defer_tick_task(id, task, now);
                continue;
            }
            if self.runtime.folia.is_retired_target(task.target()) {
                self.runtime.folia.clear_task(id);
                if let Some(cb) = TestFoliaScheduler::take_retired_callback(task) {
                    let started = Instant::now();
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(self)));
                    self.runtime.folia.record_run(&plugin, started.elapsed());
                }
                continue;
            }
            if self.runtime.folia.is_cancelled_running(id) {
                self.runtime.folia.clear_task(id);
                continue;
            }
            match task.callback {
                TickTaskCallback::Once(cb) => {
                    let started = Instant::now();
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(self)));
                    self.runtime.folia.record_run(&plugin, started.elapsed());
                    self.runtime.folia.finish_once_task(id);
                }
                TickTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    let started = Instant::now();
                    let panicked =
                        catch_unwind(AssertUnwindSafe(|| cb(self, &mut handle))).is_err();
                    self.runtime.folia.record_run(&plugin, started.elapsed());
                    if panicked {
                        self.runtime.folia.clear_task(id);
                    } else {
                        task.callback = TickTaskCallback::Repeating(cb);
                        self.runtime
                            .folia
                            .finish_tick_task(id, task, now, handle.is_cancelled());
                    }
                }
            }
        }

        let mut deferred = Vec::new();
        for task in submitted {
            let id = task.id();
            let plugin = task.owner().map(str::to_owned);
            if !self.runtime.folia.admits_submitted(&task) {
                self.runtime.folia.cancel_submitted(id);
                continue;
            }
            if self.runtime.folia.is_cancelled_running(id) {
                self.runtime.folia.clear_task(id);
                continue;
            }
            if let Some(plugin) = plugin.as_deref()
                && self.runtime.folia.is_over_budget(plugin)
            {
                self.runtime.folia.record_skip(plugin);
                self.runtime.folia.clear_task(id);
                deferred.push(task);
                continue;
            }
            self.runtime.folia.begin_submitted(id);
            let started = Instant::now();
            let _ = catch_unwind(AssertUnwindSafe(|| task.run(self)));
            if let Some(plugin) = plugin.as_deref() {
                self.runtime.folia.record_run(plugin, started.elapsed());
            }
            self.runtime.folia.finish_once_task(id);
        }
        if !deferred.is_empty() {
            self.runtime.folia.folia_handle().requeue_front(deferred);
        }

        self.runtime.folia.finish_batch();
    }

    pub fn advance_folia(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.tick_folia();
        }
    }

    /// Host-only: advances the Bukkit-style scheduler to `now` and runs due tasks.
    pub fn tick_scheduler(&mut self, now: u64) -> usize {
        self.server.tick_scheduler(now)
    }
}

impl Server for LiveServerHost {
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        self.server.with_world(id, f)
    }

    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn ContainerWorld),
    ) -> bool {
        Server::with_container_world(&mut self.server, id, f)
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.server.world_ids()
    }

    fn online_players(&self) -> Vec<PlayerRef> {
        self.server.online_players()
    }

    fn with_player(&mut self, id: PlayerId, f: &mut dyn FnMut(&mut dyn Player)) -> bool {
        self.server.with_player(id, f)
    }

    fn player_by_name(&self, name: &str) -> Option<PlayerId> {
        self.server.player_by_name(name)
    }

    fn online_player_ids(&self) -> Vec<PlayerId> {
        self.server.online_player_ids()
    }

    fn broadcast(&mut self, msg: &Component) {
        self.server.broadcast(msg);
    }
}

impl FeedbackSink for LiveServerHost {
    fn send_action_bar(&mut self, player: PlayerId, text: &Component) {
        self.feedback.send_action_bar(player, text);
    }

    fn send_title(&mut self, player: PlayerId, title: &Title) {
        self.feedback.send_title(player, title);
    }

    fn play_sound(&mut self, player: PlayerId, sound: &Sound) {
        self.feedback.play_sound(player, sound);
    }

    fn spawn_particle(&mut self, location: &Location, particle: &Particle) {
        self.feedback.spawn_particle(location, particle);
    }

    fn show_boss_bar(&mut self, player: PlayerId, bar: &BossBar) {
        if let Some(display) = self.display_host()
            && display.show_boss_bar(player, bar).is_ok()
        {
            return;
        }
        self.feedback.show_boss_bar(player, bar);
    }
}

impl GlobalRegionScheduler for LiveServerHost {
    fn run(&mut self, owner: &FoliaOwner, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run(&mut self.runtime.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run_delayed(
            &mut self.runtime.folia,
            owner,
            delay,
            task,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run_at_fixed_rate(
            &mut self.runtime.folia,
            owner,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as GlobalRegionScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl RegionScheduler for LiveServerHost {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run(
            &mut self.runtime.folia,
            owner,
            world,
            chunk,
            task,
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run_delayed(
            &mut self.runtime.folia,
            owner,
            world,
            chunk,
            delay,
            task,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run_at_fixed_rate(
            &mut self.runtime.folia,
            owner,
            world,
            chunk,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as RegionScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl EntityScheduler for LiveServerHost {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run(
            &mut self.runtime.folia,
            owner,
            entity,
            task,
            retired,
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run_delayed(
            &mut self.runtime.folia,
            owner,
            entity,
            delay,
            task,
            retired,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        delay: u64,
        period: u64,
        task: RepeatingTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run_at_fixed_rate(
            &mut self.runtime.folia,
            owner,
            entity,
            delay,
            period,
            task,
            retired,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as EntityScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl AsyncScheduler for LiveServerHost {
    fn run_now(&mut self, owner: &FoliaOwner, task: AsyncOnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_now(&mut self.runtime.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_delayed(
            &mut self.runtime.folia,
            owner,
            delay,
            task,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_at_fixed_rate(
            &mut self.runtime.folia,
            owner,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as AsyncScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl FoliaHost for LiveServerHost {
    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.runtime.folia.cancel_all_for_plugin(plugin)
    }
}

impl LiveServerBackend for LiveServerHost {}

impl LiveServerHost {
    /// Drops every scheduler task registered under `name`, returning how many were removed.
    ///
    /// Host-only: a plugin reaches the scheduler through [`ServerContext::scheduler_mut`], which
    /// only offers the owner-bound calls. This is the method a [`PluginHost`] implementation
    /// delegates to when it has to tear a plugin down.
    pub fn cancel_plugin_tasks(&mut self, name: &str) -> usize {
        self.server.cancel_plugin_tasks(name)
    }
}

impl CommandHost for LiveServerHost {
    fn commands_mut(&mut self) -> &mut CommandDispatcher {
        self.runtime.commands_mut()
    }
}

impl PluginHost for LiveServerHost {
    fn cancel_plugin_tasks(&mut self, name: &str) -> usize {
        self.server.cancel_plugin_tasks(name)
    }

    fn revoke_plugin_generations(&mut self, name: &str) {
        self.revoked_before
            .insert(name.to_owned(), owner_generation_ceiling());
        let _ = self.server.cancel_plugin_tasks(name);
        let _ = self.runtime.folia_mut().cancel_all_for_plugin(name);
        self.chunk_tickets.retain(|_, entry| entry.0 != name);
    }
}

impl ServerContext for LiveServerHost {
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        self.server.with_world(id, f)
    }

    /// The reference host has no batch engine; a batch-capable host returns `Some` here.
    /// Explicit `None` is a declaration that this host considered the capability - a defaulted
    /// accessor would hide exactly that decision.
    fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
        None
    }

    fn chunk_world_host(&mut self) -> Option<&mut dyn ChunkWorldHost> {
        Some(self)
    }

    fn display_host(&mut self) -> Option<&mut dyn DisplayHost> {
        None
    }

    fn inventory_tx_host(&mut self) -> Option<&mut dyn InventoryTxHost> {
        None
    }

    fn network_host(&mut self) -> Option<&mut dyn NetworkHost> {
        None
    }

    fn custom_entity_host(&mut self) -> Option<&mut dyn crate::custom_entity::CustomEntityHost> {
        None
    }

    fn effect_host(&mut self) -> Option<&mut dyn crate::effect::EffectHost> {
        None
    }

    fn hologram_host(&mut self) -> Option<&mut dyn crate::hologram::HologramHost> {
        None
    }

    fn player_by_entity(&self, id: EntityId) -> Option<PlayerId> {
        self.server.player_by_entity(id)
    }

    fn is_primary_thread(&self) -> bool {
        true
    }

    fn tick_phase(&self) -> TickPhase {
        TickPhase::Idle
    }

    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn ContainerWorld),
    ) -> bool {
        Server::with_container_world(&mut self.server, id, f)
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.server.world_ids()
    }

    fn online_players(&self) -> Vec<PlayerRef> {
        self.server.online_players()
    }

    fn with_player(&mut self, id: PlayerId, f: &mut dyn FnMut(&mut dyn Player)) -> bool {
        self.server.with_player(id, f)
    }

    fn player_by_name(&self, name: &str) -> Option<PlayerId> {
        self.server.player_by_name(name)
    }

    fn online_player_ids(&self) -> Vec<PlayerId> {
        self.server.online_player_ids()
    }

    fn offline_player(&self, id: PlayerId) -> Option<&dyn OfflinePlayer> {
        self.server.offline_player(id)
    }

    fn offline_player_by_name(&self, name: &str) -> Option<&dyn OfflinePlayer> {
        self.server.offline_player_by_name(name)
    }

    fn broadcast(&mut self, msg: &Component) {
        self.server.broadcast(msg);
    }

    fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        self.server.send_plugin_message(player, channel, data)
    }

    fn feedback_mut(&mut self) -> &mut dyn FeedbackSink {
        self
    }

    fn permissions(&self) -> &dyn PermissionProvider {
        self.server.permissions()
    }

    fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
        self.server.permissions_mut()
    }

    fn config(&self) -> &dyn ConfigStore {
        self.server.config()
    }

    fn logger(&self) -> &dyn PluginLogger {
        self.plugin_logger()
    }

    fn data_dir(&self) -> &Path {
        self.server.data_dir()
    }

    fn folia_handle(&self) -> FoliaSchedulerHandle {
        self.server.folia_handle()
    }

    fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
        self.server.scheduler_mut()
    }

    fn services(&self) -> &ServiceRegistry {
        self.runtime.services()
    }

    fn services_mut(&mut self) -> &mut ServiceRegistry {
        self.runtime.services_mut()
    }

    fn scoreboard(&self) -> &Scoreboard {
        self.runtime.scoreboard()
    }

    fn scoreboard_mut(&mut self) -> &mut Scoreboard {
        self.runtime.scoreboard_mut()
    }

    fn ban_list_mut(&mut self) -> &mut BanList {
        self.runtime.ban_list_mut()
    }

    fn whitelist_mut(&mut self) -> &mut Whitelist {
        self.runtime.whitelist_mut()
    }

    fn operators_mut(&mut self) -> &mut OperatorList {
        self.runtime.operators_mut()
    }

    fn register_command(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        self.runtime
            .commands_mut()
            .register_for(owner.plugin(), spec, handler)
    }

    fn register_command_with_completer(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        self.runtime.commands_mut().register_for_with_completer(
            owner.plugin(),
            spec,
            handler,
            completer,
        )
    }

    fn recipes_mut(&mut self) -> &mut RecipeRegistry {
        self.runtime.recipes_mut()
    }

    fn event_bus(&self) -> &EventBus {
        self.runtime.event_bus()
    }

    fn event_bus_mut(&mut self) -> &mut EventBus {
        self.runtime.event_bus_mut()
    }

    fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler {
        &mut self.runtime.folia
    }

    fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler {
        &mut self.runtime.folia
    }

    fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler {
        &mut self.runtime.folia
    }

    fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler {
        &mut self.runtime.folia
    }

    fn dispatch_depth(&self) -> usize {
        self.runtime.dispatch_depth()
    }

    fn enter_dispatch(&mut self) -> SdkResult<()> {
        self.runtime.enter_dispatch()
    }

    fn exit_dispatch(&mut self) {
        self.runtime.exit_dispatch();
    }
}

impl LiveServerHost {
    fn owner_is_live(&self, plugin: &str, generation: u64) -> bool {
        self.revoked_before
            .get(plugin)
            .is_none_or(|cutoff| generation > *cutoff)
    }

    fn check_owner(&self, plugin: &str, generation: u64) -> SdkResult<()> {
        if self.owner_is_live(plugin, generation) {
            Ok(())
        } else {
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        }
    }
}

impl ChunkWorldHost for LiveServerHost {
    fn create_world(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        options: WorldCreateOptions,
    ) -> SdkResult<WorldUuid> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        if self.server.mock_world(world_id).is_some() {
            return Err(SdkError::InvalidArgument(format!(
                "world already loaded: {world_id}"
            )));
        }
        let mut world = MockWorld::new(world_id.clone());
        if let Some(uuid) = options.uuid {
            world = world.with_uuid(uuid);
        }
        let uuid = world.uuid();
        self.server.add_world(world);
        Ok(uuid)
    }

    fn load_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<WorldUuid> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        if self.server.mock_world(world_id).is_some() {
            return Err(SdkError::InvalidArgument(format!(
                "world already loaded: {world_id}"
            )));
        }
        let world = MockWorld::new(world_id.clone());
        let uuid = world.uuid();
        self.server.add_world(world);
        Ok(uuid)
    }

    fn unload_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        self.server.unload_world(world_id)
    }

    fn delete_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        self.server.delete_world(world_id)
    }

    fn world_uuid(&self, world_id: &WorldId) -> Option<WorldUuid> {
        self.server.mock_world(world_id).map(World::uuid)
    }

    fn world_id_by_uuid(&self, uuid: &WorldUuid) -> Option<WorldId> {
        self.server.world_by_uuid(*uuid)
    }

    fn with_world_by_uuid(&mut self, uuid: &WorldUuid, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        let Some(id) = self.server.world_by_uuid(*uuid) else {
            return false;
        };
        Server::with_world(&mut self.server, &id, f)
    }

    fn add_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        chunk: crate::spatial::ChunkPos,
    ) -> SdkResult<ChunkTicketId> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        if self.server.mock_world(world_id).is_none() {
            return Err(SdkError::InvalidArgument(format!(
                "chunk world {world_id} is not loaded"
            )));
        }
        let id = ChunkTicketId(self.next_chunk_ticket);
        self.next_chunk_ticket = self.next_chunk_ticket.saturating_add(1);
        self.chunk_tickets.insert(
            id,
            (
                owner.plugin_name().to_owned(),
                owner.generation(),
                world_id.clone(),
                chunk,
            ),
        );
        self.server.set_chunk_loaded(world_id, chunk, true);
        Ok(id)
    }

    fn remove_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        ticket: ChunkTicketId,
    ) -> SdkResult<()> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        let Some(entry) = self.chunk_tickets.get(&ticket) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown chunk ticket {}",
                ticket.0
            )));
        };
        if entry.0 != owner.plugin_name() || entry.1 != owner.generation() {
            return Err(SdkError::PermissionDenied {
                node: format!("chunk ticket {}", ticket.0),
            });
        }
        let Some((_, _, world, chunk)) = self.chunk_tickets.remove(&ticket) else {
            return Ok(());
        };
        let still_held = self
            .chunk_tickets
            .values()
            .any(|(_, _, other_world, other_chunk)| *other_world == world && *other_chunk == chunk);
        if !still_held {
            self.server.set_chunk_loaded(&world, chunk, false);
        }
        Ok(())
    }

    fn ticket_count(&self, owner: &ChunkTicketOwner) -> usize {
        self.chunk_tickets
            .values()
            .filter(|(plugin, generation, _, _)| {
                plugin == owner.plugin_name() && *generation == owner.generation()
            })
            .count()
    }

    fn is_chunk_generated(&self, world_id: &WorldId, chunk: crate::spatial::ChunkPos) -> bool {
        self.server
            .mock_world(world_id)
            .is_some_and(|world| <MockWorld as World>::is_chunk_loaded(world, chunk))
    }

    fn loaded_chunks(&self, world_id: &WorldId) -> Vec<crate::spatial::ChunkPos> {
        self.server
            .mock_world(world_id)
            .map(MockWorld::loaded_chunks)
            .unwrap_or_default()
    }

    fn start_pregen(
        &mut self,
        owner: &ChunkTicketOwner,
        _request: PregenRequest,
    ) -> SdkResult<PregenJobId> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        Err(SdkError::Schedule(ScheduleError::Unsupported))
    }

    fn cancel_pregen(&mut self, owner: &ChunkTicketOwner, _job: PregenJobId) -> SdkResult<()> {
        self.check_owner(owner.plugin_name(), owner.generation())?;
        Err(SdkError::Schedule(ScheduleError::Unsupported))
    }

    fn pregen_status(&self, _job: PregenJobId) -> Option<PregenStatus> {
        None
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.chunk_tickets.len();
        self.chunk_tickets.retain(|_, entry| entry.0 != plugin);
        before - self.chunk_tickets.len()
    }
}

/// The thread-safety contract, checked in every build rather than only under `cfg(test)`:
/// plugins, lifecycle handlers and scheduler callbacks are `Send + Sync`, so the host composes out
/// of thread-safe parts. Dropping `Sync` from any stored callback fails this compilation.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<LiveServerHost>();
    assert_send_sync::<PluginRuntime>();
    assert_send_sync::<MockServer>();
    assert_send_sync::<EventBus>();
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::event::{EventPriority, FaultPath, dispatch_event_observe};
    use crate::folia::FoliaTaskTarget;
    use crate::lifecycle::LogLevel;
    use crate::pdc::NamespacedKey;
    use crate::scheduler::{SchedulerOwner, TaskSchedule};
    use crate::spatial::BlockPos;
    use crate::world::MockWorld;

    /// Sink an embedder would supply: records `(level, plugin, message)` for assertions.
    struct CapturingLogger {
        lines: std::sync::Mutex<Vec<(LogLevel, String, String)>>,
    }

    impl CapturingLogger {
        fn new() -> Self {
            Self {
                lines: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn len(&self) -> usize {
            self.lock_lines().len()
        }

        fn take_lines(&self) -> Vec<(LogLevel, String, String)> {
            std::mem::take(&mut *self.lock_lines())
        }

        fn lock_lines(&self) -> std::sync::MutexGuard<'_, Vec<(LogLevel, String, String)>> {
            self.lines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }

    impl PluginLogger for CapturingLogger {
        fn log(&self, level: LogLevel, plugin: &str, message: &str) {
            self.lock_lines()
                .push((level, plugin.to_owned(), message.to_owned()));
        }
    }

    #[test]
    fn plugin_context_reaches_containers_through_the_scoped_view() -> SdkResult<()> {
        use crate::inventory::{Inventory, InventoryKind};

        let mut host = LiveServerHost::new();
        let world = WorldId::new("overworld")?;
        let pos = BlockPos::new(2, 3, 4);
        let mut world_view = MockWorld::new(world.clone());
        world_view.set_container(pos, Inventory::new(InventoryKind::Chest(1)));
        host.server_mut().add_world(world_view);

        // The path a plugin actually has: one `&mut dyn ServerContext`.
        let ctx: &mut dyn ServerContext = &mut host;
        let mut reached = false;
        assert!(ctx.with_container_world(&world, &mut |view| {
            reached = view.with_container(pos, &mut |inventory| {
                assert_eq!(inventory.kind(), InventoryKind::Chest(1));
            });
        }));
        assert!(
            reached,
            "a plugin must reach the container through ServerContext"
        );
        Ok(())
    }

    #[test]
    fn a_host_reference_can_be_shared_across_threads() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let host = LiveServerHost::new();
        let reads = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    // Only a `&LiveServerHost` crosses into each thread.
                    let _ = host.server().data_dir();
                    let _ = host.feedback().len();
                    reads.fetch_add(1, Ordering::Relaxed);
                });
            }
        });
        assert_eq!(reads.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn live_server_host_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LiveServerHost>();
        assert_send_sync::<PluginRuntime>();
        assert_send_sync::<MockServer>();
        assert_send_sync::<EventBus>();
    }

    #[test]
    fn live_server_host_is_object_safe_server_context() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let ctx: &mut dyn ServerContext = &mut host;
        assert_eq!(ctx.dispatch_depth(), 0);
        ctx.enter_dispatch()?;
        assert_eq!(ctx.dispatch_depth(), 1);
        ctx.exit_dispatch();
        assert_eq!(ctx.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn injected_logger_reaches_plugins_through_server_context() {
        let logger = Arc::new(CapturingLogger::new());
        let mut host = LiveServerHost::new().with_logger(logger.clone());

        // The plugin path: `PluginContext::logger` forwards `ServerContext::logger`.
        {
            let ctx = host.plugin_context("alpha");
            ctx.logger().info("alpha", "from the plugin context");
        }
        // The direct path a plugin's `&mut dyn ServerContext` uses.
        let ctx: &dyn ServerContext = &host;
        ctx.logger().warn("alpha", "from the server context");

        let lines = logger.take_lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].0, LogLevel::Info);
        assert_eq!(lines[0].1, "alpha");
        assert_eq!(lines[0].2, "from the plugin context");
        assert_eq!(lines[1].0, LogLevel::Warn);
        assert_eq!(lines[1].2, "from the server context");

        // The seam moved the sink instead of mirroring into it.
        assert!(host.server().logger().is_empty());
    }

    #[test]
    fn default_host_forwards_the_in_memory_recorder_and_restores_it_on_clear() {
        let logger = Arc::new(CapturingLogger::new());
        let mut host = LiveServerHost::new();

        host.plugin_logger().info("alpha", "default sink");
        assert_eq!(host.server().logger().len(), 1);

        let injected: Arc<dyn PluginLogger> = logger.clone();
        host.set_logger(logger.clone());
        host.plugin_logger().info("alpha", "injected sink");
        assert_eq!(logger.len(), 1);
        assert_eq!(
            host.server().logger().len(),
            1,
            "the in-memory recorder must not also see injected lines"
        );

        let previous = match host.clear_logger() {
            Some(previous) => previous,
            None => panic!("the injected logger must come back"),
        };
        assert!(Arc::ptr_eq(&previous, &injected));

        // Back to the default: the recorder answers again, and the accessor agrees.
        host.plugin_logger().info("alpha", "default again");
        assert_eq!(host.server().logger().len(), 2);
        assert_eq!(logger.len(), 1);
    }

    #[test]
    fn host_surfaces_contained_faults_and_reports_them_to_the_injected_logger() -> SdkResult<()> {
        struct Boom;

        let logger = Arc::new(CapturingLogger::new());
        let mut host = LiveServerHost::new().with_logger(logger.clone());
        host.subscribe("victim", EventPriority::Normal, |_: &mut Boom, _ctx| {
            panic!("listener exploded")
        });

        assert!(host.faults().is_empty());
        let mut event = Boom;
        dispatch_event_observe(&mut host, &mut event)?;

        let faults = host.faults();
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].plugin.as_ref(), "victim");
        assert_eq!(faults[0].path, FaultPath::Notification);
        assert_eq!(faults[0].event_name, std::any::type_name::<Boom>());
        assert!(faults[0].message.contains("listener exploded"));

        // Polling never clears the ring, so several operator surfaces can read it.
        assert_eq!(host.faults().len(), 1);
        assert_eq!(host.runtime().faults().len(), 1);

        // The ops path: the fault line left through the embedder's sink, not the stderr fallback.
        let lines = logger.take_lines();
        assert!(lines.iter().any(|(level, plugin, message)| {
            *level == LogLevel::Error
                && plugin == "victim"
                && message.contains("contained handler panic")
        }));
        Ok(())
    }

    #[test]
    fn live_server_host_tick_folia_enforces_tick_budget_and_telemetry() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        host.folia_mut()
            .set_tick_budget(crate::folia::TickBudget::new(
                Duration::from_micros(500),
                Duration::from_millis(1),
            ));
        let hot = FoliaOwner::new("hot");
        let cool = FoliaOwner::new("cool");
        let hot_hits = Arc::new(AtomicU32::new(0));
        let hot_second_hits = Arc::new(AtomicU32::new(0));
        let cool_hits = Arc::new(AtomicU32::new(0));
        let hot_submitted = Arc::new(AtomicU32::new(0));
        let cool_submitted = Arc::new(AtomicU32::new(0));

        let h = Arc::clone(&hot_hits);
        GlobalRegionScheduler::run_delayed(
            &mut host,
            &hot,
            1,
            Box::new(move |_| {
                std::thread::sleep(Duration::from_millis(3));
                h.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let h = Arc::clone(&hot_second_hits);
        GlobalRegionScheduler::run_delayed(
            &mut host,
            &hot,
            1,
            Box::new(move |_| {
                h.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let c = Arc::clone(&cool_hits);
        GlobalRegionScheduler::run_delayed(
            &mut host,
            &cool,
            1,
            Box::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let h = Arc::clone(&hot_submitted);
        host.folia()
            .folia_handle()
            .owned_by("hot", hot.generation())
            .submit(
                FoliaTaskTarget::Global,
                Box::new(move |_| {
                    h.fetch_add(1, Ordering::SeqCst);
                }),
            )?;
        let c = Arc::clone(&cool_submitted);
        host.folia()
            .folia_handle()
            .owned_by("cool", cool.generation())
            .submit(
                FoliaTaskTarget::Global,
                Box::new(move |_| {
                    c.fetch_add(1, Ordering::SeqCst);
                }),
            )?;

        host.tick_folia();
        assert_eq!(hot_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_second_hits.load(Ordering::SeqCst), 0);
        assert_eq!(cool_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_submitted.load(Ordering::SeqCst), 0);
        assert_eq!(cool_submitted.load(Ordering::SeqCst), 1);
        assert_eq!(host.folia().folia_handle().pending_len(), 1);
        assert!(host.folia().is_over_budget("hot"));
        let telemetry = host.folia().tick_budget_telemetry("hot");
        assert_eq!(telemetry.hard_overruns, 1);
        assert_eq!(telemetry.soft_overruns, 1);
        assert_eq!(telemetry.skipped_tasks, 2);
        assert!(telemetry.max_tick_nanos >= Duration::from_millis(1).as_nanos() as u64);

        host.tick_folia();
        assert_eq!(hot_second_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_submitted.load(Ordering::SeqCst), 1);
        assert_eq!(host.folia().folia_handle().pending_len(), 0);
        assert!(!host.folia().is_over_budget("hot"));
        Ok(())
    }

    #[test]
    fn live_server_host_tick_folia_dispatches_events() -> SdkResult<()> {
        struct Ping {
            count: u32,
        }

        let mut host = LiveServerHost::new();
        host.subscribe("demo", EventPriority::Normal, |e: &mut Ping, ctx| {
            e.count += 1;
            ctx.broadcast(&Component::text("pong"));
        });

        GlobalRegionScheduler::run(
            &mut host,
            &FoliaOwner::new("demo"),
            Box::new(|ctx| {
                let mut ping = Ping { count: 0 };
                let _ = dispatch_event_observe(ctx, &mut ping);
            }),
        )?;

        host.tick_folia();
        assert_eq!(host.server().broadcasts().len(), 1);
        Ok(())
    }

    #[test]
    fn context_folia_handle_submissions_from_thread_run_on_next_tick() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));
        let handle = host.folia_handle();

        let submitted = Arc::clone(&hits);
        let joined = std::thread::spawn(move || {
            handle.submit(
                FoliaTaskTarget::Global,
                Box::new(move |_ctx| {
                    submitted.fetch_add(1, Ordering::SeqCst);
                }),
            )
        });
        let id = match joined.join() {
            Ok(Ok(id)) => id,
            Ok(Err(err)) => panic!("folia submission failed: {err}"),
            Err(_) => panic!("folia submission thread panicked"),
        };

        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(host.folia().folia_handle().pending_len(), 1);

        host.tick_folia();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(host.folia().folia_handle().is_empty());

        host.tick_folia();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(host.folia().task_state(id), None);
        Ok(())
    }

    #[test]
    fn scheduler_tick_runs_registered_tasks_and_cancel_stops_them() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));

        let counted = Arc::clone(&hits);
        let id = {
            let ctx: &mut dyn ServerContext = &mut host;
            let owner = SchedulerOwner::new("demo");
            ctx.scheduler_mut().schedule_without_server(
                &owner,
                TaskSchedule::Repeating {
                    delay: 1,
                    period: 1,
                },
                Box::new(move |_handle| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            )?
        };

        assert_eq!(host.tick_scheduler(1), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(host.tick_scheduler(2), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        ServerContext::scheduler_mut(&mut host).cancel(&SchedulerOwner::new("demo"), id)?;
        assert_eq!(host.tick_scheduler(3), 0);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        Ok(())
    }

    #[test]
    fn world_lifecycle_create_unload_delete_through_server_context() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        host.server_mut()
            .add_world(MockWorld::new(overworld.clone()));

        let owner = host.plugin_context("demo").chunk_ticket_owner();
        let world = host
            .chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?;
        world.create_world(&owner, &nether, WorldCreateOptions::new())?;
        assert!(host.server().mock_world(&nether).is_some());
        assert_eq!(
            ServerContext::world_ids(&host),
            vec![nether.clone(), overworld.clone()]
        );
        assert!(matches!(
            host.chunk_world_host().map(|w| w.create_world(
                &owner,
                &nether,
                WorldCreateOptions::new()
            )),
            Some(Err(SdkError::InvalidArgument(_)))
        ));

        assert!(
            host.chunk_world_host()
                .map(|w| w.unload_world(&owner, &nether))
                .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?
        );
        assert!(host.server().mock_world(&nether).is_none());
        assert!(
            !host
                .chunk_world_host()
                .map(|w| w.unload_world(&owner, &nether))
                .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?
        );
        assert!(
            !host
                .chunk_world_host()
                .map(|w| w.unload_world(&owner, &overworld))
                .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?
        );

        host.chunk_world_host()
            .map(|w| w.create_world(&owner, &nether, WorldCreateOptions::new()))
            .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?;
        assert!(
            host.chunk_world_host()
                .map(|w| w.delete_world(&owner, &nether))
                .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?
        );
        assert!(
            !host
                .chunk_world_host()
                .map(|w| w.delete_world(&owner, &nether))
                .unwrap_or_else(|| Err(SdkError::Unsupported("chunk".to_owned())))?
        );
        assert!(matches!(
            host.chunk_world_host()
                .map(|w| w.delete_world(&owner, &overworld)),
            Some(Err(SdkError::InvalidArgument(_)))
        ));
        assert!(host.server().mock_world(&overworld).is_some());
        Ok(())
    }

    #[test]
    fn removing_entity_retires_its_folia_tasks_without_folia_mut() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let world_id = WorldId::new("overworld")?;
        host.server_mut()
            .add_world(MockWorld::new(world_id.clone()));

        let kind = NamespacedKey::minecraft("zombie")?;
        let location = Location::at(world_id.clone(), 0.5, 64.0, 0.5);
        let mut entity = None;
        let mut error = None;
        assert!(ServerContext::with_world(
            &mut host,
            &world_id,
            &mut |world| match world.spawn_entity(kind.clone(), location.clone()) {
                Ok(id) => entity = Some(id),
                Err(err) => error = Some(err),
            }
        ));
        if let Some(err) = error {
            return Err(err);
        }
        let entity = entity.ok_or_else(|| SdkError::PluginError("missing entity".to_owned()))?;

        let hits = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&hits);
        EntityScheduler::run_at_fixed_rate(
            &mut host,
            &FoliaOwner::new("demo"),
            entity,
            1,
            1,
            Box::new(move |_ctx, _handle| {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
            None,
        )?;

        host.tick_folia();
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let mut removed = false;
        assert!(ServerContext::with_world(
            &mut host,
            &world_id,
            &mut |world| removed = world.remove_entity(entity)
        ));
        assert!(removed);

        host.advance_folia(2);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn server_folia_handle_submissions_run_on_host_tick() {
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&hits);
        assert!(
            host.server()
                .folia_handle()
                .submit(
                    FoliaTaskTarget::Global,
                    Box::new(move |_ctx| {
                        counted.fetch_add(1, Ordering::SeqCst);
                    }),
                )
                .is_ok()
        );

        assert_eq!(hits.load(Ordering::SeqCst), 0);
        host.tick_folia();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn feedback_boss_bar_falls_back_when_display_host_is_none() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let player = PlayerId::new(42);
        let bar = BossBar::new(
            Component::text("Boss"),
            crate::feedback::BossBarColor::Red,
            crate::feedback::BossBarStyle::Progress,
            1.0,
        )?;
        assert!(ServerContext::display_host(&mut host).is_none());
        ServerContext::feedback_mut(&mut host).show_boss_bar(player, &bar);
        assert_eq!(host.feedback().events().len(), 1);
        Ok(())
    }
}
