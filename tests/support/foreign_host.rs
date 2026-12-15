//! A minimal `ServerContext + CommandHost + FoliaHost` host written from scratch.
//!
//! This is deliberately not `LiveServerHost` or `MockServer`: it exists to prove a downstream
//! host can implement the public integration seams itself, register host-owned commands and
//! services through `CommandHost`, dispatch a command, and tear both registries down again.
//! Worlds, players and plugin messaging are intentionally absent; commands and services are the
//! surface under test.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sunrise_plugin_sdk::actor::{CommandActor, MessageSink, VecMessageSink};
use sunrise_plugin_sdk::admin::{BanList, BanType, OperatorList, Whitelist};
use sunrise_plugin_sdk::capabilities::BatchHost;
use sunrise_plugin_sdk::command::{
    CommandDispatcher, CommandHandler, CommandOwner, CommandSpec, TabCompleter,
};
use sunrise_plugin_sdk::component::Component;
use sunrise_plugin_sdk::config::{ConfigStore, MemoryConfigStore};
use sunrise_plugin_sdk::entity::EntityId;
use sunrise_plugin_sdk::error::{SdkError, SdkResult};
use sunrise_plugin_sdk::event::EventBus;
use sunrise_plugin_sdk::feedback::{FeedbackSink, RecordingFeedbackSink};
use sunrise_plugin_sdk::folia::{
    AsyncOnceTask, AsyncRepeatingTask, AsyncScheduler, EntityScheduler, FoliaHost, FoliaOwner,
    FoliaSchedulerHandle, FoliaTaskId, GlobalRegionScheduler, OnceTask, RegionScheduler,
    RepeatingTask, TestFoliaScheduler,
};
use sunrise_plugin_sdk::identity::{PlayerId, PlayerRef, WorldId};
use sunrise_plugin_sdk::lifecycle::{PluginLogger, RecordingLogger};
use sunrise_plugin_sdk::permission::{AllowAll, PermissionProvider};
use sunrise_plugin_sdk::player::{OfflinePlayer, Player};
use sunrise_plugin_sdk::plugin::{ApiVersion, CommandResult, ServiceRegistry};
use sunrise_plugin_sdk::recipe::RecipeRegistry;
use sunrise_plugin_sdk::scheduler::TestScheduler;
use sunrise_plugin_sdk::scoreboard::Scoreboard;
use sunrise_plugin_sdk::server::{
    CommandHost, DynScheduler, MAX_DISPATCH_DEPTH, PluginHost, ServerContext,
};
use sunrise_plugin_sdk::spatial::ChunkPos;
use sunrise_plugin_sdk::world::World;

/// Bare host implementing every required seam with plain in-crate primitives.
pub struct ForeignHost {
    commands: CommandDispatcher,
    services: ServiceRegistry,
    event_bus: EventBus,
    scheduler: TestScheduler,
    folia: TestFoliaScheduler,
    feedback: RecordingFeedbackSink,
    permissions: AllowAll,
    config: MemoryConfigStore,
    logger: RecordingLogger,
    data_dir: PathBuf,
    scoreboard: Scoreboard,
    ban_list: BanList,
    whitelist: Whitelist,
    operators: OperatorList,
    recipes: RecipeRegistry,
    broadcasts: Vec<Component>,
    dispatch_depth: usize,
}

impl Default for ForeignHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ForeignHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            commands: CommandDispatcher::new(),
            services: ServiceRegistry::new(),
            event_bus: EventBus::new(),
            scheduler: TestScheduler::new(),
            folia: TestFoliaScheduler::new(),
            feedback: RecordingFeedbackSink::new(),
            permissions: AllowAll,
            config: MemoryConfigStore::new(),
            logger: RecordingLogger::new(),
            data_dir: PathBuf::from("foreign-host-data"),
            scoreboard: Scoreboard::new(),
            ban_list: BanList::new(BanType::Name),
            whitelist: Whitelist::new(false),
            operators: OperatorList::new(),
            recipes: RecipeRegistry::new(),
            broadcasts: Vec::new(),
            dispatch_depth: 0,
        }
    }

    #[must_use]
    pub fn commands(&self) -> &CommandDispatcher {
        &self.commands
    }

    #[must_use]
    pub fn broadcasts(&self) -> &[Component] {
        &self.broadcasts
    }

    /// Dispatches `line` as the console, temporarily lifting the dispatcher out so the command
    /// handler can borrow this host mutably.
    pub fn dispatch_command(
        &mut self,
        line: &str,
        sink: &mut dyn MessageSink,
    ) -> SdkResult<CommandResult> {
        let dispatcher = std::mem::take(&mut self.commands);
        let result = dispatcher.dispatch(&CommandActor::console(), self, line, sink);
        self.commands = dispatcher;
        result
    }
}

