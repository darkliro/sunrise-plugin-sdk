//! The world-scoped server capability a level handler can borrow for one call.
//!
//! A [`LevelContext`](crate::level::LevelContext) is a read-only view: it answers questions
//! about the level an event fired in but has no server surface. `LevelContext::with_server`
//! offers a deliberately narrow way out of that view: broadcast, address players in the same
//! world, send plugin messages to them, and schedule work for that world. It cannot reach
//! another world, register commands, mutate blocks, or touch the event bus.
//!
//! The capability is *world-scoped by construction*. [`WorldServerState`] is created for one
//! [`WorldId`], stores only that world's players, and is the only state the provider can see.
//! There is no API that accepts a [`Location`](crate::spatial::Location) or a second world id,
//! so a handler cannot address a player outside its level even by guessing an id: unknown ids
//! are rejected exactly like offline ones, and the caller gets an error rather than a
//! cross-world send.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::identity::{PlayerId, PlayerRef, WorldId};
use crate::scheduler::TaskId;

/// Deferred level work. The callback receives a fresh capability scoped to the same world.
pub type LevelTask = Box<dyn FnMut(&mut dyn LevelServerContext) + Send + Sync>;

/// Narrow, world-scoped server capability offered to a level handler.
///
/// Everything here is confined to the world that produced the level view. `players_in_world`
/// only reports online players of that world; `send_component` and `send_plugin_message`
/// reject ids that are not online in it; `schedule` runs its callback against the same world.
/// The trait deliberately has no `with_world`, no command registration, no block mutation, and
/// no event-bus access.
///
/// Command registration is absent:
///
/// ```compile_fail
/// use sunrise_plugin_sdk::level::LevelServerContext;
/// use sunrise_plugin_sdk::prelude::*;
///
/// fn rogue(ctx: &mut dyn LevelServerContext, owner: CommandOwner<'_>, spec: CommandSpec) {
///     let _ = ctx.register_command(owner, spec, Box::new(|_, _, _| CommandResult::Ok(None)));
/// }
/// ```
///
/// Cross-world access is absent as well (there is no `with_world`):
///
/// ```compile_fail
/// use sunrise_plugin_sdk::level::LevelServerContext;
/// use sunrise_plugin_sdk::prelude::*;
///
/// fn rogue(ctx: &mut dyn LevelServerContext, other: &WorldId) {
///     let _ = ctx.with_world(other, &mut |_world| {});
/// }
/// ```
pub trait LevelServerContext {
    /// The one world this capability can affect.
    fn world_id(&self) -> &WorldId;

    /// Online players currently in this world, ordered by [`PlayerId`].
    fn players_in_world(&self) -> Vec<PlayerRef>;

    /// Sends `msg` to every online player in this world.
    fn broadcast(&mut self, msg: &Component);

    /// Sends `msg` to one player in this world.
    ///
    /// Returns [`SdkError::InvalidArgument`] when the player is offline or belongs to another
    /// world; the two cases are indistinguishable to the caller.
    fn send_component(&mut self, player: PlayerId, msg: &Component) -> SdkResult<()>;

    /// Sends one raw plugin-channel payload to a player in this world.
    ///
    /// Returns [`SdkError::InvalidArgument`] when the player is offline or belongs to another
    /// world.
    fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()>;

    /// Queues `task` for this world, at least `delay_ticks` ticks from now.
    ///
    /// The callback runs with a fresh capability for the same world. A delay of zero is
    /// rejected with [`SdkError::InvalidArgument`] so a callback cannot reschedule itself into
    /// the current tick and spin forever.
    fn schedule(&mut self, plugin: &str, delay_ticks: u64, task: LevelTask) -> SdkResult<TaskId>;
}

struct WorldServerPlayer {
    name: String,
    online: bool,
    sent_components: Vec<Component>,
}

struct ScheduledLevelTask {
    id: TaskId,
    plugin: String,
    due_tick: u64,
    callback: LevelTask,
}

/// Test-support world state behind [`TestLevelServer`].
///
/// Invariant: a `WorldServerState` is bound to one [`WorldId`] at construction and only ever
/// holds players of that world. Its constructors and `add_player` take no `Location` and no
/// world id, so there is no way to register a foreign player. `send_component` and
/// `send_plugin_message` therefore reject every id not present here, which is exactly the
/// "not online in this world" case the capability promises.
pub struct WorldServerState {
    world: WorldId,
    players: BTreeMap<PlayerId, WorldServerPlayer>,
    broadcasts: Vec<Component>,
    plugin_messages: Vec<(PlayerId, String, Vec<u8>)>,
    scheduled: Vec<ScheduledLevelTask>,
    next_task_id: u64,
    tick: u64,
}

impl WorldServerState {
    pub fn new(world: WorldId) -> Self {
        Self {
            world,
            players: BTreeMap::new(),
            broadcasts: Vec::new(),
            plugin_messages: Vec::new(),
            scheduled: Vec::new(),
            next_task_id: 1,
            tick: 0,
        }
    }

    pub fn world_id(&self) -> &WorldId {
        &self.world
    }

