use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use crate::entity::EntityId;
use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::spatial::ChunkPos;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TaskExecutionState {
    Idle,
    Running,
    Cancelled,
    CancelledRunning,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FoliaTaskId(pub u64);

impl FoliaTaskId {
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FoliaTaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub type OnceTask = Box<dyn FnOnce() + Send>;
pub type RepeatingTask = Box<dyn FnMut() + Send>;

pub trait GlobalRegionScheduler {
    fn run(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId>;

    fn run_delayed(&mut self, plugin: &str, delay: u64, task: OnceTask) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()>;

    fn cancel_plugin(&mut self, plugin: &str) -> usize;
}

pub trait RegionScheduler {
    fn run(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()>;

    fn cancel_plugin(&mut self, plugin: &str) -> usize;
}

pub trait EntityScheduler {
    fn run(
        &mut self,
        plugin: &str,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        plugin: &str,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        entity: EntityId,
        delay: u64,
        period: u64,
        task: RepeatingTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()>;

    fn cancel_plugin(&mut self, plugin: &str) -> usize;
}

pub trait AsyncScheduler {
    fn run_now(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        plugin: &str,
        delay: Duration,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Duration,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()>;

    fn cancel_plugin(&mut self, plugin: &str) -> usize;
}

fn validate_tick_delay(delay: u64) -> SdkResult<()> {
    if delay == 0 {
        return Err(SdkError::InvalidArgument(
            "delay must be at least 1 tick".to_string(),
        ));
    }
    Ok(())
}

fn validate_tick_period(period: u64) -> SdkResult<()> {
    if period == 0 {
        return Err(SdkError::InvalidArgument(
            "period must be at least 1 tick".to_string(),
        ));
    }
    Ok(())
}

fn validate_async_period(period: Duration) -> SdkResult<()> {
    if period.is_zero() {
        return Err(SdkError::InvalidArgument(
            "async period must be greater than zero".to_string(),
        ));
    }
    Ok(())
}

enum TaskCallback {
    Once(OnceTask),
    Repeating(RepeatingTask),
}

enum TickTaskTarget {
    Global,
    Region {
        _world: WorldId,
        _chunk: ChunkPos,
    },
    Entity {
        entity: EntityId,
        retired: Option<OnceTask>,
    },
}

struct TickTask {
    plugin: String,
    target: TickTaskTarget,
    next_run_tick: u64,
    period: Option<u64>,
    callback: TaskCallback,
}

struct AsyncTask {
    plugin: String,
    next_run_at: Duration,
    period: Option<Duration>,
    callback: TaskCallback,
}

pub struct TestFoliaScheduler {
    current_tick: u64,
    async_clock: Duration,
    next_id: u64,
    tick_tasks: BTreeMap<FoliaTaskId, TickTask>,
    async_tasks: BTreeMap<FoliaTaskId, AsyncTask>,
    states: BTreeMap<FoliaTaskId, TaskExecutionState>,
    retired_entities: BTreeSet<EntityId>,
}

impl Default for TestFoliaScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl TestFoliaScheduler {
    pub fn new() -> Self {
        Self {
            current_tick: 0,
            async_clock: Duration::ZERO,
            next_id: 1,
            tick_tasks: BTreeMap::new(),
            async_tasks: BTreeMap::new(),
            states: BTreeMap::new(),
            retired_entities: BTreeSet::new(),
        }
    }

    pub const fn current_tick(&self) -> u64 {
        self.current_tick
    }

    pub const fn elapsed_async(&self) -> Duration {
        self.async_clock
    }

    pub fn task_state(&self, id: FoliaTaskId) -> Option<TaskExecutionState> {
        self.states.get(&id).copied()
    }

    fn alloc_id(&mut self) -> FoliaTaskId {
        let id = FoliaTaskId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn schedule_tick_task(
        &mut self,
        plugin: &str,
        target: TickTaskTarget,
        delay: u64,
        period: Option<u64>,
        callback: TaskCallback,
    ) -> FoliaTaskId {
        let id = self.alloc_id();
        if let TickTaskTarget::Entity { entity, retired } = target {
            if self.retired_entities.contains(&entity) {
                self.states.insert(id, TaskExecutionState::Cancelled);
                if let Some(cb) = retired {
                    cb();
                }
                return id;
            }
            self.tick_tasks.insert(
                id,
                TickTask {
                    plugin: plugin.to_string(),
                    target: TickTaskTarget::Entity { entity, retired },
                    next_run_tick: self.current_tick.saturating_add(delay),
                    period,
                    callback,
                },
            );
        } else {
            self.tick_tasks.insert(
                id,
                TickTask {
                    plugin: plugin.to_string(),
                    target,
                    next_run_tick: self.current_tick.saturating_add(delay),
                    period,
                    callback,
                },
            );
        }
        self.states.insert(id, TaskExecutionState::Idle);
        id
    }

    fn schedule_async_task(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Option<Duration>,
        callback: TaskCallback,
    ) -> FoliaTaskId {
        let id = self.alloc_id();
        self.async_tasks.insert(
            id,
            AsyncTask {
                plugin: plugin.to_string(),
                next_run_at: self.async_clock.saturating_add(delay),
                period,
                callback,
            },
        );
        self.states.insert(id, TaskExecutionState::Idle);
        id
    }

    fn cancel_any(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        let removed_tick = self.tick_tasks.remove(&id).is_some();
        let removed_async = self.async_tasks.remove(&id).is_some();
        if !removed_tick && !removed_async {
            return Err(SdkError::TaskNotFound(id.0));
        }
        self.states.insert(id, TaskExecutionState::Cancelled);
        Ok(())
    }

    fn cancel_plugin_tick(&mut self, plugin: &str) -> usize {
        let ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect();
        for &id in &ids {
            self.tick_tasks.remove(&id);
            self.states.insert(id, TaskExecutionState::Cancelled);
        }
        ids.len()
    }

    fn cancel_plugin_async(&mut self, plugin: &str) -> usize {
        let ids: Vec<FoliaTaskId> = self
            .async_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect();
        for &id in &ids {
            self.async_tasks.remove(&id);
            self.states.insert(id, TaskExecutionState::Cancelled);
        }
        ids.len()
    }

    pub fn tick(&mut self) {
        self.current_tick = self.current_tick.saturating_add(1);
        let now = self.current_tick;

        let due_ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.next_run_tick <= now).then_some(id))
            .collect();

        for id in due_ids {
            let Some(mut task) = self.tick_tasks.remove(&id) else {
                continue;
            };
            self.states.insert(id, TaskExecutionState::Running);
            match &mut task.callback {
                TaskCallback::Once(_) => {
                    if let TaskCallback::Once(cb) = task.callback {
                        cb();
                    }
                    self.states.remove(&id);
                }
                TaskCallback::Repeating(cb) => {
                    cb();
                    if let Some(period) = task.period {
                        task.next_run_tick = now.saturating_add(period);
                        self.states.insert(id, TaskExecutionState::Idle);
                        self.tick_tasks.insert(id, task);
                    } else {
                        self.states.remove(&id);
                    }
                }
            }
        }
    }

    pub fn advance(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    pub fn advance_async(&mut self, duration: Duration) {
        let target_time = self.async_clock.saturating_add(duration);
        loop {
            let next_due = self
                .async_tasks
                .iter()
                .filter(|(_, task)| task.next_run_at <= target_time)
                .min_by_key(|(id, task)| (task.next_run_at, **id))
                .map(|(&id, task)| (id, task.next_run_at));

            let Some((id, run_at)) = next_due else {
                break;
            };
            self.async_clock = run_at;
            let Some(mut task) = self.async_tasks.remove(&id) else {
                continue;
            };
            self.states.insert(id, TaskExecutionState::Running);
            match &mut task.callback {
                TaskCallback::Once(_) => {
                    if let TaskCallback::Once(cb) = task.callback {
                        cb();
                    }
                    self.states.remove(&id);
                }
                TaskCallback::Repeating(cb) => {
                    cb();
                    if let Some(next_run) =
                        task.period.and_then(|period| run_at.checked_add(period))
                    {
                        task.next_run_at = next_run;
                        self.states.insert(id, TaskExecutionState::Idle);
                        self.async_tasks.insert(id, task);
                    } else {
                        self.states.remove(&id);
                    }
                }
            }
        }
        self.async_clock = target_time;
    }

    pub fn retire_entity(&mut self, entity: EntityId) -> usize {
        self.retired_entities.insert(entity);
        let entity_ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| match &task.target {
                TickTaskTarget::Entity { entity: e, .. } if *e == entity => Some(id),
                _ => None,
            })
            .collect();

        let count = entity_ids.len();
        for id in entity_ids {
            if let Some(task) = self.tick_tasks.remove(&id) {
                self.states.insert(id, TaskExecutionState::Cancelled);
                if let TickTaskTarget::Entity {
                    retired: Some(cb), ..
                } = task.target
                {
                    cb();
                }
            }
        }
        count
    }
}

impl GlobalRegionScheduler for TestFoliaScheduler {
    fn run(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Global,
            1,
            None,
            TaskCallback::Once(task),
        ))
    }

    fn run_delayed(&mut self, plugin: &str, delay: u64, task: OnceTask) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Global,
            delay,
            None,
            TaskCallback::Once(task),
        ))
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Global,
            delay,
            Some(period),
            TaskCallback::Repeating(task),
        ))
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.cancel_plugin_tick(plugin)
    }
}