impl ServerContext for ForeignHost {
    fn with_world(&mut self, _id: &WorldId, _f: &mut dyn FnMut(&mut dyn World)) -> bool {
        false
    }

    /// This double has no batch engine, and saying so explicitly is what every host must do:
    /// the accessor has no default, so omitting it would not compile (see the `compile_fail`
    /// doctest on `ServerContext::batch_host`).
    fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
        None
    }

    fn chunk_world_host(
        &mut self,
    ) -> Option<&mut dyn sunrise_plugin_sdk::chunk_world::ChunkWorldHost> {
        None
    }

    fn display_host(&mut self) -> Option<&mut dyn sunrise_plugin_sdk::display::DisplayHost> {
        None
    }

    fn inventory_tx_host(
        &mut self,
    ) -> Option<&mut dyn sunrise_plugin_sdk::inventory_tx::InventoryTxHost> {
        None
    }

    fn network_host(&mut self) -> Option<&mut dyn sunrise_plugin_sdk::network::NetworkHost> {
        None
    }

    fn custom_entity_host(
        &mut self,
    ) -> Option<&mut dyn sunrise_plugin_sdk::custom_entity::CustomEntityHost> {
        None
    }

    fn effect_host(&mut self) -> Option<&mut dyn sunrise_plugin_sdk::effect::EffectHost> {
        None
    }

    fn hologram_host(&mut self) -> Option<&mut dyn sunrise_plugin_sdk::hologram::HologramHost> {
        None
    }

    fn player_by_entity(&self, _id: EntityId) -> Option<PlayerId> {
        None
    }

    fn is_primary_thread(&self) -> bool {
        true
    }

    fn tick_phase(&self) -> sunrise_plugin_sdk::server::TickPhase {
        sunrise_plugin_sdk::server::TickPhase::Idle
    }

    fn world_ids(&self) -> Vec<WorldId> {
        Vec::new()
    }

    fn online_players(&self) -> Vec<PlayerRef> {
        Vec::new()
    }

    fn with_player(&mut self, _id: PlayerId, _f: &mut dyn FnMut(&mut dyn Player)) -> bool {
        false
    }

    fn player_by_name(&self, _name: &str) -> Option<PlayerId> {
        None
    }

    fn online_player_ids(&self) -> Vec<PlayerId> {
        Vec::new()
    }

    fn offline_player(&self, _id: PlayerId) -> Option<&dyn OfflinePlayer> {
        None
    }

    fn offline_player_by_name(&self, _name: &str) -> Option<&dyn OfflinePlayer> {
        None
    }

    fn broadcast(&mut self, msg: &Component) {
        self.broadcasts.push(msg.clone());
    }

    fn feedback_mut(&mut self) -> &mut dyn FeedbackSink {
        &mut self.feedback
    }

    fn permissions(&self) -> &dyn PermissionProvider {
        &self.permissions
    }

    fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
        &mut self.permissions
    }

    fn config(&self) -> &dyn ConfigStore {
        &self.config
    }

    fn logger(&self) -> &dyn PluginLogger {
        &self.logger
    }

    fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn folia_handle(&self) -> FoliaSchedulerHandle {
        self.folia.folia_handle()
    }

    fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
        &mut self.scheduler
    }

    fn services(&self) -> &ServiceRegistry {
        &self.services
    }

    fn services_mut(&mut self) -> &mut ServiceRegistry {
        &mut self.services
    }

    fn scoreboard(&self) -> &Scoreboard {
        &self.scoreboard
    }

    fn scoreboard_mut(&mut self) -> &mut Scoreboard {
        &mut self.scoreboard
    }

    fn ban_list_mut(&mut self) -> &mut BanList {
        &mut self.ban_list
    }

    fn whitelist_mut(&mut self) -> &mut Whitelist {
        &mut self.whitelist
    }

    fn operators_mut(&mut self) -> &mut OperatorList {
        &mut self.operators
    }

    fn register_command(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        self.commands.register(owner, spec, handler)
    }

    fn register_command_with_completer(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        self.commands
            .register_with_completer(owner, spec, handler, completer)
    }

    fn recipes_mut(&mut self) -> &mut RecipeRegistry {
        &mut self.recipes
    }

    fn event_bus(&self) -> &EventBus {
        &self.event_bus
    }

    fn event_bus_mut(&mut self) -> &mut EventBus {
        &mut self.event_bus
    }

    fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler {
        &mut self.folia
    }

    fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler {
        &mut self.folia
    }

    fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler {
        &mut self.folia
    }

    fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler {
        &mut self.folia
    }

    fn dispatch_depth(&self) -> usize {
        self.dispatch_depth
    }

    fn enter_dispatch(&mut self) -> SdkResult<()> {
        if self.dispatch_depth >= MAX_DISPATCH_DEPTH {
            return Err(SdkError::PluginError(format!(
                "max event dispatch depth ({MAX_DISPATCH_DEPTH}) exceeded"
            )));
        }
        self.dispatch_depth += 1;
        Ok(())
    }

    fn exit_dispatch(&mut self) {
        self.dispatch_depth = self.dispatch_depth.saturating_sub(1);
    }
}

