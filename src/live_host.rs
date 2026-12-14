use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

use crate::admin::{BanList, BanType, OperatorList, Whitelist};
use crate::command::{CommandDispatcher, CommandHandler, CommandOwner, CommandSpec, TabCompleter};
use crate::component::Component;
use crate::config::ConfigStore;
use crate::entity::EntityId;
#[cfg(test)]
use crate::error::SdkError;
use crate::error::SdkResult;
use crate::event::{Cancellable, EventBus, EventOwner, EventPriority, SubscriptionId};
use crate::feedback::{BossBar, FeedbackSink, Particle, RecordingFeedbackSink, Sound, Title};
use crate::folia::{
    AsyncOnceTask, AsyncRepeatingTask, AsyncScheduler, EntityScheduler, FoliaHost, FoliaOwner,
    FoliaSchedulerHandle, FoliaTaskHandle, FoliaTaskId, GlobalRegionScheduler, OnceTask,
    RegionScheduler, RepeatingTask, TestFoliaScheduler, TickTaskCallback,
};
use crate::identity::{PlayerId, PlayerRef, WorldId};
use crate::lifecycle::{LifecycleEventManager, PluginLogger};
use crate::manager::PluginManager;
use crate::permission::PermissionProvider;
use crate::player::{OfflinePlayer, Player};
use crate::plugin::{ServiceOwner, ServiceRegistry};
use crate::recipe::RecipeRegistry;
use crate::scoreboard::Scoreboard;
use crate::server::{CommandHost, DynScheduler, MockServer, PluginHost, Server, ServerContext};
use crate::spatial::{ChunkPos, Location};
use crate::world::{ContainerWorld, World};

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
/// # Logging is the embedder's obligation
///
/// The `MockServer` this host owns answers `ServerContext::logger` with a
/// [`crate::lifecycle::RecordingLogger`]. That recorder is the **test and diagnostic default**:
/// it keeps entries in memory so tests can read them back, and it writes them nowhere. A real
/// host must supply its own [`PluginLogger`] - one that writes to the server console, the log
/// file, or a platform logger - because otherwise a plugin's ordinary `info` and `warn` lines
/// are invisible in production. Nothing in the SDK prints them on the host's behalf: the fault
/// reporter's stderr fallback only covers level-event faults and a logger that panicked.
///
/// `MockServer` fixes its logger at construction and exposes it as `&RecordingLogger`, so this
/// host has no setter to swap it. An embedder that wants operator-readable output implements
/// `ServerContext::logger` over its own [`PluginLogger`] rather than forwarding
/// `self.server().logger()`; that forwarding line is the only thing standing between the
/// reference wiring and real logs.
pub struct LiveServerHost {
    server: MockServer,
    feedback: RecordingFeedbackSink,
    runtime: PluginRuntime,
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
    /// [`PluginRuntime`]. An embedder that needs operator-visible plugin logs must route
    /// `ServerContext::logger` to its own [`PluginLogger`].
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
        }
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

    pub fn folia_owner<'a>(&self, plugin: &'a str) -> FoliaOwner<'a> {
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
            let _ = catch_unwind(AssertUnwindSafe(|| (entry.task)(self)));
        }

        for (id, mut task) in due_tasks {
            if self.runtime.folia.is_retired_target(task.target()) {
                self.runtime.folia.clear_task(id);
                if let Some(cb) = TestFoliaScheduler::take_retired_callback(task) {
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(self)));
                }
                continue;
            }
            if self.runtime.folia.is_cancelled_running(id) {
                self.runtime.folia.clear_task(id);
                continue;
            }
            match task.callback {
                TickTaskCallback::Once(cb) => {
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(self)));
                    self.runtime.folia.finish_once_task(id);
                }
                TickTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    let panicked =
                        catch_unwind(AssertUnwindSafe(|| cb(self, &mut handle))).is_err();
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

        for task in submitted {
            let id = task.id();
            if !self.runtime.folia.admits_submitted(&task) {
                self.runtime.folia.cancel_submitted(id);
                continue;
            }
            if self.runtime.folia.is_cancelled_running(id) {
                self.runtime.folia.clear_task(id);
                continue;
            }
            self.runtime.folia.begin_submitted(id);
            let _ = catch_unwind(AssertUnwindSafe(|| task.run(self)));
            self.runtime.folia.finish_once_task(id);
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
        self.feedback.show_boss_bar(player, bar);
    }
}

