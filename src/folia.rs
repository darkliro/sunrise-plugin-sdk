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
    owner: Option<String>,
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
    next_id: Arc<AtomicU64>,
    queue: Mutex<VecDeque<PendingFoliaTask>>,
}

/// Cheap, cloneable handle for submitting Folia work from contexts that cannot hold a
/// `&mut dyn ServerContext`, such as async callbacks. Submitted tasks are queued until the
/// owning server drains them on the matching scheduler.
#[derive(Clone)]
pub struct FoliaSchedulerHandle {
    inner: Arc<FoliaHandleInner>,
    owner: Option<String>,
}

impl Default for FoliaSchedulerHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl FoliaSchedulerHandle {
    pub fn new() -> Self {
        Self::with_id_source(Arc::new(AtomicU64::new(1)))
    }

    fn with_id_source(next_id: Arc<AtomicU64>) -> Self {
        Self {
            inner: Arc::new(FoliaHandleInner {
                next_id,
                queue: Mutex::new(VecDeque::new()),
            }),
            owner: None,
        }
    }

    /// Handle whose submissions are attributed to `plugin` for cancellation on disable.
    pub(crate) fn owned_by(&self, plugin: &str) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            owner: Some(plugin.to_owned()),
        }
    }

    pub fn submit(&self, target: FoliaTaskTarget, task: OnceTask) -> FoliaTaskId {
        let id = FoliaTaskId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let mut queue = lock_queue(&self.inner.queue);
        queue.push_back(PendingFoliaTask {
            id,
            target,
            owner: self.owner.clone(),
            task,
        });
        id
    }

    /// Withdraws a submission that has not been drained yet, returning whether it was queued.
    pub(crate) fn cancel(&self, id: FoliaTaskId) -> bool {
        let mut queue = lock_queue(&self.inner.queue);
        let before = queue.len();
        queue.retain(|task| task.id != id);
        queue.len() != before
    }

    /// Drops queued submissions owned by `plugin`, returning how many were withdrawn.
    pub(crate) fn cancel_plugin(&self, plugin: &str) -> usize {
        let mut queue = lock_queue(&self.inner.queue);
        let before = queue.len();
        queue.retain(|task| task.owner.as_deref() != Some(plugin));
        before - queue.len()
    }

    pub fn pending_len(&self) -> usize {
        lock_queue(&self.inner.queue).len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending_len() == 0
    }

    pub(crate) fn drain(&self) -> Vec<PendingFoliaTask> {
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

/// Schedules work against a single entity. Entity ids are unique across every world on a
/// server, so retiring one world's entity never cancels another world's task.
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

pub(crate) enum TickTaskTarget {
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

impl TickTask {
    pub(crate) const fn target(&self) -> &TickTaskTarget {
        &self.target
    }
}

struct AsyncTask {
    plugin: String,
    next_run_at: Duration,
    period: Option<Duration>,
    callback: AsyncTaskCallback,
}

pub struct TestFoliaScheduler {
    handle: FoliaSchedulerHandle,
    next_id: Arc<AtomicU64>,
    current_tick: u64,
    async_clock: Duration,
    tick_tasks: BTreeMap<FoliaTaskId, TickTask>,
    async_tasks: BTreeMap<FoliaTaskId, AsyncTask>,
    states: BTreeMap<FoliaTaskId, TaskExecutionState>,
    running: BTreeSet<FoliaTaskId>,
    retired_entities: Arc<Mutex<BTreeSet<EntityId>>>,
    pending_retired: Vec<OnceTask>,
}

impl Default for TestFoliaScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl TestFoliaScheduler {
    pub fn new() -> Self {
        let next_id = Arc::new(AtomicU64::new(1));
        Self {
            handle: FoliaSchedulerHandle::with_id_source(Arc::clone(&next_id)),
            next_id,
            current_tick: 0,
            async_clock: Duration::ZERO,
            tick_tasks: BTreeMap::new(),
            async_tasks: BTreeMap::new(),
            states: BTreeMap::new(),
            running: BTreeSet::new(),
            retired_entities: Arc::new(Mutex::new(BTreeSet::new())),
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

    pub(crate) fn retired_entities(&self) -> Arc<Mutex<BTreeSet<EntityId>>> {
        Arc::clone(&self.retired_entities)
    }

    fn lock_retired(&self) -> std::sync::MutexGuard<'_, BTreeSet<EntityId>> {
        match self.retired_entities.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn is_retired(&self, entity: EntityId) -> bool {
        self.lock_retired().contains(&entity)
    }

    pub const fn elapsed_async(&self) -> Duration {
        self.async_clock
    }

    pub fn task_state(&self, id: FoliaTaskId) -> Option<TaskExecutionState> {
        self.states.get(&id).copied()
    }

    fn alloc_id(&mut self) -> FoliaTaskId {
        FoliaTaskId(self.next_id.fetch_add(1, Ordering::Relaxed))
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
            if self.is_retired(entity) {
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
        if removed_tick || removed_async {
            self.states.remove(&id);
            self.running.remove(&id);
            return Ok(());
        }
        if self.running.contains(&id) {
            self.states.insert(id, TaskExecutionState::CancelledRunning);
            return Ok(());
        }
        if self.handle.cancel(id) {
            return Ok(());
        }
        Err(SdkError::TaskNotFound(id.0))
    }

    fn cancel_plugin_tick(&mut self, plugin: &str) -> usize {
        let ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect();
        for &id in &ids {
            self.tick_tasks.remove(&id);
            self.states.remove(&id);
            self.running.remove(&id);
        }
        ids.len() + self.handle.cancel_plugin(plugin)
    }

    fn cancel_plugin_async(&mut self, plugin: &str) -> usize {
        let ids: Vec<FoliaTaskId> = self
            .async_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect();
        for &id in &ids {
            self.async_tasks.remove(&id);
            self.states.remove(&id);
            self.running.remove(&id);
        }
        ids.len() + self.handle.cancel_plugin(plugin)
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
                self.running.insert(id);
                due_tasks.push((id, task));
            }
        }
        (now, retired, due_tasks)
    }

    /// Marks every submission drained for this batch as in flight so it can be cancelled.
    pub(crate) fn begin_batch(&mut self, submitted: &[PendingFoliaTask]) {
        for task in submitted {
            self.running.insert(task.id());
        }
    }

    pub(crate) fn is_cancelled_running(&self, id: FoliaTaskId) -> bool {
        matches!(
            self.states.get(&id),
            Some(TaskExecutionState::CancelledRunning)
        )
    }

    pub(crate) fn is_retired_target(&self, target: &TickTaskTarget) -> bool {
        match target {
            TickTaskTarget::Entity { entity, .. } => self.is_retired(*entity),
            _ => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn state_len(&self) -> usize {
        self.states.len()
    }

    pub(crate) fn clear_task(&mut self, id: FoliaTaskId) {
        self.states.remove(&id);
        self.running.remove(&id);
    }

    pub(crate) fn finish_batch(&mut self) {
        for id in std::mem::take(&mut self.running) {
            if matches!(
                self.states.get(&id),
                Some(TaskExecutionState::Running | TaskExecutionState::CancelledRunning)
            ) {
                self.states.remove(&id);
            }
        }
    }

    pub(crate) fn finish_once_task(&mut self, id: FoliaTaskId) {
        self.states.remove(&id);
        self.running.remove(&id);
    }

    pub(crate) fn finish_tick_task(
        &mut self,
        id: FoliaTaskId,
        mut task: TickTask,
        now: u64,
        cancelled: bool,
    ) {
        self.running.remove(&id);
        let externally_cancelled = matches!(
            self.states.get(&id),
            Some(TaskExecutionState::Cancelled | TaskExecutionState::CancelledRunning)
        );
        if cancelled || externally_cancelled {
            self.states.remove(&id);
            return;
        }
        if self.is_retired_target(&task.target) {
            self.states.remove(&id);
            if let TickTaskTarget::Entity {
                retired: Some(cb), ..
            } = task.target
            {
                self.pending_retired.push(cb);
            }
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

    pub(crate) fn take_retired_callback(task: TickTask) -> Option<OnceTask> {
        match task.target {
            TickTaskTarget::Entity { retired, .. } => retired,
            _ => None,
        }
    }

    pub fn tick_with(&mut self, ctx: &mut dyn ServerContext) {
        let submitted = self.handle.drain();
        self.begin_batch(&submitted);
        let (now, retired, due_tasks) = self.drain_due_tick_tasks();

        for cb in retired {
            cb(ctx);
        }

        for (id, mut task) in due_tasks {
            if self.is_retired_target(task.target()) {
                self.clear_task(id);
                if let Some(cb) = Self::take_retired_callback(task) {
                    cb(ctx);
                }
                continue;
            }
            if self.is_cancelled_running(id) {
                self.clear_task(id);
                continue;
            }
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
        self.finish_batch();
    }

    fn run_submitted(&mut self, submitted: Vec<PendingFoliaTask>, ctx: &mut dyn ServerContext) {
        for task in submitted {
            let id = task.id();
            if !self.admits_submitted(&task) {
                self.cancel_submitted(id);
                continue;
            }
            if self.is_cancelled_running(id) {
                self.clear_task(id);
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
            FoliaTaskTarget::Entity(entity) => !self.is_retired(*entity),
            _ => true,
        }
    }

    pub(crate) fn begin_submitted(&mut self, id: FoliaTaskId) {
        self.states.insert(id, TaskExecutionState::Running);
    }

    pub(crate) fn cancel_submitted(&mut self, id: FoliaTaskId) {
        self.clear_task(id);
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
            self.running.insert(id);
            match task.callback {
                AsyncTaskCallback::Once(cb) => {
                    cb(&self.handle);
                    self.finish_once_task(id);
                }
                AsyncTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    cb(&mut handle, &self.handle);
                    if handle.is_cancelled() || self.is_cancelled_running(id) {
                        self.clear_task(id);
                    } else if let Some(next_run) =
                        task.period.and_then(|period| run_at.checked_add(period))
                    {
                        task.callback = AsyncTaskCallback::Repeating(cb);
                        task.next_run_at = next_run;
                        self.running.remove(&id);
                        self.states.insert(id, TaskExecutionState::Idle);
                        self.async_tasks.insert(id, task);
                    } else {
                        self.clear_task(id);
                    }
                }
            }
        }
        self.async_clock = target_time;
    }

    pub fn retire_entity(&mut self, entity: EntityId) -> usize {
        self.lock_retired().insert(entity);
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
                self.states.remove(&id);
                self.running.remove(&id);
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
        assert_eq!(sched.task_state(rep_id), None);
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
        assert_eq!(sched.task_state(id), None);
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
        assert_eq!(sched.task_state(entity_task), None);
        Ok(())
    }

    #[test]
    fn retired_entity_tasks_leave_no_cancelled_state() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let entity = EntityId::new(53);

        for _ in 0..16 {
            EntityScheduler::run_at_fixed_rate(
                &mut sched,
                "demo",
                entity,
                1,
                1,
                Box::new(|_ctx, _handle| {}),
                None,
            )?;
        }
        assert_eq!(sched.retire_entity(entity), 16);
        assert_eq!(sched.state_len(), 0);

        for _ in 0..16 {
            EntityScheduler::run_delayed(
                &mut sched,
                "demo",
                entity,
                1,
                Box::new(|_ctx| {}),
                Some(Box::new(|_ctx| {})),
            )?;
        }
        assert_eq!(sched.state_len(), 0);

        sched.advance_with(5, &mut host);
        assert_eq!(sched.state_len(), 0);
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

    #[test]
    fn submitted_and_scheduled_ids_share_one_namespace() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let submitted_hits = Arc::new(AtomicU32::new(0));
        let scheduled_hits = Arc::new(AtomicU32::new(0));
        let handle = sched.folia_handle();

        let hits = Arc::clone(&submitted_hits);
        let submitted = handle.submit(
            FoliaTaskTarget::Global,
            Box::new(move |_| {
                hits.fetch_add(1, Ordering::SeqCst);
            }),
        );

        let hits = Arc::clone(&scheduled_hits);
        let scheduled = GlobalRegionScheduler::run_at_fixed_rate(
            &mut sched,
            "demo",
            1,
            1,
            Box::new(move |_ctx, _handle| {
                hits.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        assert_ne!(submitted, scheduled);
        assert_eq!(GlobalRegionScheduler::cancel(&mut sched, submitted), Ok(()));
        assert_eq!(handle.pending_len(), 0);

        sched.advance_with(3, &mut host);
        assert_eq!(submitted_hits.load(Ordering::SeqCst), 0);
        assert_eq!(scheduled_hits.load(Ordering::SeqCst), 3);
        Ok(())
    }

    #[test]
    fn sibling_cancelled_in_same_tick_batch_never_runs_or_reschedules() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let b_hits = Arc::new(AtomicU32::new(0));
        let b_slot = Arc::new(Mutex::new(None));

        let slot = Arc::clone(&b_slot);
        GlobalRegionScheduler::run(
            &mut host,
            "demo",
            Box::new(move |ctx| {
                let target = slot.lock().ok().and_then(|slot| *slot);
                if let Some(id) = target {
                    assert_eq!(
                        GlobalRegionScheduler::cancel(ctx.global_scheduler_mut(), id),
                        Ok(())
                    );
                }
            }),
        )?;

        let hits = Arc::clone(&b_hits);
        let b_id = GlobalRegionScheduler::run_at_fixed_rate(
            &mut host,
            "demo",
            1,
            1,
            Box::new(move |_ctx, _handle| {
                hits.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        if let Ok(mut slot) = b_slot.lock() {
            *slot = Some(b_id);
        }

        host.tick_folia();
        assert_eq!(b_hits.load(Ordering::SeqCst), 0);
        assert_eq!(host.folia().task_state(b_id), None);

        host.tick_folia();
        assert_eq!(b_hits.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn cancelled_tasks_leave_no_state_behind() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        for _ in 0..64 {
            let id = GlobalRegionScheduler::run_at_fixed_rate(
                &mut sched,
                "demo",
                1,
                1,
                Box::new(|_ctx, _handle| {}),
            )?;
            assert_eq!(GlobalRegionScheduler::cancel(&mut sched, id), Ok(()));
            assert_eq!(sched.task_state(id), None);
        }
        for _ in 0..64 {
            let id = AsyncScheduler::run_delayed(
                &mut sched,
                "demo",
                Duration::from_millis(1),
                Box::new(|_handle: &FoliaSchedulerHandle| {}),
            )?;
            assert_eq!(AsyncScheduler::cancel(&mut sched, id), Ok(()));
            assert_eq!(sched.task_state(id), None);
        }
        Ok(())
    }
}
