//! The read-only level view a level-scoped event handler receives.
//!
//! Deliberately narrow: it can answer questions about the level an event fired in but cannot
//! write blocks, reach players, run commands, or schedule tasks. Hosts implement it for the
//! duration of one dispatch.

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
    let handlers = bus.snapshot_level(TypeId::of::<E>());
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::event::{Cancellable, EventBus, EventOwner, EventPriority};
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
}
