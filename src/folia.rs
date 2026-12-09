use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
/// Runs on an async worker thread; the handle submits work back to a scheduler thread.
pub type AsyncOnceTask = Box<dyn FnOnce(&FoliaSchedulerHandle) + Send>;
pub type AsyncRepeatingTask = Box<dyn FnMut(&mut FoliaTaskHandle, &FoliaSchedulerHandle) + Send>;

/// Scheduler a task submitted through [`FoliaSchedulerHandle`] is destined for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoliaTaskTarget {
    Global,
    Region { world: WorldId, chunk: ChunkPos },
    Entity(EntityId),
}

pub struct PendingFoliaTask {
    id: FoliaTaskId,
    target: FoliaTaskTarget,
    task: OnceTask,
}

impl PendingFoliaTask {
    pub const fn id(&self) -> FoliaTaskId {
        self.id
    }

    pub const fn target(&self) -> &FoliaTaskTarget {
        &self.target
    }

    pub fn run(self, ctx: &mut dyn ServerContext) {
        (self.task)(ctx);
    }
}

struct FoliaHandleInner {
    next_id: AtomicU64,
    queue: Mutex<VecDeque<PendingFoliaTask>>,
}

/// Cheap, cloneable handle for submitting Folia work from contexts that cannot hold a
/// `&mut dyn ServerContext`, such as async callbacks. Submitted tasks are queued until the
/// owning server drains them on the matching scheduler.
#[derive(Clone)]
pub struct FoliaSchedulerHandle {
    inner: Arc<FoliaHandleInner>,
}

impl Default for FoliaSchedulerHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl FoliaSchedulerHandle {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(FoliaHandleInner {
                next_id: AtomicU64::new(1),
                queue: Mutex::new(VecDeque::new()),
            }),
        }
    }

    pub fn submit(&self, target: FoliaTaskTarget, task: OnceTask) -> FoliaTaskId {
        let id = FoliaTaskId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let mut queue = lock_queue(&self.inner.queue);
        queue.push_back(PendingFoliaTask { id, target, task });
        id
    }

    pub fn pending_len(&self) -> usize {
        lock_queue(&self.inner.queue).len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending_len() == 0
    }

    pub fn drain(&self) -> Vec<PendingFoliaTask> {
        lock_queue(&self.inner.queue).drain(..).collect()
    }
}

impl fmt::Debug for FoliaSchedulerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoliaSchedulerHandle")
            .field("pending", &self.pending_len())
            .finish()
    }
}