impl CommandHost for ForeignHost {
    fn commands_mut(&mut self) -> &mut CommandDispatcher {
        &mut self.commands
    }
}

impl FoliaHost for ForeignHost {
    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.folia.cancel_all_for_plugin(plugin)
    }
}

impl PluginHost for ForeignHost {
    fn cancel_plugin_tasks(&mut self, name: &str) -> usize {
        self.scheduler.cancel_plugin_tasks(name)
    }

    fn revoke_plugin_generations(&mut self, name: &str) {
        let _ = self.scheduler.cancel_plugin_tasks(name);
        let _ = self.folia.cancel_all_for_plugin(name);
    }
}

impl GlobalRegionScheduler for ForeignHost {
    fn run(&mut self, owner: &FoliaOwner, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run(&mut self.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run_delayed(
            &mut self.folia,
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
            &mut self.folia,
            owner,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as GlobalRegionScheduler>::cancel(&mut self.folia, owner, id)
    }
}

impl RegionScheduler for ForeignHost {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run(&mut self.folia, owner, world, chunk, task)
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
            &mut self.folia,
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
            &mut self.folia,
            owner,
            world,
            chunk,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as RegionScheduler>::cancel(&mut self.folia, owner, id)
    }
}

impl EntityScheduler for ForeignHost {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run(&mut self.folia, owner, entity, task, retired)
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
            &mut self.folia,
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
            &mut self.folia,
            owner,
            entity,
            delay,
            period,
            task,
            retired,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as EntityScheduler>::cancel(&mut self.folia, owner, id)
    }
}

