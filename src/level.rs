//! The read-only level view a level-scoped event handler receives.
//!
//! Deliberately narrow: it can answer questions about the level an event fired in but cannot
//! write blocks, run commands, or schedule tasks on its own. A host backed by a live server can
//! opt into [`LevelContext::with_server`], which lends a world-scoped [`LevelServerContext`]
//! for messages and deferred work. A narrow host returns `false` from the default and never
//! calls the closure. Hosts implement it for the duration of one dispatch.

pub use crate::level_server::{LevelServerContext, LevelTask, TestLevelServer, WorldServerState};

use std::any::TypeId;

use crate::environment::{Difficulty, GameRuleValue, WeatherState, WorldBorder};
use crate::error::SdkResult;
use crate::event::EventBus;
use crate::identity::WorldId;
use crate::panic::record_fault;
use crate::spatial::BlockPos;
use crate::world::BlockState;

pub trait LevelContext {
    fn world_id(&self) -> &WorldId;
    /// The block at `pos`, or `None` while that chunk is not loaded.
    fn block(&self, pos: BlockPos) -> Option<BlockState>;
    fn is_chunk_loaded(&self, pos: BlockPos) -> bool;
    /// `getHeight(WORLD_SURFACE, x, z)`: one above the column's highest non-air block.
    fn highest_block_y(&self, x: i32, z: i32) -> i32;
    /// `Level.getDayTime`.
    fn time(&self) -> i64;
    /// `Level.getGameTime`.
    fn full_time(&self) -> i64;
    fn weather(&self) -> WeatherState;
    fn difficulty(&self) -> Difficulty;
    fn game_rule(&self, rule: &str) -> Option<GameRuleValue>;
    /// The border when the host exposes it; a narrow host may omit it.
    fn world_border(&self) -> Option<WorldBorder>;
    fn biome(&self, pos: BlockPos) -> Option<&str>;

    /// Runs `f` with a world-scoped server capability for this level, returning `false` and not
    /// calling `f` when the host has no server behind the level view.
    ///
    /// Borrow source: the capability is reborrowed from the host state owned by `self`, the same
    /// exclusive borrow the dispatcher already holds; it is not a fresh handle and cannot
    /// outlive the call. The closure argument is call-scoped
    /// (`for<'call> FnMut(&'call mut dyn LevelServerContext)`), and `self` stays mutably
    /// borrowed while `f` runs, so the level view is inaccessible inside the closure and the
    /// capability cannot be stored. The host must source it from the world this level belongs
    /// to and must not alias that world's mutable state; it also must not hold a lock that `f`
    /// needs, because `with_server` runs synchronously on the handler's thread.
    ///
    /// Re-entrant with dispatch: a handler may call this at any depth. Nested `with_server` on
    /// the same level is impossible because it needs `&mut self` again. The default returns
    /// `false` without calling `f` and without allocating; a host opts in only when its level
    /// view is backed by a live server.
    fn with_server(&mut self, _f: &mut dyn FnMut(&mut dyn LevelServerContext)) -> bool {
        false
    }
}

struct LevelDispatchGuard<'a>(&'a EventBus);

impl Drop for LevelDispatchGuard<'_> {
    fn drop(&mut self) {
        self.0.exit_dispatch();
    }
}