fn lock_queue(
    queue: &Mutex<VecDeque<PendingFoliaTask>>,
) -> std::sync::MutexGuard<'_, VecDeque<PendingFoliaTask>> {
    match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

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
    handle: FoliaSchedulerHandle,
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
            handle: FoliaSchedulerHandle::new(),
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

    /// Handle async tasks use to queue work back onto this scheduler.
    pub fn folia_handle(&self) -> FoliaSchedulerHandle {
        self.handle.clone()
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
        let submitted = self.handle.drain();
        let (now, retired, due_tasks) = self.drain_due_tick_tasks();

        for cb in retired {
            cb(ctx);
        }

        for (id, mut task) in due_tasks {
            match task.callback {
                TickTaskCallback::Once(cb) => {
                    cb(ctx);
                    self.finish_once_task(id);
                }
                TickTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    cb(ctx, &mut handle);
                    task.callback = TickTaskCallback::Repeating(cb);
                    self.finish_tick_task(id, task, now, handle.is_cancelled());
                }
            }
        }

        self.run_submitted(submitted, ctx);
    }

    fn run_submitted(&mut self, submitted: Vec<PendingFoliaTask>, ctx: &mut dyn ServerContext) {
        for task in submitted {
            let id = task.id();
            if !self.admits_submitted(&task) {
                self.cancel_submitted(id);
                continue;
            }
            self.begin_submitted(id);
            task.run(ctx);
            self.finish_once_task(id);
        }
    }

    /// Whether a submitted task still targets a live entity, shared with hosts that tick manually.
    pub(crate) fn admits_submitted(&self, task: &PendingFoliaTask) -> bool {
        match task.target() {
            FoliaTaskTarget::Entity(entity) => !self.retired_entities.contains(entity),
            _ => true,
        }
    }

    pub(crate) fn begin_submitted(&mut self, id: FoliaTaskId) {
        self.states.insert(id, TaskExecutionState::Running);
    }

    pub(crate) fn cancel_submitted(&mut self, id: FoliaTaskId) {
        self.states.insert(id, TaskExecutionState::Cancelled);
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
                    cb(&self.handle);
                    self.finish_once_task(id);
                }
                AsyncTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    cb(&mut handle, &self.handle);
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
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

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
            Box::new(move |handle, _scheduler| {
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

    #[test]
    fn folia_handle_clones_share_queue_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FoliaSchedulerHandle>();

        let handle = FoliaSchedulerHandle::new();
        assert!(handle.is_empty());

        let threaded = handle.clone();
        let joined = std::thread::spawn(move || {
            let id = threaded.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}));
            (id, threaded.pending_len())
        })
        .join();

        let (id, pending_in_thread) = match joined {
            Ok(result) => result,
            Err(_) => panic!("folia handle submission thread panicked"),
        };

        assert_eq!(pending_in_thread, 1);
        assert_eq!(handle.pending_len(), 1);
        assert!(!handle.is_empty());

        let local_id = handle.submit(FoliaTaskTarget::Entity(EntityId::new(3)), Box::new(|_| {}));
        assert_ne!(id, local_id);

        let mut host = LiveServerHost::new();
        let drained = handle.drain();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].id(), id);
        assert_eq!(drained[0].target(), &FoliaTaskTarget::Global);
        for task in drained {
            task.run(&mut host);
        }
        assert!(handle.is_empty());
    }

    #[test]
    fn async_task_submits_work_that_runs_on_the_scheduler_thread() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));
        let on_scheduler_thread = Arc::new(AtomicBool::new(false));

        let submitted_hits = Arc::clone(&hits);
        let submitted_thread = Arc::clone(&on_scheduler_thread);
        AsyncScheduler::run_now(
            &mut sched,
            "demo",
            Box::new(move |scheduler| {
                let worker = scheduler.clone();
                let scheduler_thread = std::thread::current().id();
                let joined = std::thread::spawn(move || {
                    worker.submit(
                        FoliaTaskTarget::Global,
                        Box::new(move |_ctx| {
                            submitted_hits.fetch_add(1, Ordering::SeqCst);
                            submitted_thread.store(
                                std::thread::current().id() == scheduler_thread,
                                Ordering::SeqCst,
                            );
                        }),
                    )
                })
                .join();
                if joined.is_err() {
                    panic!("submission thread panicked");
                }
            }),
        )?;

        sched.advance_async(Duration::from_millis(1));
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(sched.folia_handle().pending_len(), 1);

        sched.tick_with(&mut host);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(on_scheduler_thread.load(Ordering::SeqCst));
        assert!(sched.folia_handle().is_empty());
        Ok(())
    }

    #[test]
    fn submitted_tasks_run_in_fifo_order() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let order = Arc::new(Mutex::new(Vec::new()));
        let handle = sched.folia_handle();
        let world = WorldId::new("world")?;

        for (n, target) in [
            FoliaTaskTarget::Global,
            FoliaTaskTarget::Region {
                world: world.clone(),
                chunk: ChunkPos::new(0, 0),
            },
            FoliaTaskTarget::Global,
        ]
        .into_iter()
        .enumerate()
        {
            let seen = Arc::clone(&order);
            handle.submit(
                target,
                Box::new(move |_ctx| {
                    if let Ok(mut seen) = seen.lock() {
                        seen.push(n);
                    }
                }),
            );
        }

        sched.tick_with(&mut host);
        let seen = order.lock().map(|seen| seen.clone()).unwrap_or_default();
        assert_eq!(seen, vec![0, 1, 2]);
        assert!(handle.is_empty());
        Ok(())
    }

    #[test]
    fn submitted_entity_tasks_for_retired_entities_are_dropped() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let entity = EntityId::new(41);
        let entity_hits = Arc::new(AtomicU32::new(0));
        let global_hits = Arc::new(AtomicU32::new(0));
        let handle = sched.folia_handle();

        let e = Arc::clone(&entity_hits);
        let entity_task = handle.submit(
            FoliaTaskTarget::Entity(entity),
            Box::new(move |_ctx| {
                e.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let g = Arc::clone(&global_hits);
        handle.submit(
            FoliaTaskTarget::Global,
            Box::new(move |_ctx| {
                g.fetch_add(1, Ordering::SeqCst);
            }),
        );

        assert_eq!(sched.retire_entity(entity), 0);
        sched.tick_with(&mut host);

        assert_eq!(entity_hits.load(Ordering::SeqCst), 0);
        assert_eq!(global_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            sched.task_state(entity_task),
            Some(TaskExecutionState::Cancelled)
        );
        Ok(())
    }

    #[test]
    fn tasks_submitted_during_a_tick_run_on_a_later_tick() {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let first = Arc::new(AtomicU32::new(0));
        let second = Arc::new(AtomicU32::new(0));
        let handle = sched.folia_handle();

        let f = Arc::clone(&first);
        let s = Arc::clone(&second);
        let nested = handle.clone();
        handle.submit(
            FoliaTaskTarget::Global,
            Box::new(move |_ctx| {
                f.fetch_add(1, Ordering::SeqCst);
                nested.submit(
                    FoliaTaskTarget::Global,
                    Box::new(move |_ctx| {
                        s.fetch_add(1, Ordering::SeqCst);
                    }),
                );
            }),
        );

        sched.tick_with(&mut host);
        assert_eq!(first.load(Ordering::SeqCst), 1);
        assert_eq!(second.load(Ordering::SeqCst), 0);
        assert_eq!(handle.pending_len(), 1);

        sched.tick_with(&mut host);
        assert_eq!(second.load(Ordering::SeqCst), 1);
        assert!(handle.is_empty());
    }
}
