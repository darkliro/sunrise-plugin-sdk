use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use crate::entity::EntityId;
use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::server::ServerContext;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoliaTaskHandle {
    id: FoliaTaskId,
    cancelled: bool,
}

impl FoliaTaskHandle {
    pub const fn new(id: FoliaTaskId) -> Self {
        Self {
            id,
            cancelled: false,
        }
    }

    pub const fn id(&self) -> FoliaTaskId {
        self.id
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub const fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}

pub type OnceTask = Box<dyn FnOnce(&mut dyn ServerContext) + Send>;
pub type RepeatingTask = Box<dyn FnMut(&mut dyn ServerContext, &mut FoliaTaskHandle) + Send>;
pub type AsyncOnceTask = Box<dyn FnOnce() + Send>;
pub type AsyncRepeatingTask = Box<dyn FnMut(&mut FoliaTaskHandle) + Send>;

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
    fn run_now(&mut self, plugin: &str, task: AsyncOnceTask) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        plugin: &str,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, id: FoliaTaskId) -> SdkResult<()>;

    fn cancel_plugin(&mut self, plugin: &str) -> usize;
}

fn validate_tick_delay(delay: u64) -> SdkResult<()> {
    if delay == 0 {
        return Err(SdkError::InvalidArgument(
            "folia tick delay must be >= 1".to_string(),
        ));
    }
    Ok(())
}

fn validate_tick_period(period: u64) -> SdkResult<()> {
    if period == 0 {
        return Err(SdkError::InvalidArgument(
            "folia tick period must be >= 1".to_string(),
        ));
    }
    Ok(())
}

fn validate_async_period(period: Duration) -> SdkResult<()> {
    if period.is_zero() {
        return Err(SdkError::InvalidArgument(
            "folia async period must be > 0".to_string(),
        ));
    }
    Ok(())
}

pub(crate) enum TickTaskCallback {
    Once(OnceTask),
    Repeating(RepeatingTask),
}

enum AsyncTaskCallback {
    Once(AsyncOnceTask),
    Repeating(AsyncRepeatingTask),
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

pub(crate) struct TickTask {
    plugin: String,
    target: TickTaskTarget,
    next_run_tick: u64,
    period: Option<u64>,
    pub(crate) callback: TickTaskCallback,
}

struct AsyncTask {
    plugin: String,
    next_run_at: Duration,
    period: Option<Duration>,
    callback: AsyncTaskCallback,
}

pub struct TestFoliaScheduler {
    current_tick: u64,
    async_clock: Duration,
    next_id: u64,
    tick_tasks: BTreeMap<FoliaTaskId, TickTask>,
    async_tasks: BTreeMap<FoliaTaskId, AsyncTask>,
    states: BTreeMap<FoliaTaskId, TaskExecutionState>,
    retired_entities: BTreeSet<EntityId>,
    pending_retired: Vec<OnceTask>,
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
            pending_retired: Vec::new(),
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
        callback: TickTaskCallback,
    ) -> FoliaTaskId {
        let id = self.alloc_id();
        if let TickTaskTarget::Entity { entity, retired } = target {
            if self.retired_entities.contains(&entity) {
                self.states.insert(id, TaskExecutionState::Cancelled);
                if let Some(cb) = retired {
                    self.pending_retired.push(cb);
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
        callback: AsyncTaskCallback,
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

    pub(crate) fn drain_due_tick_tasks(
        &mut self,
    ) -> (u64, Vec<OnceTask>, Vec<(FoliaTaskId, TickTask)>) {
        let retired = std::mem::take(&mut self.pending_retired);
        self.current_tick = self.current_tick.saturating_add(1);
        let now = self.current_tick;

        let due_ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.next_run_tick <= now).then_some(id))
            .collect();

        let mut due_tasks = Vec::with_capacity(due_ids.len());
        for id in due_ids {
            if let Some(task) = self.tick_tasks.remove(&id) {
                self.states.insert(id, TaskExecutionState::Running);
                due_tasks.push((id, task));
            }
        }
        (now, retired, due_tasks)
    }

    pub(crate) fn finish_once_task(&mut self, id: FoliaTaskId) {
        self.states.remove(&id);
    }

    pub(crate) fn finish_tick_task(
        &mut self,
        id: FoliaTaskId,
        mut task: TickTask,
        now: u64,
        cancelled: bool,
    ) {
        let externally_cancelled = matches!(
            self.states.get(&id),
            Some(TaskExecutionState::Cancelled | TaskExecutionState::CancelledRunning)
        );
        if cancelled || externally_cancelled {
            self.states.insert(id, TaskExecutionState::Cancelled);
            return;
        }
        if let Some(period) = task.period {
            task.next_run_tick = now.saturating_add(period);
            self.states.insert(id, TaskExecutionState::Idle);
            self.tick_tasks.insert(id, task);
        } else {
            self.states.remove(&id);
        }
    }

    pub fn tick_with(&mut self, ctx: &mut dyn ServerContext) {
        let (now, retired, due_tasks) = self.drain_due_tick_tasks();

        for cb in retired {
            cb(ctx);
        }

        for (id, mut task) in due_tasks {
            match task.callback {
                TickTaskCallback::Once(cb) => {
                    cb(ctx);
                    self.states.remove(&id);
                }
                TickTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    cb(ctx, &mut handle);
                    task.callback = TickTaskCallback::Repeating(cb);
                    self.finish_tick_task(id, task, now, handle.is_cancelled());
                }
            }
        }
    }

    pub fn advance_with(&mut self, ticks: u64, ctx: &mut dyn ServerContext) {
        for _ in 0..ticks {
            self.tick_with(ctx);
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
            match task.callback {
                AsyncTaskCallback::Once(cb) => {
                    cb();
                    self.states.remove(&id);
                }
                AsyncTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    cb(&mut handle);
                    if handle.is_cancelled() {
                        self.states.insert(id, TaskExecutionState::Cancelled);
                    } else if let Some(next_run) =
                        task.period.and_then(|period| run_at.checked_add(period))
                    {
                        task.callback = AsyncTaskCallback::Repeating(cb);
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
                    self.pending_retired.push(cb);
                }
            }
        }
        count
    }

    pub fn retire_entity_with(&mut self, entity: EntityId, ctx: &mut dyn ServerContext) -> usize {
        let count = self.retire_entity(entity);
        let retired = std::mem::take(&mut self.pending_retired);
        for cb in retired {
            cb(ctx);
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
            TickTaskCallback::Once(task),
        ))
    }