impl AsyncScheduler for ForeignHost {
    fn run_now(&mut self, owner: &FoliaOwner, task: AsyncOnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_now(&mut self.folia, owner, task)
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_delayed(&mut self.folia, owner, delay, task)
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_at_fixed_rate(
            &mut self.folia,
            owner,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as AsyncScheduler>::cancel(&mut self.folia, owner, id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use sunrise_plugin_sdk::manager::{Plugin, PluginContext, PluginManager, PluginState};
    use sunrise_plugin_sdk::plugin::PluginMeta;

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct HostMarker {
        label: &'static str,
    }

    fn counted_handler(calls: Arc<AtomicUsize>) -> CommandHandler {
        Box::new(move |_ctx, server, sink| {
            calls.fetch_add(1, Ordering::SeqCst);
            server.broadcast(&Component::text("host"));
            sink.send_message("host");
            CommandResult::Ok(Some("host".to_owned()))
        })
    }

    struct CommandThief {
        meta: PluginMeta,
    }

    impl Plugin for CommandThief {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            ctx.register_command(
                CommandSpec::new("sunrise"),
                Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
            )
        }
    }

    struct ServiceThief {
        meta: PluginMeta,
    }

    impl Plugin for ServiceThief {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            ctx.register_service(Arc::new(HostMarker { label: "rogue" }))
        }
    }

    fn rogue_meta() -> PluginMeta {
        PluginMeta::new("rogue", "1.0.0").with_api_version(ApiVersion::new(8, 0))
    }

    #[test]
    fn command_dispatch_and_teardown_through_public_surface() -> SdkResult<()> {
        let mut host = ForeignHost::new();
        let calls = Arc::new(AtomicUsize::new(0));

        host.register_host_command(
            CommandSpec::new("sunrise").alias("sr"),
            counted_handler(Arc::clone(&calls)),
        )?;
        assert_eq!(host.commands().command_count(), 1);

        let mut sink = VecMessageSink::new();
        assert_eq!(
            host.dispatch_command("/sr", &mut sink)?,
            CommandResult::Ok(Some("host".to_owned()))
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(host.broadcasts().len(), 1);
        assert!(sink.messages().iter().any(|message| message == "host"));

        assert_eq!(host.unregister_host_commands(), 1);
        assert_eq!(host.commands().command_count(), 0);

        let mut sink = VecMessageSink::new();
        assert!(matches!(
            host.dispatch_command("/sr", &mut sink),
            Err(SdkError::CommandNotFound(_))
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn service_get_after_register_and_plugin_cannot_replace_it() -> SdkResult<()> {
        let mut host = ForeignHost::new();
        host.register_host_service(Arc::new(HostMarker { label: "host" }))?;

        let seen = host.services().get::<HostMarker>();
        assert_eq!(seen.as_deref(), Some(&HostMarker { label: "host" }));

        let mut manager = PluginManager::new();
        manager.register(Box::new(ServiceThief { meta: rogue_meta() }))?;
        let enabled = manager.enable_all(&mut host)?;
        assert!(enabled.is_empty());
        assert!(matches!(
            manager.state("rogue"),
            Some(PluginState::Failed(_))
        ));

        let seen = host.services().get::<HostMarker>();
        assert_eq!(seen.as_deref(), Some(&HostMarker { label: "host" }));

        assert_eq!(host.unregister_host_services(), 1);
        assert!(!host.services().contains::<HostMarker>());
        Ok(())
    }

    #[test]
    fn plugin_cannot_take_over_host_command() -> SdkResult<()> {
        let mut host = ForeignHost::new();
        let calls = Arc::new(AtomicUsize::new(0));
        host.register_host_command(
            CommandSpec::new("sunrise"),
            counted_handler(Arc::clone(&calls)),
        )?;

        let mut manager = PluginManager::new();
        manager.register(Box::new(CommandThief { meta: rogue_meta() }))?;
        let enabled = manager.enable_all(&mut host)?;
        assert!(enabled.is_empty());
        assert!(matches!(
            manager.state("rogue"),
            Some(PluginState::Failed(_))
        ));

        assert_eq!(host.commands().command_count(), 1);
        let mut sink = VecMessageSink::new();
        assert_eq!(
            host.dispatch_command("/sunrise", &mut sink)?,
            CommandResult::Ok(Some("host".to_owned()))
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

    /// `with_container_world` is defaulted, so a host written before 4.0.0 keeps compiling and
    /// reports "no container support" instead of gaining a required method.
    #[test]
    fn foreign_host_reports_no_container_capability() -> SdkResult<()> {
        let mut host = ForeignHost::new();
        let world = WorldId::new("overworld")?;
        let mut called = false;
        assert!(!host.with_container_world(&world, &mut |_view| called = true));
        assert!(!called);
        Ok(())
    }
}