    /// Adds an online player of this world. Test setup only; the capability cannot call this.
    pub fn add_player(&mut self, id: PlayerId, name: impl Into<String>) {
        self.players.insert(
            id,
            WorldServerPlayer {
                name: name.into(),
                online: true,
                sent_components: Vec::new(),
            },
        );
    }

    /// Adds an offline player of this world. Test setup only.
    pub fn add_offline_player(&mut self, id: PlayerId, name: impl Into<String>) {
        self.players.insert(
            id,
            WorldServerPlayer {
                name: name.into(),
                online: false,
                sent_components: Vec::new(),
            },
        );
    }

    pub fn players_in_world(&self) -> Vec<PlayerRef> {
        self.players
            .iter()
            .filter(|(_, player)| player.online)
            .map(|(&id, player)| PlayerRef::new(id, player.name.clone()))
            .collect()
    }

    pub fn broadcast(&mut self, msg: &Component) {
        self.broadcasts.push(msg.clone());
        for player in self.players.values_mut().filter(|player| player.online) {
            player.sent_components.push(msg.clone());
        }
    }

    pub fn send_component(&mut self, player: PlayerId, msg: &Component) -> SdkResult<()> {
        if !self.players.get(&player).is_some_and(|state| state.online) {
            return Err(self.not_in_world(player));
        }
        if let Some(state) = self.players.get_mut(&player) {
            state.sent_components.push(msg.clone());
        }
        Ok(())
    }

    pub fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        if !self.players.get(&player).is_some_and(|state| state.online) {
            return Err(self.not_in_world(player));
        }
        self.plugin_messages
            .push((player, channel.to_owned(), data.to_vec()));
        Ok(())
    }

    pub fn schedule(
        &mut self,
        plugin: &str,
        delay_ticks: u64,
        callback: LevelTask,
    ) -> SdkResult<TaskId> {
        if delay_ticks == 0 {
            return Err(SdkError::InvalidArgument(
                "level task delay must be at least one tick".to_owned(),
            ));
        }
        let id = TaskId(self.next_task_id);
        self.next_task_id = self.next_task_id.saturating_add(1);
        self.scheduled.push(ScheduledLevelTask {
            id,
            plugin: plugin.to_owned(),
            due_tick: self.tick.saturating_add(delay_ticks),
            callback,
        });
        Ok(id)
    }

    /// Advances the clock and runs every task that became due, in `(due_tick, TaskId)` order.
    ///
    /// Tasks scheduled by a running callback are picked up in the same pass when their due tick
    /// has already been reached. A callback gets a [`WorldServerView`] over this state, so it
    /// can broadcast or schedule more work without re-locking.
    pub fn advance_ticks(&mut self, ticks: u64) -> usize {
        self.tick = self.tick.saturating_add(ticks);
        let mut ran = 0;
        loop {
            let next = self
                .scheduled
                .iter()
                .enumerate()
                .filter(|(_, task)| task.due_tick <= self.tick)
                .min_by_key(|(_, task)| (task.due_tick, task.id))
                .map(|(index, _)| index);
            let Some(index) = next else {
                break;
            };
            let mut task = self.scheduled.remove(index);
            let mut view = WorldServerView::new(self);
            (task.callback)(&mut view);
            ran += 1;
        }
        ran
    }

    pub const fn current_tick(&self) -> u64 {
        self.tick
    }

    pub fn broadcasts(&self) -> &[Component] {
        &self.broadcasts
    }

    pub fn plugin_messages(&self) -> &[(PlayerId, String, Vec<u8>)] {
        &self.plugin_messages
    }

    pub fn sent_components(&self, player: PlayerId) -> Option<&[Component]> {
        self.players
            .get(&player)
            .map(|state| state.sent_components.as_slice())
    }

    /// Pending `(task id, plugin, due tick)` entries, ordered by id.
    pub fn pending_tasks(&self) -> Vec<(TaskId, String, u64)> {
        self.scheduled
            .iter()
            .map(|task| (task.id, task.plugin.clone(), task.due_tick))
            .collect()
    }

    fn not_in_world(&self, player: PlayerId) -> SdkError {
        SdkError::InvalidArgument(format!(
            "player {player} is not online in world {}",
            self.world
        ))
    }
}

/// The per-call [`LevelServerContext`] a host lends to `LevelContext::with_server`.
///
/// It borrows the world state mutably for exactly the duration of the closure, so it cannot be
/// retained, moved to another thread, or used after the call returns.
pub struct WorldServerView<'a> {
    state: &'a mut WorldServerState,
}

impl<'a> WorldServerView<'a> {
    pub fn new(state: &'a mut WorldServerState) -> Self {
        Self { state }
    }

    pub fn state(&self) -> &WorldServerState {
        self.state
    }
}