impl GlobalRegionScheduler for LiveServerHost {
    fn run(&mut self, owner: FoliaOwner<'_>, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run(&mut self.runtime.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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

    fn cancel(&mut self, owner: FoliaOwner<'_>, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as GlobalRegionScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl RegionScheduler for LiveServerHost {
    fn run(
        &mut self,
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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

    fn cancel(&mut self, owner: FoliaOwner<'_>, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as RegionScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl EntityScheduler for LiveServerHost {
    fn run(
        &mut self,
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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

    fn cancel(&mut self, owner: FoliaOwner<'_>, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as EntityScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl AsyncScheduler for LiveServerHost {
    fn run_now(&mut self, owner: FoliaOwner<'_>, task: AsyncOnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_now(&mut self.runtime.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: FoliaOwner<'_>,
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
        owner: FoliaOwner<'_>,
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

    fn cancel(&mut self, owner: FoliaOwner<'_>, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as AsyncScheduler>::cancel(&mut self.runtime.folia, owner, id)
    }
}

impl FoliaHost for LiveServerHost {
    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.runtime.folia.cancel_all_for_plugin(plugin)
    }
}

impl LiveServerBackend for LiveServerHost {}

impl CommandHost for LiveServerHost {
    fn commands_mut(&mut self) -> &mut CommandDispatcher {
        self.runtime.commands_mut()
    }
}

impl PluginHost for LiveServerHost {}

impl ServerContext for LiveServerHost {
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

    fn create_world(&mut self, world_id: &WorldId) -> SdkResult<()> {
        self.server.create_world(world_id)
    }

    fn unload_world(&mut self, world_id: &WorldId) -> SdkResult<bool> {
        self.server.unload_world(world_id)
    }

    fn delete_world(&mut self, world_id: &WorldId) -> SdkResult<bool> {
        self.server.delete_world(world_id)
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
        &mut self.feedback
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
        self.server.logger()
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::event::{EventPriority, dispatch_event_observe};
    use crate::folia::FoliaTaskTarget;
    use crate::pdc::NamespacedKey;
    use crate::scheduler::TaskSchedule;
    use crate::spatial::BlockPos;
    use crate::world::MockWorld;

    /// In v4 plugins, lifecycle handlers and every scheduler callback are `Send + Sync`, which is
    /// what makes the host shareable across threads instead of merely movable between them. The
    /// assertion below is the contract: dropping `Sync` from any stored callback fails the build.
    const _: fn() = || {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LiveServerHost>();
        assert_send_sync::<PluginRuntime>();
        assert_send_sync::<MockServer>();
        assert_send_sync::<EventBus>();
    };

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
            FoliaOwner::new("demo"),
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
            ctx.scheduler_mut().schedule(
                "demo",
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

        ServerContext::scheduler_mut(&mut host).cancel(id)?;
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

        ServerContext::create_world(&mut host, &nether)?;
        assert!(host.server().mock_world(&nether).is_some());
        assert_eq!(
            ServerContext::world_ids(&host),
            vec![nether.clone(), overworld.clone()]
        );
        assert!(matches!(
            ServerContext::create_world(&mut host, &nether),
            Err(SdkError::InvalidArgument(_))
        ));

        assert!(ServerContext::unload_world(&mut host, &nether)?);
        assert!(host.server().mock_world(&nether).is_none());
        assert!(!ServerContext::unload_world(&mut host, &nether)?);
        assert!(!ServerContext::unload_world(&mut host, &overworld)?);

        ServerContext::create_world(&mut host, &nether)?;
        assert!(ServerContext::delete_world(&mut host, &nether)?);
        assert!(!ServerContext::delete_world(&mut host, &nether)?);
        assert!(matches!(
            ServerContext::delete_world(&mut host, &overworld),
            Err(SdkError::InvalidArgument(_))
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
            FoliaOwner::new("demo"),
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
}
