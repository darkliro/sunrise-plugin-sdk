use std::time::Duration;

use crate::admin::{BanList, BanType, OperatorList, Whitelist};
use crate::command::CommandDispatcher;
use crate::component::Component;
use crate::entity::EntityId;
use crate::error::SdkResult;
use crate::event::EventBus;
use crate::feedback::{BossBar, FeedbackSink, Particle, RecordingFeedbackSink, Sound, Title};
use crate::folia::{
    AsyncScheduler, EntityScheduler, FoliaTaskId, GlobalRegionScheduler, OnceTask, RegionScheduler,
    RepeatingTask, TestFoliaScheduler,
};
use crate::identity::{PlayerId, WorldId};
use crate::lifecycle::LifecycleEventManager;
use crate::manager::PluginManager;
use crate::player::Player;
use crate::plugin::ServiceRegistry;
use crate::recipe::RecipeRegistry;
use crate::scoreboard::Scoreboard;
use crate::server::{DynScheduler, MockServer, Server};
use crate::spatial::{ChunkPos, Location};
use crate::world::World;

pub trait LiveServerBackend:
    Server + FeedbackSink + GlobalRegionScheduler + RegionScheduler + EntityScheduler + AsyncScheduler
{
}

pub struct LiveServerHost {
    server: MockServer,
    feedback: RecordingFeedbackSink,
    folia: TestFoliaScheduler,
    lifecycle: LifecycleEventManager,
    plugins: PluginManager,
    commands: CommandDispatcher,
    ban_list: BanList,
    whitelist: Whitelist,
    operators: OperatorList,
    recipes: RecipeRegistry,
    scoreboard: Scoreboard,
}

impl Default for LiveServerHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveServerHost {
    pub fn new() -> Self {
        Self {
            server: MockServer::new(),
            feedback: RecordingFeedbackSink::new(),
            folia: TestFoliaScheduler::new(),
            lifecycle: LifecycleEventManager::new(),
            plugins: PluginManager::new(),
            commands: CommandDispatcher::new(),
            ban_list: BanList::new(BanType::Name),
            whitelist: Whitelist::new(false),
            operators: OperatorList::new(),
            recipes: RecipeRegistry::new(),
            scoreboard: Scoreboard::new(),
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
}

impl Server for LiveServerHost {
    fn world(&self, id: &WorldId) -> Option<&dyn World> {
        self.server.world(id)
    }

    fn world_mut(&mut self, id: &WorldId) -> Option<&mut dyn World> {
        self.server.world_mut(id)
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.server.world_ids()
    }

    fn player(&self, id: PlayerId) -> Option<&dyn Player> {
        self.server.player(id)
    }

    fn player_mut(&mut self, id: PlayerId) -> Option<&mut dyn Player> {
        self.server.player_mut(id)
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

    fn event_bus(&self) -> &EventBus {
        self.server.event_bus()
    }

    fn event_bus_mut(&mut self) -> &mut EventBus {
        self.server.event_bus_mut()
    }

    fn services(&self) -> &ServiceRegistry {
        self.server.services()
    }

    fn services_mut(&mut self) -> &mut ServiceRegistry {
        self.server.services_mut()
    }

    fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
        self.server.scheduler_mut()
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
    fn run(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run(&mut self.folia, plugin, task)
    }

    fn run_delayed(&mut self, plugin: &str, delay: u64, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run_delayed(
            &mut self.folia,
            plugin,
            delay,
            task,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as GlobalRegionScheduler>::run_at_fixed_rate(
            &mut self.folia,
            plugin,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as GlobalRegionScheduler>::cancel(&mut self.folia, id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        <TestFoliaScheduler as GlobalRegionScheduler>::cancel_plugin(&mut self.folia, plugin)
    }
}

impl RegionScheduler for LiveServerHost {
    fn run(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run(&mut self.folia, plugin, world, chunk, task)
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run_delayed(
            &mut self.folia,
            plugin,
            world,
            chunk,
            delay,
            task,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as RegionScheduler>::run_at_fixed_rate(
            &mut self.folia,
            plugin,
            world,
            chunk,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as RegionScheduler>::cancel(&mut self.folia, id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        <TestFoliaScheduler as RegionScheduler>::cancel_plugin(&mut self.folia, plugin)
    }
}

impl EntityScheduler for LiveServerHost {
    fn run(
        &mut self,
        plugin: &str,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run(&mut self.folia, plugin, entity, task, retired)
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run_delayed(
            &mut self.folia,
            plugin,
            entity,
            delay,
            task,
            retired,
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        entity: EntityId,
        delay: u64,
        period: u64,
        task: RepeatingTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as EntityScheduler>::run_at_fixed_rate(
            &mut self.folia,
            plugin,
            entity,
            delay,
            period,
            task,
            retired,
        )
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as EntityScheduler>::cancel(&mut self.folia, id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        <TestFoliaScheduler as EntityScheduler>::cancel_plugin(&mut self.folia, plugin)
    }
}

impl AsyncScheduler for LiveServerHost {
    fn run_now(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_now(&mut self.folia, plugin, task)
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        delay: Duration,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_delayed(&mut self.folia, plugin, delay, task)
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Duration,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        <TestFoliaScheduler as AsyncScheduler>::run_at_fixed_rate(
            &mut self.folia,
            plugin,
            delay,
            period,
            task,
        )
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        <TestFoliaScheduler as AsyncScheduler>::cancel(&mut self.folia, id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        <TestFoliaScheduler as AsyncScheduler>::cancel_plugin(&mut self.folia, plugin)
    }
}

impl LiveServerBackend for LiveServerHost {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::FeedbackEvent;
    use crate::lifecycle::LifecyclePhase;
    use crate::player::MockPlayer;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn accept_backend(_backend: &mut dyn LiveServerBackend) {}

    #[test]
    fn live_server_host_implements_unified_backend() {
        let mut host = LiveServerHost::new();
        accept_backend(&mut host);

        let Ok(world) = WorldId::new("world") else {
            panic!("valid world id");
        };
        let player_id = PlayerId::new(1);
        host.server_mut().add_player(MockPlayer::new(
            player_id,
            "Steve",
            Location::new(world, 0.0, 64.0, 0.0, 0.0, 0.0),
        ));
        assert_eq!(host.player_by_name("Steve"), Some(player_id));

        let msg = Component::text("hello");
        host.broadcast(&msg);
        assert_eq!(host.server().broadcasts(), std::slice::from_ref(&msg));

        host.send_action_bar(player_id, &msg);
        assert_eq!(
            host.feedback().events(),
            &[FeedbackEvent::ActionBar {
                player: player_id,
                text: msg,
            }]
        );
    }

    #[test]
    fn live_server_host_schedules_folia_and_lifecycle_work() {
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicUsize::new(0));

        let h1 = hits.clone();
        let task_id = <LiveServerHost as GlobalRegionScheduler>::run(
            &mut host,
            "core",
            Box::new(move || {
                h1.fetch_add(1, Ordering::SeqCst);
            }),
        );
        assert!(task_id.is_ok());

        host.folia_mut().tick();
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let h2 = hits.clone();
        host.lifecycle_mut().register_handler(
            LifecyclePhase::Reload,
            "core",
            Box::new(move || {
                h2.fetch_add(10, Ordering::SeqCst);
                Ok(())
            }),
        );
        assert_eq!(host.lifecycle_mut().fire(LifecyclePhase::Reload), Ok(1));
        assert_eq!(hits.load(Ordering::SeqCst), 11);
    }
}