impl LevelServerContext for WorldServerView<'_> {
    fn world_id(&self) -> &WorldId {
        self.state.world_id()
    }

    fn players_in_world(&self) -> Vec<PlayerRef> {
        self.state.players_in_world()
    }

    fn broadcast(&mut self, msg: &Component) {
        self.state.broadcast(msg);
    }

    fn send_component(&mut self, player: PlayerId, msg: &Component) -> SdkResult<()> {
        self.state.send_component(player, msg)
    }

    fn send_plugin_message(
        &mut self,
        player: PlayerId,
        channel: &str,
        data: &[u8],
    ) -> SdkResult<()> {
        self.state.send_plugin_message(player, channel, data)
    }

    fn schedule(&mut self, plugin: &str, delay_ticks: u64, task: LevelTask) -> SdkResult<TaskId> {
        self.state.schedule(plugin, delay_ticks, task)
    }
}

/// Test-support provider for [`LevelServerContext`] over shared [`WorldServerState`].
///
/// This is the reference host shape for tests: the level context owns (or shares) a
/// `TestLevelServer`, and `LevelContext::with_server` locks the state once for the duration of
/// the closure. No other lock is taken by the dispatch path, so a handler that broadcasts or
/// schedules work inside `with_server` cannot deadlock against the outer path.
///
/// Do not call `TestLevelServer::with_state` or `with_capability` again from inside a
/// capability closure: the state mutex is already held and `std::sync::Mutex` is not reentrant.
#[derive(Clone)]
pub struct TestLevelServer {
    state: Arc<Mutex<WorldServerState>>,
}

impl TestLevelServer {
    pub fn new(world: WorldId) -> Self {
        Self::from_state(WorldServerState::new(world))
    }

    pub fn from_state(state: WorldServerState) -> Self {
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// Shared handle for assertions and test setup.
    pub fn shared(&self) -> Arc<Mutex<WorldServerState>> {
        Arc::clone(&self.state)
    }

    /// Locks the state for test setup or inspection.
    pub fn with_state<R>(&self, f: impl FnOnce(&mut WorldServerState) -> R) -> R {
        let mut guard = lock_state(&self.state);
        f(&mut guard)
    }

    /// Locks the state once and offers it as a world-scoped capability.
    pub fn with_capability<R>(&self, f: impl FnOnce(&mut dyn LevelServerContext) -> R) -> R {
        let mut guard = lock_state(&self.state);
        let mut view = WorldServerView::new(&mut guard);
        f(&mut view)
    }
}

fn lock_state(state: &Mutex<WorldServerState>) -> MutexGuard<'_, WorldServerState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn test_level_server_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TestLevelServer>();
    }

    #[test]
    fn players_in_world_lists_only_online_players() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let server = TestLevelServer::new(world);
        let alice = PlayerId::new(1);
        let bob = PlayerId::new(2);
        server.with_state(|state| {
            state.add_player(alice, "Alice");
            state.add_offline_player(bob, "Bob");
        });

        assert_eq!(
            server.with_state(|state| state.players_in_world()),
            vec![PlayerRef::new(alice, "Alice")]
        );
        assert!(
            server
                .with_capability(|ctx| ctx.send_component(bob, &Component::text("hi")))
                .is_err()
        );
        assert!(
            server
                .with_capability(|ctx| ctx.send_plugin_message(bob, "sunrise:test", b"x"))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn broadcast_reaches_only_world_players() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let server = TestLevelServer::new(world);
        let alice = PlayerId::new(1);
        let bob = PlayerId::new(2);
        server.with_state(|state| {
            state.add_player(alice, "Alice");
            state.add_offline_player(bob, "Bob");
        });

        let message = Component::text("hello");
        server.with_capability(|ctx| ctx.broadcast(&message));

        assert_eq!(
            server.with_state(|state| state.sent_components(alice).map(|sent| sent.len())),
            Some(1)
        );
        assert_eq!(
            server.with_state(|state| state.sent_components(bob).map(|sent| sent.len())),
            Some(0)
        );
        assert_eq!(server.with_state(|state| state.broadcasts().len()), 1);
        Ok(())
    }

    #[test]
    fn scheduled_work_receives_the_same_world_capability() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let server = TestLevelServer::new(world);
        let seen = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&seen);
        let task = Box::new(move |ctx: &mut dyn LevelServerContext| {
            assert_eq!(ctx.world_id().as_str(), "overworld");
            counted.fetch_add(1, Ordering::SeqCst);
            ctx.broadcast(&Component::text("later"));
        });

        let id = server.with_capability(|ctx| ctx.schedule("alpha", 2, task))?;
        assert_eq!(server.with_state(|state| state.current_tick()), 0);
        assert_eq!(server.with_state(|state| state.pending_tasks().len()), 1);
        assert_eq!(server.with_state(|state| state.advance_ticks(1)), 0);
        assert_eq!(server.with_state(|state| state.advance_ticks(1)), 1);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        assert_eq!(server.with_state(|state| state.pending_tasks().len()), 0);
        assert_eq!(server.with_state(|state| state.broadcasts().len()), 1);
        assert_eq!(id.as_u64(), 1);
        Ok(())
    }

    #[test]
    fn zero_delay_is_rejected() -> SdkResult<()> {
        let server = TestLevelServer::new(WorldId::new("overworld")?);
        let outcome = server.with_capability(|ctx| ctx.schedule("alpha", 0, Box::new(|_| {})));
        assert!(matches!(outcome, Err(SdkError::InvalidArgument(_))));
        Ok(())
    }
}