    fn run_delayed(&mut self, plugin: &str, delay: u64, task: OnceTask) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        Ok(self.schedule_tick_task(
            plugin,
            TickTaskTarget::Global,
            delay,
            None,
            TickTaskCallback::Once(task),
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
            TickTaskCallback::Repeating(task),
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
            TickTaskCallback::Once(task),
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
            TickTaskCallback::Once(task),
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
            TickTaskCallback::Repeating(task),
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
            TickTaskCallback::Once(task),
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
            TickTaskCallback::Once(task),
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
            TickTaskCallback::Repeating(task),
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
    fn run_now(&mut self, plugin: &str, task: AsyncOnceTask) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_async_task(plugin, Duration::ZERO, None, AsyncTaskCallback::Once(task)))
    }

    fn run_delayed(
        &mut self,
        plugin: &str,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId> {
        Ok(self.schedule_async_task(plugin, delay, None, AsyncTaskCallback::Once(task)))
    }

    fn run_at_fixed_rate(
        &mut self,
        plugin: &str,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_async_period(period)?;
        Ok(self.schedule_async_task(
            plugin,
            delay,
            Some(period),
            AsyncTaskCallback::Repeating(task),
        ))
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
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::component::Component;
    use crate::live_host::LiveServerHost;

    #[test]
    fn global_region_and_self_cancelling_repeating_tasks() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));

        let once_hits = Arc::clone(&hits);
        GlobalRegionScheduler::run(
            &mut sched,
            "demo",
            Box::new(move |ctx| {
                once_hits.fetch_add(1, Ordering::SeqCst);
                ctx.broadcast(&Component::text("once"));
            }),
        )?;

        let rep_hits = Arc::clone(&hits);
        let rep_id = GlobalRegionScheduler::run_at_fixed_rate(
            &mut sched,
            "demo",
            1,
            2,
            Box::new(move |_ctx, handle| {
                let count = rep_hits.fetch_add(1, Ordering::SeqCst) + 1;
                if count >= 3 {
                    handle.cancel();
                }
            }),
        )?;

        sched.advance_with(10, &mut host);
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert_eq!(
            sched.task_state(rep_id),
            Some(TaskExecutionState::Cancelled)
        );
        assert_eq!(host.server().broadcasts().len(), 1);
        Ok(())
    }

    #[test]
    fn entity_retirement_runs_retired_callback_with_context() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let entity = EntityId::new(77);
        let ran = Arc::new(AtomicU32::new(0));
        let retired = Arc::new(AtomicU32::new(0));

        let r1 = Arc::clone(&ran);
        let ret1 = Arc::clone(&retired);
        EntityScheduler::run_delayed(
            &mut sched,
            "demo",
            entity,
            5,
            Box::new(move |_| {
                r1.fetch_add(1, Ordering::SeqCst);
            }),
            Some(Box::new(move |ctx| {
                ret1.fetch_add(1, Ordering::SeqCst);
                ctx.broadcast(&Component::text("entity retired"));
            })),
        )?;

        assert_eq!(sched.retire_entity_with(entity, &mut host), 1);
        sched.advance_with(10, &mut host);
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        assert_eq!(retired.load(Ordering::SeqCst), 1);
        assert_eq!(host.server().broadcasts().len(), 1);
        Ok(())
    }

    #[test]
    fn async_scheduler_honors_handle_cancel() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let ticks = Arc::new(AtomicU32::new(0));
        let t = Arc::clone(&ticks);
        let id = AsyncScheduler::run_at_fixed_rate(
            &mut sched,
            "demo",
            Duration::from_millis(10),
            Duration::from_millis(10),
            Box::new(move |handle| {
                let n = t.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= 2 {
                    handle.cancel();
                }
            }),
        )?;

        sched.advance_async(Duration::from_millis(100));
        assert_eq!(ticks.load(Ordering::SeqCst), 2);
        assert_eq!(sched.task_state(id), Some(TaskExecutionState::Cancelled));
        Ok(())
    }
}