impl RegionScheduler for TestFoliaScheduler {
    fn run(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            1,
            None,
            TaskCallback::Once(task),
        ))
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            delay,
            None,
            TaskCallback::Once(task),
        ))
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
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            delay,
            Some(period),
            TaskCallback::Repeating(task),
        ))
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.cancel_plugin_tick(plugin)
    }
}

impl EntityScheduler for TestFoliaScheduler {
    fn run(
        &mut self,
        plugin: &str,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Entity { entity, retired },
            1,
            None,
            TaskCallback::Once(task),
        ))
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Entity { entity, retired },
            delay,
            None,
            TaskCallback::Once(task),
        ))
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
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Entity { entity, retired },
            delay,
            Some(period),
            TaskCallback::Repeating(task),
        ))
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.cancel_plugin_tick(plugin)
    }
}

impl AsyncScheduler for TestFoliaScheduler {
    fn run_now(&mut self, plugin: &str, task: OnceTask) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_async_task(plugin, Duration::ZERO, None, TaskCallback::Once(task)))
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        delay: Duration,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_async_task(plugin, delay, None, TaskCallback::Once(task)))
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Duration,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_async_period(period)?;
        Ok(self.schedule_async_task(plugin, delay, Some(period), TaskCallback::Repeating(task)))
    }

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(id)
    }

    fn cancel_plugin(&mut self, plugin: &str) -> usize {
        self.cancel_plugin_async(plugin)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    fn test_world() -> WorldId {
        match WorldId::new("minecraft:overworld") {
            Ok(w) => w,
            Err(_) => unreachable!("valid world id"),
        }
    }

    #[test]
    fn global_region_validation_and_execution() {
        let mut sched = TestFoliaScheduler::new();

        assert!(matches!(
            GlobalRegionScheduler::run_delayed(&mut sched, "p", 0, Box::new(|| {})),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            GlobalRegionScheduler::run_at_fixed_rate(&mut sched, "p", 0, 5, Box::new(|| {})),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            GlobalRegionScheduler::run_at_fixed_rate(&mut sched, "p", 1, 0, Box::new(|| {})),
            Err(SdkError::InvalidArgument(_))
        ));

        let counter = Arc::new(AtomicUsize::new(0));
        let c1 = Arc::clone(&counter);
        let id = match GlobalRegionScheduler::run(
            &mut sched,
            "p",
            Box::new(move || {
                c1.fetch_add(1, Ordering::SeqCst);
            }),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };
        assert_eq!(sched.task_state(id), Some(TaskExecutionState::Idle));

        sched.tick();
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(sched.task_state(id), None);

        let c2 = Arc::clone(&counter);
        let rep_id = match GlobalRegionScheduler::run_at_fixed_rate(
            &mut sched,
            "p",
            2,
            3,
            Box::new(move || {
                c2.fetch_add(10, Ordering::SeqCst);
            }),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };

        sched.advance(1);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        sched.advance(1);
        assert_eq!(counter.load(Ordering::SeqCst), 11);
        sched.advance(3);
        assert_eq!(counter.load(Ordering::SeqCst), 21);

        assert!(GlobalRegionScheduler::cancel(&mut sched, rep_id).is_ok());
        assert_eq!(
            sched.task_state(rep_id),
            Some(TaskExecutionState::Cancelled)
        );
        sched.advance(10);
        assert_eq!(counter.load(Ordering::SeqCst), 21);
    }

    #[test]
    fn region_scheduler_validation_and_cancel_plugin() {
        let mut sched = TestFoliaScheduler::new();
        let world = test_world();
        let chunk = ChunkPos::new(2, -3);

        assert!(matches!(
            RegionScheduler::run_delayed(&mut sched, "p", world.clone(), chunk, 0, Box::new(|| {})),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            RegionScheduler::run_at_fixed_rate(
                &mut sched,
                "p",
                world.clone(),
                chunk,
                1,
                0,
                Box::new(|| {}),
            ),
            Err(SdkError::InvalidArgument(_))
        ));

        let hits = Arc::new(AtomicUsize::new(0));
        let h1 = Arc::clone(&hits);
        let id = match RegionScheduler::run_delayed(
            &mut sched,
            "plugin_a",
            world,
            chunk,
            3,
            Box::new(move || {
                h1.fetch_add(1, Ordering::SeqCst);
            }),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };

        assert_eq!(RegionScheduler::cancel_plugin(&mut sched, "plugin_a"), 1);
        assert_eq!(sched.task_state(id), Some(TaskExecutionState::Cancelled));
        sched.advance(5);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn entity_scheduler_retire_invokes_retired_callbacks() {
        let mut sched = TestFoliaScheduler::new();
        let entity = EntityId(42);

        assert!(matches!(
            EntityScheduler::run_delayed(&mut sched, "p", entity, 0, Box::new(|| {}), None),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            EntityScheduler::run_at_fixed_rate(
                &mut sched,
                "p",
                entity,
                1,
                0,
                Box::new(|| {}),
                None,
            ),
            Err(SdkError::InvalidArgument(_))
        ));

        let ran = Arc::new(AtomicUsize::new(0));
        let retired_count = Arc::new(AtomicUsize::new(0));

        let r1 = Arc::clone(&ran);
        let ret1 = Arc::clone(&retired_count);
        let id1 = match EntityScheduler::run_delayed(
            &mut sched,
            "p",
            entity,
            5,
            Box::new(move || {
                r1.fetch_add(1, Ordering::SeqCst);
            }),
            Some(Box::new(move || {
                ret1.fetch_add(1, Ordering::SeqCst);
            })),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };

        let r2 = Arc::clone(&ran);
        let ret2 = Arc::clone(&retired_count);
        let id2 = match EntityScheduler::run_at_fixed_rate(
            &mut sched,
            "p",
            entity,
            2,
            2,
            Box::new(move || {
                r2.fetch_add(1, Ordering::SeqCst);
            }),
            Some(Box::new(move || {
                ret2.fetch_add(1, Ordering::SeqCst);
            })),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };

        assert_eq!(sched.retire_entity(entity), 2);
        assert_eq!(retired_count.load(Ordering::SeqCst), 2);
        assert_eq!(sched.task_state(id1), Some(TaskExecutionState::Cancelled));
        assert_eq!(sched.task_state(id2), Some(TaskExecutionState::Cancelled));

        sched.advance(10);
        assert_eq!(ran.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn async_scheduler_validation_and_deterministic_advance() {
        let mut sched = TestFoliaScheduler::new();

        assert!(matches!(
            AsyncScheduler::run_at_fixed_rate(
                &mut sched,
                "p",
                Duration::from_millis(10),
                Duration::ZERO,
                Box::new(|| {}),
            ),
            Err(SdkError::InvalidArgument(_))
        ));

        let hits = Arc::new(AtomicUsize::new(0));
        let h_now = Arc::clone(&hits);
        let now_id = match AsyncScheduler::run_now(
            &mut sched,
            "p",
            Box::new(move || {
                h_now.fetch_add(1, Ordering::SeqCst);
            }),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };
        assert_eq!(sched.task_state(now_id), Some(TaskExecutionState::Idle));

        let h_rep = Arc::clone(&hits);
        let rep_id = match AsyncScheduler::run_at_fixed_rate(
            &mut sched,
            "p",
            Duration::from_millis(100),
            Duration::from_millis(100),
            Box::new(move || {
                h_rep.fetch_add(10, Ordering::SeqCst);
            }),
        ) {
            Ok(id) => id,
            Err(e) => panic!("unexpected error: {e}"),
        };

        sched.advance_async(Duration::from_millis(250));
        assert_eq!(hits.load(Ordering::SeqCst), 21);
        assert_eq!(sched.task_state(now_id), None);
        assert_eq!(sched.task_state(rep_id), Some(TaskExecutionState::Idle));

        assert!(AsyncScheduler::cancel(&mut sched, rep_id).is_ok());
        assert_eq!(
            sched.task_state(rep_id),
            Some(TaskExecutionState::Cancelled)
        );
        sched.advance_async(Duration::from_secs(1));
        assert_eq!(hits.load(Ordering::SeqCst), 21);
    }
}