/// Dispatches a level-scoped event to its subscribers, sharing the recursion budget with
/// server-context dispatch.
///
/// Level listeners are a notification path: each handler is wrapped in `catch_unwind`, a fault is
/// counted and reported (level dispatch has no plugin logger, so it goes straight to stderr), and
/// the remaining siblings still run. The guard still resets depth on the way out.
pub fn dispatch_level_event<E: 'static>(
    bus: &EventBus,
    level: &mut dyn LevelContext,
    event: &mut E,
) -> SdkResult<()> {
    bus.enter_dispatch()?;
    let _guard = LevelDispatchGuard(bus);
    let Some(handlers) = bus.snapshot_level(TypeId::of::<E>()) else {
        return Ok(());
    };
    let event_name = std::any::type_name::<E>();
    for handler in handlers {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *level);
        }));
        if let Err(payload) = outcome {
            record_fault(None, &handler.plugin, handler.id.0, event_name, &*payload);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};

    use super::*;
    use crate::component::Component;
    use crate::event::{Cancellable, EventBus, EventOwner, EventPriority};
    use crate::identity::{PlayerId, PlayerRef};
    use crate::server::MAX_DISPATCH_DEPTH;

    struct TestLevel {
        world: WorldId,
    }

    impl TestLevel {
        fn new() -> Self {
            Self {
                world: WorldId::new("overworld").unwrap_or_else(|_| panic!("a valid world id")),
            }
        }
    }

    impl LevelContext for TestLevel {
        fn world_id(&self) -> &WorldId {
            &self.world
        }
        fn block(&self, _pos: BlockPos) -> Option<BlockState> {
            None
        }
        fn is_chunk_loaded(&self, _pos: BlockPos) -> bool {
            false
        }
        fn highest_block_y(&self, _x: i32, _z: i32) -> i32 {
            64
        }
        fn time(&self) -> i64 {
            6_000
        }
        fn full_time(&self) -> i64 {
            12_000
        }
        fn weather(&self) -> WeatherState {
            WeatherState::Clear { duration_ticks: 0 }
        }
        fn difficulty(&self) -> Difficulty {
            Difficulty::Normal
        }
        fn game_rule(&self, _rule: &str) -> Option<GameRuleValue> {
            None
        }
        fn world_border(&self) -> Option<WorldBorder> {
            None
        }
        fn biome(&self, _pos: BlockPos) -> Option<&str> {
            None
        }
    }

    struct LevelPing {
        cancelled: bool,
        hits: usize,
    }

    impl Cancellable for LevelPing {
        fn is_cancelled(&self) -> bool {
            self.cancelled
        }
        fn set_cancelled(&mut self, cancelled: bool) {
            self.cancelled = cancelled;
        }
    }

    #[test]
    fn level_dispatch_reaches_only_level_subscribers() -> SdkResult<()> {
        struct LevelOnlyPing;
        let bus = EventBus::new();
        let clone = bus.clone();
        clone.subscribe_level(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            |_event: &mut LevelOnlyPing, level| {
                assert_eq!(level.world_id().as_str(), "overworld");
            },
        );
        assert_eq!(clone.listener_count_level_for::<LevelOnlyPing>(), 1);
        assert_eq!(clone.listener_count_for::<LevelOnlyPing>(), 0);
        assert_eq!(bus.listener_count_level_for::<LevelOnlyPing>(), 1);

        let mut level = TestLevel::new();
        let mut event = LevelOnlyPing;
        dispatch_level_event(&bus, &mut level, &mut event)?;
        assert_eq!(bus.dispatch_depth(), 0);

        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        bus.subscribe_level(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            move |_event: &mut LevelOnlyPing, _level| {
                seen.fetch_add(1, Ordering::SeqCst);
            },
        );
        dispatch_level_event(&clone, &mut level, &mut event)?;
        assert_eq!(count.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn cancellable_level_subscribers_skip_cancelled_events() -> SdkResult<()> {
        let bus = EventBus::new();
        let mut level = TestLevel::new();
        bus.subscribe_level_cancellable(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            true,
            |event: &mut LevelPing, _level| event.hits += 1,
        );
        let mut event = LevelPing {
            cancelled: true,
            hits: 0,
        };
        dispatch_level_event(&bus, &mut level, &mut event)?;
        assert_eq!(event.hits, 0);
        assert_eq!(bus.listener_count_level_for::<LevelPing>(), 1);
        Ok(())
    }

    #[test]
    fn level_dispatch_contains_handler_panic_and_runs_siblings() -> SdkResult<()> {
        struct LevelPing;

        let bus = EventBus::new();
        let mut level = TestLevel::new();
        let hits = Arc::new(AtomicUsize::new(0));
        bus.subscribe_level(
            EventOwner::new("faulty"),
            EventPriority::Low,
            |_event: &mut LevelPing, _level| panic!("level boom"),
        );
        let seen = Arc::clone(&hits);
        bus.subscribe_level(
            EventOwner::new("healthy"),
            EventPriority::Normal,
            move |_event: &mut LevelPing, _level| {
                seen.fetch_add(1, Ordering::SeqCst);
            },
        );

        let mut event = LevelPing;
        dispatch_level_event(&bus, &mut level, &mut event)?;

        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(bus.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn zero_listener_level_dispatch_builds_no_snapshot() -> SdkResult<()> {
        struct Quiet;

        let bus = EventBus::new();
        let mut level = TestLevel::new();
        let mut event = Quiet;
        let baseline = crate::event::snapshot_builds();

        assert!(!bus.is_level_armed(TypeId::of::<Quiet>()));
        dispatch_level_event(&bus, &mut level, &mut event)?;

        assert_eq!(crate::event::snapshot_builds(), baseline);
        assert_eq!(bus.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn level_dispatch_uses_the_shared_recursion_budget() -> SdkResult<()> {
        struct LevelPing;
        let bus = EventBus::new();
        let mut level = TestLevel::new();
        let mut event = LevelPing;
        for _ in 0..MAX_DISPATCH_DEPTH {
            bus.enter_dispatch()?;
        }
        assert!(dispatch_level_event(&bus, &mut level, &mut event).is_err());
        for _ in 0..MAX_DISPATCH_DEPTH {
            bus.exit_dispatch();
        }
        assert_eq!(bus.dispatch_depth(), 0);
        Ok(())
    }

    struct BroadcastPing;

    struct ServerLevel {
        level: TestLevel,
        server: TestLevelServer,
    }

    impl LevelContext for ServerLevel {
        fn world_id(&self) -> &WorldId {
            self.level.world_id()
        }
        fn block(&self, pos: BlockPos) -> Option<BlockState> {
            self.level.block(pos)
        }
        fn is_chunk_loaded(&self, pos: BlockPos) -> bool {
            self.level.is_chunk_loaded(pos)
        }
        fn highest_block_y(&self, x: i32, z: i32) -> i32 {
            self.level.highest_block_y(x, z)
        }
        fn time(&self) -> i64 {
            self.level.time()
        }
        fn full_time(&self) -> i64 {
            self.level.full_time()
        }
        fn weather(&self) -> WeatherState {
            self.level.weather()
        }
        fn difficulty(&self) -> Difficulty {
            self.level.difficulty()
        }
        fn game_rule(&self, rule: &str) -> Option<GameRuleValue> {
            self.level.game_rule(rule)
        }
        fn world_border(&self) -> Option<WorldBorder> {
            self.level.world_border()
        }
        fn biome(&self, pos: BlockPos) -> Option<&str> {
            self.level.biome(pos)
        }
        fn with_server(&mut self, f: &mut dyn FnMut(&mut dyn LevelServerContext)) -> bool {
            self.server.with_capability(|capability| f(capability));
            true
        }
    }

    fn record(sink: &Arc<Mutex<Vec<bool>>>, value: bool) {
        sink.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(value);
    }

    #[test]
    fn narrow_host_default_with_server_returns_false_without_calling_the_closure() {
        let mut level = TestLevel::new();
        let called = std::cell::Cell::new(false);
        let reached = level.with_server(&mut |_server| called.set(true));
        assert!(!reached);
        assert!(!called.get());
    }

    #[test]
    fn level_handler_broadcasts_through_with_server_without_deadlock() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let alice = PlayerId::new(1);
        let server = TestLevelServer::new(world.clone());
        server.with_state(|state| state.add_player(alice, "Alice"));

        let bus = EventBus::new();
        let outcome = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&outcome);
        bus.subscribe_level(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            move |_event: &mut BroadcastPing, level| {
                let reached = level.with_server(&mut |server| {
                    server.broadcast(&Component::text("hello"));
                });
                record(&sink, reached);
            },
        );

        let mut level = ServerLevel {
            level: TestLevel::new(),
            server: server.clone(),
        };
        let mut event = BroadcastPing;
        dispatch_level_event(&bus, &mut level, &mut event)?;

        assert_eq!(bus.dispatch_depth(), 0);
        assert_eq!(
            *outcome.lock().unwrap_or_else(PoisonError::into_inner),
            vec![true]
        );
        assert_eq!(server.with_state(|state| state.broadcasts().len()), 1);
        assert_eq!(
            server.with_state(|state| state.sent_components(alice).map(|sent| sent.len())),
            Some(1)
        );
        Ok(())
    }

    #[test]
    fn level_handler_cannot_reach_another_world() -> SdkResult<()> {
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;
        let alice = PlayerId::new(1);
        let bob = PlayerId::new(2);
        let overworld_server = TestLevelServer::new(overworld);
        let nether_server = TestLevelServer::new(nether);
        overworld_server.with_state(|state| state.add_player(alice, "Alice"));
        nether_server.with_state(|state| state.add_player(bob, "Bob"));

        let bus = EventBus::new();
        let outcome = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&outcome);
        bus.subscribe_level(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            move |_event: &mut BroadcastPing, level| {
                let reached = level.with_server(&mut |server| {
                    record(
                        &sink,
                        server.players_in_world() == vec![PlayerRef::new(alice, "Alice")],
                    );
                    record(
                        &sink,
                        server
                            .send_component(bob, &Component::text("cross"))
                            .is_err(),
                    );
                    record(
                        &sink,
                        server
                            .send_plugin_message(bob, "sunrise:test", b"x")
                            .is_err(),
                    );
                    server.broadcast(&Component::text("local"));
                    record(&sink, true);
                });
                record(&sink, reached);
            },
        );

        let mut level = ServerLevel {
            level: TestLevel::new(),
            server: overworld_server.clone(),
        };
        let mut event = BroadcastPing;
        dispatch_level_event(&bus, &mut level, &mut event)?;

        assert_eq!(
            *outcome.lock().unwrap_or_else(PoisonError::into_inner),
            vec![true, true, true, true, true]
        );
        assert_eq!(
            overworld_server.with_state(|state| state.broadcasts().len()),
            1
        );
        assert_eq!(
            nether_server.with_state(|state| state.broadcasts().len()),
            0
        );
        assert_eq!(
            nether_server.with_state(|state| state.sent_components(bob).map(|sent| sent.len())),
            Some(0)
        );
        assert!(nether_server.with_state(|state| state.plugin_messages().is_empty()));
        Ok(())
    }
}
