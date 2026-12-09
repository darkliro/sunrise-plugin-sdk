use std::collections::BTreeMap;

use crate::admin::{BanList, OperatorList, Whitelist};
use crate::command::CommandDispatcher;
use crate::component::Component;
use crate::error::SdkResult;
use crate::event::EventBus;
use crate::feedback::FeedbackSink;
use crate::folia::{AsyncScheduler, EntityScheduler, GlobalRegionScheduler, RegionScheduler};
use crate::identity::{PlayerId, WorldId};
use crate::player::{MockPlayer, Player};
use crate::plugin::ServiceRegistry;
use crate::recipe::RecipeRegistry;
use crate::scheduler::{Scheduler, TaskHandle, TaskId, TaskSchedule};
use crate::scoreboard::Scoreboard;
use crate::world::{MockWorld, World};

pub const MAX_DISPATCH_DEPTH: usize = 16;

// Dyn-compatible mirror of `Scheduler` since `Scheduler::schedule` takes `impl Into<String>`.
pub trait DynScheduler {
    fn schedule(
        &mut self,
        plugin: &str,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send>,
    ) -> SdkResult<TaskId>;
    fn cancel(&mut self, id: TaskId) -> SdkResult<()>;
    fn cancel_plugin(&mut self, plugin: &str) -> usize;
    fn is_scheduled(&self, id: TaskId) -> bool;
    fn current_tick(&self) -> u64;
}

impl<S: Scheduler> DynScheduler for S {
    fn schedule(
        &mut self,
        plugin: &str,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send>,
    ) -> SdkResult<TaskId> {
        Scheduler::schedule(self, plugin, schedule, callback)
    }

    fn cancel(&mut self, id: TaskId) -> SdkResult<()> {
        Scheduler::cancel(self, id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        Scheduler::cancel_plugin(self, plugin)
    }

    fn is_scheduled(&self, id: TaskId) -> bool {
        Scheduler::is_scheduled(self, id)
    }

    fn current_tick(&self) -> u64 {
        Scheduler::current_tick(self)
    }
}

pub trait Server {
    fn world(&self, id: &WorldId) -> Option<&dyn World>;
    fn world_mut(&mut self, id: &WorldId) -> Option<&mut dyn World>;
    fn world_ids(&self) -> Vec<WorldId>;
    fn player(&self, id: PlayerId) -> Option<&dyn Player>;
    fn player_mut(&mut self, id: PlayerId) -> Option<&mut dyn Player>;
    fn player_by_name(&self, name: &str) -> Option<PlayerId>;
    fn online_player_ids(&self) -> Vec<PlayerId>;
    fn broadcast(&mut self, msg: &Component);
}

// Strictly object-safe server context passed to event handlers, Folia tasks, and plugins.
pub trait ServerContext {
    fn world(&self, id: &WorldId) -> Option<&dyn World>;
    fn world_mut(&mut self, id: &WorldId) -> Option<&mut dyn World>;
    fn world_ids(&self) -> Vec<WorldId>;
    fn player(&self, id: PlayerId) -> Option<&dyn Player>;
    fn player_mut(&mut self, id: PlayerId) -> Option<&mut dyn Player>;
    fn player_by_name(&self, name: &str) -> Option<PlayerId>;
    fn online_player_ids(&self) -> Vec<PlayerId>;
    fn broadcast(&mut self, msg: &Component);
    fn feedback_mut(&mut self) -> &mut dyn FeedbackSink;
    fn services(&self) -> &ServiceRegistry;
    fn services_mut(&mut self) -> &mut ServiceRegistry;
    fn scoreboard(&self) -> &Scoreboard;
    fn scoreboard_mut(&mut self) -> &mut Scoreboard;
    fn ban_list_mut(&mut self) -> &mut BanList;
    fn whitelist_mut(&mut self) -> &mut Whitelist;
    fn operators_mut(&mut self) -> &mut OperatorList;
    fn commands_mut(&mut self) -> &mut CommandDispatcher;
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

pub struct MockServer {
    worlds: BTreeMap<WorldId, MockWorld>,
    players: BTreeMap<PlayerId, MockPlayer>,
    broadcasts: Vec<Component>,
}

impl Default for MockServer {
    fn default() -> Self {
        Self::new()
    }
}

impl MockServer {
    pub fn new() -> Self {
        Self {
            worlds: BTreeMap::new(),
            players: BTreeMap::new(),
            broadcasts: Vec::new(),
        }
    }

    pub fn add_world(&mut self, world: MockWorld) {
        self.worlds.insert(world.id().clone(), world);
    }

    pub fn add_player(&mut self, player: MockPlayer) {
        self.players.insert(player.id(), player);
    }

    pub fn broadcasts(&self) -> &[Component] {
        &self.broadcasts
    }

    pub fn mock_world(&self, id: &WorldId) -> Option<&MockWorld> {
        self.worlds.get(id)
    }

    pub fn mock_player(&self, id: PlayerId) -> Option<&MockPlayer> {
        self.players.get(&id)
    }
}

impl Server for MockServer {
    fn world(&self, id: &WorldId) -> Option<&dyn World> {
        self.worlds.get(id).map(|w| w as &dyn World)
    }

    fn world_mut(&mut self, id: &WorldId) -> Option<&mut dyn World> {
        self.worlds.get_mut(id).map(|w| w as &mut dyn World)
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.worlds.keys().cloned().collect()
    }

    fn player(&self, id: PlayerId) -> Option<&dyn Player> {
        self.players.get(&id).map(|p| p as &dyn Player)
    }

    fn player_mut(&mut self, id: PlayerId) -> Option<&mut dyn Player> {
        self.players.get_mut(&id).map(|p| p as &mut dyn Player)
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
    use super::*;
    use crate::item::MaterialId;
    use crate::spatial::{BlockPos, Location};
    use crate::world::BlockState;

    #[test]
    fn mock_server_worlds_and_players() -> SdkResult<()> {
        let mut server = MockServer::new();
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        server.add_world(MockWorld::new(overworld.clone()));
        server.add_world(MockWorld::new(nether.clone()));

        assert_eq!(server.world_ids(), vec![nether.clone(), overworld.clone()]);
        assert!(server.world(&overworld).is_some());

        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        if let Some(world) = server.world_mut(&overworld) {
            world.set_block(BlockPos::new(0, 64, 0), stone.clone())?;
        }
        assert_eq!(
            server
                .world(&overworld)
                .map(|w| w.get_block(BlockPos::new(0, 64, 0))),
            Some(stone)
        );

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

        if let Some(bob) = server.player_mut(p2) {
            bob.kick(&Component::text("bye"));
        }
        assert_eq!(server.online_player_ids(), vec![p1]);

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
}
