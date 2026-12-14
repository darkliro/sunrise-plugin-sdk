use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::entity::EntityId;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::WorldId;
use crate::plugin::owner_generation_ceiling;
use crate::scheduler::BudgetTracker;
use crate::server::ServerContext;
use crate::spatial::ChunkPos;

pub use crate::scheduler::{TickBudget, TickBudgetTelemetry};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TaskExecutionState {
    Idle,
    Running,
    Cancelled,
    CancelledRunning,
}

/// Maximum number of pending (scheduled, queued, or retired) tasks a single plugin may hold.
pub const MAX_PENDING_TASKS: usize = 128;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged Folia token; only [`PluginContext`](crate::manager::PluginContext)
    /// mints one, and mutating calls borrow it.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::folia::FoliaOwner;
    /// let _ = FoliaOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::folia::FoliaOwner;
    /// let _ = FoliaOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: FoliaOwner) {}
    /// ```
    FoliaOwner
);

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

pub type OnceTask = Box<dyn FnOnce(&mut dyn ServerContext) + Send + Sync>;
pub type RepeatingTask = Box<dyn FnMut(&mut dyn ServerContext, &mut FoliaTaskHandle) + Send + Sync>;
/// Runs on an async worker thread; the handle is bound to the plugin that scheduled the task and
/// submits work back to a scheduler thread.
pub type AsyncOnceTask = Box<dyn FnOnce(&FoliaSchedulerHandle) + Send + Sync>;
pub type AsyncRepeatingTask =
    Box<dyn FnMut(&mut FoliaTaskHandle, &FoliaSchedulerHandle) + Send + Sync>;

/// Scheduler a task submitted through [`FoliaSchedulerHandle`] is destined for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FoliaTaskTarget {
    Global,
    Region { world: WorldId, chunk: ChunkPos },
    Entity(EntityId),
}

pub struct PendingFoliaTask {
    id: FoliaTaskId,
    target: FoliaTaskTarget,
    owner: Option<String>,
    generation: Option<u64>,
    task: OnceTask,
}

impl PendingFoliaTask {
    pub const fn id(&self) -> FoliaTaskId {
        self.id
    }

    pub const fn target(&self) -> &FoliaTaskTarget {
        &self.target
    }

    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    pub fn run(self, ctx: &mut dyn ServerContext) {
        (self.task)(ctx);
    }
}

struct FoliaHandleInner {
    next_id: Arc<AtomicU64>,
    queue: Mutex<VecDeque<PendingFoliaTask>>,
    revoked_before: Mutex<BTreeMap<String, u64>>,
}

/// Cheap, cloneable handle for submitting Folia work from contexts that cannot hold a
/// `&mut dyn ServerContext`, such as async callbacks. Submitted tasks are queued until the
/// owning server drains them on the matching scheduler.
///
/// Submissions are charged to the plugin the handle is bound to:
/// [`PluginContext::folia_handle`](crate::manager::PluginContext::folia_handle) returns an
/// owner-bound clone, which is what makes them count against that plugin's
/// [`MAX_PENDING_TASKS`] budget and lets [`FoliaHost::cancel_plugin`] withdraw them on disable.
/// Async callbacks get the same binding without capturing anything: the scheduler invokes them
/// with an owner-bound clone of its own handle, so `submit` calls inside an [`AsyncOnceTask`] or
/// [`AsyncRepeatingTask`] belong to the scheduling plugin. Capturing
/// `PluginContext::folia_handle()` at enable and using it inside the callback is equivalent and
/// remains supported.
#[derive(Clone)]
pub struct FoliaSchedulerHandle {
    inner: Arc<FoliaHandleInner>,
    owner: Option<String>,
    generation: Option<u64>,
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
                revoked_before: Mutex::new(BTreeMap::new()),
            }),
            owner: None,
            generation: None,
        }
    }

    /// Handle whose submissions are attributed to `plugin` and `generation` for revocation on
    /// disable.
    pub(crate) fn owned_by(&self, plugin: &str, generation: u64) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            owner: Some(plugin.to_owned()),
            generation: Some(generation),
        }
    }

    fn is_generation_revoked(&self, plugin: &str, generation: u64) -> bool {
        lock_revocations(&self.inner.revoked_before)
            .get(plugin)
            .is_some_and(|cutoff| generation <= *cutoff)
    }

    pub fn submit(&self, target: FoliaTaskTarget, task: OnceTask) -> SdkResult<FoliaTaskId> {
        if let (Some(plugin), Some(generation)) = (self.owner.as_deref(), self.generation)
            && self.is_generation_revoked(plugin, generation)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        let mut queue = lock_queue(&self.inner.queue);
        let pending = queue
            .iter()
            .filter(|queued| queued.owner == self.owner)
            .count();
        if pending >= MAX_PENDING_TASKS {
            return Err(SdkError::Schedule(ScheduleError::QueueFull {
                pending,
                cap: MAX_PENDING_TASKS,
            }));
        }
        let id = FoliaTaskId(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        queue.push_back(PendingFoliaTask {
            id,
            target,
            owner: self.owner.clone(),
            generation: self.generation,
            task,
        });
        Ok(id)
    }

    /// Withdraws a submission that has not been drained yet. Returns `None` when the task is not
    /// queued, or whether the owner matched and the task was removed.
    pub(crate) fn cancel_owned(&self, plugin: &str, id: FoliaTaskId) -> Option<bool> {
        let mut queue = lock_queue(&self.inner.queue);
        let position = queue.iter().position(|task| task.id == id)?;
        if queue[position].owner.as_deref() != Some(plugin) {
            return Some(false);
        }
        queue.remove(position);
        Some(true)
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

    pub(crate) fn requeue_front(&self, tasks: Vec<PendingFoliaTask>) {
        let mut queue = lock_queue(&self.inner.queue);
        for task in tasks.into_iter().rev() {
            queue.push_front(task);
        }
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

fn lock_revocations(
    revoked: &Mutex<BTreeMap<String, u64>>,
) -> std::sync::MutexGuard<'_, BTreeMap<String, u64>> {
    match revoked.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub trait GlobalRegionScheduler {
    fn run(&mut self, owner: &FoliaOwner, task: OnceTask) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()>;
}

pub trait RegionScheduler {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()>;
}

/// Schedules work against a single entity. Entity ids are unique across every world on a
/// server, so retiring one world's entity never cancels another world's task.
pub trait EntityScheduler {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        delay: u64,
        period: u64,
        task: RepeatingTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()>;
}

pub trait AsyncScheduler {
    fn run_now(&mut self, owner: &FoliaOwner, task: AsyncOnceTask) -> SdkResult<FoliaTaskId>;

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId>;

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId>;

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()>;
}

/// Host-only cancellation surface; plugins never see it through [`ServerContext`].
pub trait FoliaHost: ServerContext {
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
    generation: u64,
    target: TickTaskTarget,
    next_run_tick: u64,
    period: Option<u64>,
    pub(crate) callback: TickTaskCallback,
}

pub(crate) struct PendingRetiredTask {
    pub(crate) plugin: String,
    pub(crate) generation: u64,
    pub(crate) task: OnceTask,
}

impl TickTask {
    pub(crate) const fn target(&self) -> &TickTaskTarget {
        &self.target
    }

    pub(crate) fn plugin(&self) -> &str {
        &self.plugin
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }
}

struct AsyncTask {
    plugin: String,
    generation: u64,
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
    owners: BTreeMap<FoliaTaskId, String>,
    running: BTreeSet<FoliaTaskId>,
    retired_entities: Arc<Mutex<BTreeSet<EntityId>>>,
    pending_retired: Vec<PendingRetiredTask>,
    budget: BudgetTracker,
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
            owners: BTreeMap::new(),
            running: BTreeSet::new(),
            retired_entities: Arc::new(Mutex::new(BTreeSet::new())),
            pending_retired: Vec::new(),
            budget: BudgetTracker::new(TickBudget::default()),
        }
    }

    pub const fn current_tick(&self) -> u64 {
        self.current_tick
    }

    pub fn set_tick_budget(&mut self, budget: TickBudget) {
        self.budget.set_budget(budget);
    }

    pub fn tick_budget(&self) -> TickBudget {
        self.budget.budget()
    }

    pub fn tick_budget_telemetry(&self, plugin: &str) -> TickBudgetTelemetry {
        self.budget.telemetry(plugin)
    }

    pub fn is_over_budget(&self, plugin: &str) -> bool {
        self.budget.is_over_budget(plugin)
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

    fn pending_count(&self, plugin: &str) -> usize {
        let tick = self
            .tick_tasks
            .values()
            .filter(|task| task.plugin == plugin)
            .count();
        let async_tasks = self
            .async_tasks
            .values()
            .filter(|task| task.plugin == plugin)
            .count();
        tick + async_tasks + self.pending_retired_for(plugin)
    }

    fn pending_retired_for(&self, plugin: &str) -> usize {
        self.pending_retired
            .iter()
            .filter(|entry| entry.plugin == plugin)
            .count()
    }

    fn ensure_capacity(&self, plugin: &str) -> SdkResult<()> {
        let pending = self.pending_count(plugin);
        if pending >= MAX_PENDING_TASKS {
            return Err(SdkError::Schedule(ScheduleError::QueueFull {
                pending,
                cap: MAX_PENDING_TASKS,
            }));
        }
        Ok(())
    }

    pub(crate) fn generation_valid(&self, plugin: &str, generation: u64) -> bool {
        !self.handle.is_generation_revoked(plugin, generation)
    }

    pub(crate) fn record_run(&mut self, plugin: &str, elapsed: Duration) {
        self.budget.record_run(plugin, elapsed);
    }

    pub(crate) fn record_skip(&mut self, plugin: &str) {
        self.budget.record_skip(plugin);
    }

    fn ensure_owner(&self, owner: &FoliaOwner) -> SdkResult<()> {
        if !self.generation_valid(owner.plugin(), owner.generation()) {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn store_retired(&mut self, plugin: &str, generation: u64, task: OnceTask) {
        self.pending_retired.push(PendingRetiredTask {
            plugin: plugin.to_owned(),
            generation,
            task,
        });
    }

    fn schedule_tick_task(
        &mut self,
        plugin: &str,
        generation: u64,
        target: TickTaskTarget,
        delay: u64,
        period: Option<u64>,
        callback: TickTaskCallback,
    ) -> SdkResult<FoliaTaskId> {
        if self.budget.is_over_budget(plugin) {
            return Err(SdkError::Schedule(ScheduleError::TickBudgetExceeded));
        }
        self.ensure_capacity(plugin)?;
        let id = self.alloc_id();
        if let TickTaskTarget::Entity { entity, retired } = target {
            if self.is_retired(entity) {
                if let Some(cb) = retired {
                    self.store_retired(plugin, generation, cb);
                }
                return Ok(id);
            }
            self.tick_tasks.insert(
                id,
                TickTask {
                    plugin: plugin.to_string(),
                    generation,
                    target: TickTaskTarget::Entity { entity, retired },
                    next_run_tick: self.current_tick.saturating_add(delay),
                    period,
                    callback,
                },
            );
            self.owners.insert(id, plugin.to_string());
        } else {
            self.tick_tasks.insert(
                id,
                TickTask {
                    plugin: plugin.to_string(),
                    generation,
                    target,
                    next_run_tick: self.current_tick.saturating_add(delay),
                    period,
                    callback,
                },
            );
            self.owners.insert(id, plugin.to_string());
        }
        self.states.insert(id, TaskExecutionState::Idle);
        Ok(id)
    }

    fn schedule_async_task(
        &mut self,
        plugin: &str,
        generation: u64,
        delay: Duration,
        period: Option<Duration>,
        callback: AsyncTaskCallback,
    ) -> SdkResult<FoliaTaskId> {
        if self.budget.is_over_budget(plugin) {
            return Err(SdkError::Schedule(ScheduleError::TickBudgetExceeded));
        }
        self.ensure_capacity(plugin)?;
        let id = self.alloc_id();
        self.async_tasks.insert(
            id,
            AsyncTask {
                plugin: plugin.to_string(),
                generation,
                next_run_at: self.async_clock.saturating_add(delay),
                period,
                callback,
            },
        );
        self.owners.insert(id, plugin.to_string());
        self.states.insert(id, TaskExecutionState::Idle);
        Ok(id)
    }

    fn owner_of(&self, id: FoliaTaskId) -> Option<&str> {
        self.owners.get(&id).map(String::as_str)
    }

    fn cancel_any(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin();
        let scheduled = self.tick_tasks.contains_key(&id) || self.async_tasks.contains_key(&id);
        if scheduled {
            if self.owner_of(id) != Some(plugin) {
                return Err(SdkError::TaskNotFound(id.0));
            }
            self.tick_tasks.remove(&id);
            self.async_tasks.remove(&id);
            self.states.remove(&id);
            self.owners.remove(&id);
            self.running.remove(&id);
            return Ok(());
        }
        if self.running.contains(&id) {
            if self.owner_of(id) != Some(plugin) {
                return Err(SdkError::TaskNotFound(id.0));
            }
            self.states.insert(id, TaskExecutionState::CancelledRunning);
            return Ok(());
        }
        match self.handle.cancel_owned(plugin, id) {
            Some(true) => Ok(()),
            Some(false) | None => Err(SdkError::TaskNotFound(id.0)),
        }
    }

    /// Host-only: drops every task owned by `plugin` across tick, async, retired, and queued work.
    pub fn cancel_all_for_plugin(&mut self, plugin: &str) -> usize {
        lock_revocations(&self.handle.inner.revoked_before)
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let tick = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect::<Vec<_>>();
        let async_tasks = self
            .async_tasks
            .iter()
            .filter_map(|(&id, task)| (task.plugin == plugin).then_some(id))
            .collect::<Vec<_>>();
        let mut removed = 0;
        for id in tick.iter().chain(async_tasks.iter()) {
            self.tick_tasks.remove(id);
            self.async_tasks.remove(id);
            self.states.remove(id);
            self.owners.remove(id);
            self.running.remove(id);
            removed += 1;
        }
        let before = self.pending_retired.len();
        self.pending_retired.retain(|entry| entry.plugin != plugin);
        removed += before - self.pending_retired.len();
        let stale_in_flight: Vec<FoliaTaskId> = self
            .owners
            .iter()
            .filter_map(|(&id, owner)| (owner == plugin).then_some(id))
            .collect();
        for id in stale_in_flight {
            self.states.remove(&id);
            self.owners.remove(&id);
            self.running.remove(&id);
        }
        removed + self.handle.cancel_plugin(plugin)
    }

    pub(crate) fn drain_due_tick_tasks(
        &mut self,
    ) -> (u64, Vec<PendingRetiredTask>, Vec<(FoliaTaskId, TickTask)>) {
        self.current_tick = self.current_tick.saturating_add(1);
        self.budget.begin_tick();
        let now = self.current_tick;
        let retired_all = std::mem::take(&mut self.pending_retired);
        let retired: Vec<PendingRetiredTask> = retired_all
            .into_iter()
            .filter(|entry| self.generation_valid(&entry.plugin, entry.generation))
            .collect();

        let due_ids: Vec<FoliaTaskId> = self
            .tick_tasks
            .iter()
            .filter_map(|(&id, task)| (task.next_run_tick <= now).then_some(id))
            .collect();

        let mut due_tasks = Vec::with_capacity(due_ids.len());
        for id in due_ids {
            if let Some(task) = self.tick_tasks.remove(&id) {
                if !self.generation_valid(&task.plugin, task.generation) {
                    self.clear_task(id);
                    continue;
                }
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
            if let Some(owner) = task.owner() {
                self.owners.insert(task.id(), owner.to_owned());
            }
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
        self.owners.remove(&id);
        self.running.remove(&id);
    }

    pub(crate) fn finish_batch(&mut self) {
        for id in std::mem::take(&mut self.running) {
            if matches!(
                self.states.get(&id),
                Some(TaskExecutionState::Running | TaskExecutionState::CancelledRunning)
            ) {
                self.states.remove(&id);
                self.owners.remove(&id);
            }
        }
    }

    pub(crate) fn finish_once_task(&mut self, id: FoliaTaskId) {
        self.states.remove(&id);
        self.owners.remove(&id);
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
        if cancelled
            || externally_cancelled
            || !self.generation_valid(&task.plugin, task.generation)
        {
            self.states.remove(&id);
            self.owners.remove(&id);
            return;
        }
        if self.is_retired_target(&task.target) {
            self.states.remove(&id);
            self.owners.remove(&id);
            let plugin = task.plugin;
            let generation = task.generation;
            if let TickTaskTarget::Entity {
                retired: Some(cb), ..
            } = task.target
            {
                self.store_retired(&plugin, generation, cb);
            }
            return;
        }
        if let Some(period) = task.period {
            task.next_run_tick = now.saturating_add(period);
            self.states.insert(id, TaskExecutionState::Idle);
            self.tick_tasks.insert(id, task);
        } else {
            self.states.remove(&id);
            self.owners.remove(&id);
        }
    }

    pub(crate) fn take_retired_callback(task: TickTask) -> Option<OnceTask> {
        match task.target {
            TickTaskTarget::Entity { retired, .. } => retired,
            _ => None,
        }
    }

    pub(crate) fn defer_tick_task(&mut self, id: FoliaTaskId, mut task: TickTask, now: u64) {
        task.next_run_tick = now;
        self.states.insert(id, TaskExecutionState::Idle);
        self.running.remove(&id);
        self.tick_tasks.insert(id, task);
    }

    pub fn tick_with(&mut self, ctx: &mut dyn ServerContext) {
        let submitted = self.handle.drain();
        self.begin_batch(&submitted);
        let (now, retired, due_tasks) = self.drain_due_tick_tasks();

        for entry in retired {
            if !self.generation_valid(&entry.plugin, entry.generation) {
                continue;
            }
            if self.budget.is_over_budget(&entry.plugin) {
                self.budget.record_skip(&entry.plugin);
                self.pending_retired.push(entry);
                continue;
            }
            let started = Instant::now();
            let _ = catch_unwind(AssertUnwindSafe(|| (entry.task)(ctx)));
            self.budget.record_run(&entry.plugin, started.elapsed());
        }

        for (id, mut task) in due_tasks {
            if !self.generation_valid(&task.plugin, task.generation) {
                self.clear_task(id);
                continue;
            }
            if self.budget.is_over_budget(&task.plugin) {
                self.budget.record_skip(&task.plugin);
                self.defer_tick_task(id, task, now);
                continue;
            }
            if self.is_retired_target(task.target()) {
                let plugin = task.plugin.clone();
                self.clear_task(id);
                if let Some(cb) = Self::take_retired_callback(task) {
                    let started = Instant::now();
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(ctx)));
                    self.budget.record_run(&plugin, started.elapsed());
                }
                continue;
            }
            if self.is_cancelled_running(id) {
                self.clear_task(id);
                continue;
            }
            match task.callback {
                TickTaskCallback::Once(cb) => {
                    let started = Instant::now();
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(ctx)));
                    self.budget.record_run(&task.plugin, started.elapsed());
                    self.finish_once_task(id);
                }
                TickTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    let started = Instant::now();
                    let panicked =
                        catch_unwind(AssertUnwindSafe(|| cb(ctx, &mut handle))).is_err();
                    self.budget.record_run(&task.plugin, started.elapsed());
                    if panicked {
                        self.clear_task(id);
                    } else {
                        task.callback = TickTaskCallback::Repeating(cb);
                        self.finish_tick_task(id, task, now, handle.is_cancelled());
                    }
                }
            }
        }

        self.run_submitted(submitted, ctx);
        self.finish_batch();
    }

    fn run_submitted(&mut self, submitted: Vec<PendingFoliaTask>, ctx: &mut dyn ServerContext) {
        let mut deferred = Vec::new();
        for task in submitted {
            let id = task.id();
            let plugin = task.owner().map(str::to_owned);
            if !self.admits_submitted(&task) {
                self.cancel_submitted(id);
                continue;
            }
            if self.is_cancelled_running(id) {
                self.clear_task(id);
                continue;
            }
            if let Some(plugin) = plugin.as_deref()
                && self.budget.is_over_budget(plugin)
            {
                self.budget.record_skip(plugin);
                self.states.remove(&id);
                self.owners.remove(&id);
                self.running.remove(&id);
                deferred.push(task);
                continue;
            }
            self.begin_submitted(id);
            let started = Instant::now();
            let _ = catch_unwind(AssertUnwindSafe(|| task.run(ctx)));
            if let Some(plugin) = plugin.as_deref() {
                self.budget.record_run(plugin, started.elapsed());
            }
            self.finish_once_task(id);
        }
        if !deferred.is_empty() {
            self.handle.requeue_front(deferred);
        }
    }

    pub(crate) fn defer_retired(&mut self, entry: PendingRetiredTask) {
        self.pending_retired.push(entry);
    }

    /// Whether a submitted task is still owned by a non-revoked generation and targets a live entity,
    /// shared with hosts that tick manually.
    pub(crate) fn admits_submitted(&self, task: &PendingFoliaTask) -> bool {
        if let (Some(plugin), Some(generation)) = (task.owner(), task.generation())
            && !self.generation_valid(plugin, generation)
        {
            return false;
        }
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
            if !self.generation_valid(&task.plugin, task.generation) {
                self.clear_task(id);
                continue;
            }
            self.states.insert(id, TaskExecutionState::Running);
            self.running.insert(id);
            // The callback only sees `&FoliaSchedulerHandle`; a local owner-bound clone makes its
            // submissions belong to the plugin that scheduled the task (cap + cancellation).
            let owned = self.handle.owned_by(&task.plugin, task.generation);
            match task.callback {
                AsyncTaskCallback::Once(cb) => {
                    let _ = catch_unwind(AssertUnwindSafe(|| cb(&owned)));
                    self.finish_once_task(id);
                }
                AsyncTaskCallback::Repeating(mut cb) => {
                    let mut handle = FoliaTaskHandle::new(id);
                    let panicked =
                        catch_unwind(AssertUnwindSafe(|| cb(&mut handle, &owned))).is_err();
                    if panicked
                        || handle.is_cancelled()
                        || self.is_cancelled_running(id)
                        || !self.generation_valid(&task.plugin, task.generation)
                    {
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
                self.owners.remove(&id);
                self.running.remove(&id);
                let plugin = task.plugin;
                let generation = task.generation;
                if let TickTaskTarget::Entity {
                    retired: Some(cb), ..
                } = task.target
                {
                    self.store_retired(&plugin, generation, cb);
                }
            }
        }
        count
    }

    pub fn retire_entity_with(&mut self, entity: EntityId, ctx: &mut dyn ServerContext) -> usize {
        let count = self.retire_entity(entity);
        let retired = std::mem::take(&mut self.pending_retired);
        for entry in retired {
            if !self.generation_valid(&entry.plugin, entry.generation) {
                continue;
            }
            let _ = catch_unwind(AssertUnwindSafe(|| (entry.task)(ctx)));
        }
        count
    }
}

impl GlobalRegionScheduler for TestFoliaScheduler {
    fn run(&mut self, owner: &FoliaOwner, task: OnceTask) -> SdkResult<FoliaTaskId> {
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Global,
            1,
            None,
            TickTaskCallback::Once(task),
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Global,
            delay,
            None,
            TickTaskCallback::Once(task),
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: u64,
        period: u64,
        task: RepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Global,
            delay,
            Some(period),
            TickTaskCallback::Repeating(task),
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(owner, id)
    }
}

impl RegionScheduler for TestFoliaScheduler {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            1,
            None,
            TickTaskCallback::Once(task),
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        world: WorldId,
        chunk: ChunkPos,
        delay: u64,
        task: OnceTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            delay,
            None,
            TickTaskCallback::Once(task),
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
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Region {
                _world: world,
                _chunk: chunk,
            },
            delay,
            Some(period),
            TickTaskCallback::Repeating(task),
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(owner, id)
    }
}

impl EntityScheduler for TestFoliaScheduler {
    fn run(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Entity { entity, retired },
            1,
            None,
            TickTaskCallback::Once(task),
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        entity: EntityId,
        delay: u64,
        task: OnceTask,
        retired: Option<OnceTask>,
    ) -> SdkResult<FoliaTaskId> {
        validate_tick_delay(delay)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Entity { entity, retired },
            delay,
            None,
            TickTaskCallback::Once(task),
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
        validate_tick_delay(delay)?;
        validate_tick_period(period)?;
        self.ensure_owner(owner)?;
        self.schedule_tick_task(
            owner.plugin(),
            owner.generation(),
            TickTaskTarget::Entity { entity, retired },
            delay,
            Some(period),
            TickTaskCallback::Repeating(task),
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(owner, id)
    }
}

impl AsyncScheduler for TestFoliaScheduler {
    fn run_now(&mut self, owner: &FoliaOwner, task: AsyncOnceTask) -> SdkResult<FoliaTaskId> {
        self.ensure_owner(owner)?;
        self.schedule_async_task(
            owner.plugin(),
            owner.generation(),
            Duration::ZERO,
            None,
            AsyncTaskCallback::Once(task),
        )
    }

    fn run_delayed(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        task: AsyncOnceTask,
    ) -> SdkResult<FoliaTaskId> {
        self.ensure_owner(owner)?;
        self.schedule_async_task(
            owner.plugin(),
            owner.generation(),
            delay,
            None,
            AsyncTaskCallback::Once(task),
        )
    }

    fn run_at_fixed_rate(
        &mut self,
        owner: &FoliaOwner,
        delay: Duration,
        period: Duration,
        task: AsyncRepeatingTask,
    ) -> SdkResult<FoliaTaskId> {
        validate_async_period(period)?;
        self.ensure_owner(owner)?;
        self.schedule_async_task(
            owner.plugin(),
            owner.generation(),
            delay,
            Some(period),
            AsyncTaskCallback::Repeating(task),
        )
    }

    fn cancel(&mut self, owner: &FoliaOwner, id: FoliaTaskId) -> SdkResult<()> {
        self.cancel_any(owner, id)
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
            &FoliaOwner::new("demo"),
            Box::new(move |ctx| {
                once_hits.fetch_add(1, Ordering::SeqCst);
                ctx.broadcast(&Component::text("once"));
            }),
        )?;

        let rep_hits = Arc::clone(&hits);
        let rep_id = GlobalRegionScheduler::run_at_fixed_rate(
            &mut sched,
            &FoliaOwner::new("demo"),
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
            &FoliaOwner::new("demo"),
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
            &FoliaOwner::new("demo"),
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
            let id = threaded
                .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))
                .unwrap_or_else(|_| panic!("first submission must fit"));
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

        let local_id = handle
            .submit(FoliaTaskTarget::Entity(EntityId::new(3)), Box::new(|_| {}))
            .unwrap_or_else(|_| panic!("second submission must fit"));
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
            &FoliaOwner::new("demo"),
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
                if !matches!(joined, Ok(Ok(_))) {
                    panic!("submission thread panicked or was rejected");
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
            )?;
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
        )?;
        let g = Arc::clone(&global_hits);
        handle.submit(
            FoliaTaskTarget::Global,
            Box::new(move |_ctx| {
                g.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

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
                &FoliaOwner::new("demo"),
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
                &FoliaOwner::new("demo"),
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
        handle
            .submit(
                FoliaTaskTarget::Global,
                Box::new(move |_ctx| {
                    f.fetch_add(1, Ordering::SeqCst);
                    let _ = nested.submit(
                        FoliaTaskTarget::Global,
                        Box::new(move |_ctx| {
                            s.fetch_add(1, Ordering::SeqCst);
                        }),
                    );
                }),
            )
            .unwrap_or_else(|_| panic!("submission must fit"));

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
        let handle = sched
            .folia_handle()
            .owned_by("demo", FoliaOwner::new("demo").generation());

        let hits = Arc::clone(&submitted_hits);
        let submitted = handle.submit(
            FoliaTaskTarget::Global,
            Box::new(move |_| {
                hits.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let hits = Arc::clone(&scheduled_hits);
        let scheduled = GlobalRegionScheduler::run_at_fixed_rate(
            &mut sched,
            &FoliaOwner::new("demo"),
            1,
            1,
            Box::new(move |_ctx, _handle| {
                hits.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        assert_ne!(submitted, scheduled);
        assert_eq!(
            GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("demo"), submitted),
            Ok(())
        );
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
            &FoliaOwner::new("demo"),
            Box::new(move |ctx| {
                let target = slot.lock().ok().and_then(|slot| *slot);
                if let Some(id) = target {
                    assert_eq!(
                        GlobalRegionScheduler::cancel(
                            ctx.global_scheduler_mut(),
                            &FoliaOwner::new("demo"),
                            id
                        ),
                        Ok(())
                    );
                }
            }),
        )?;

        let hits = Arc::clone(&b_hits);
        let b_id = GlobalRegionScheduler::run_at_fixed_rate(
            &mut host,
            &FoliaOwner::new("demo"),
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
                &FoliaOwner::new("demo"),
                1,
                1,
                Box::new(|_ctx, _handle| {}),
            )?;
            assert_eq!(
                GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("demo"), id),
                Ok(())
            );
            assert_eq!(sched.task_state(id), None);
        }
        for _ in 0..64 {
            let id = AsyncScheduler::run_delayed(
                &mut sched,
                &FoliaOwner::new("demo"),
                Duration::from_millis(1),
                Box::new(|_handle: &FoliaSchedulerHandle| {}),
            )?;
            assert_eq!(
                AsyncScheduler::cancel(&mut sched, &FoliaOwner::new("demo"), id),
                Ok(())
            );
            assert_eq!(sched.task_state(id), None);
        }
        Ok(())
    }

    #[test]
    fn pending_task_cap_is_enforced_per_plugin() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        for _ in 0..MAX_PENDING_TASKS {
            GlobalRegionScheduler::run(&mut sched, &FoliaOwner::new("hog"), Box::new(|_ctx| {}))?;
        }
        assert!(matches!(
            GlobalRegionScheduler::run(&mut sched, &FoliaOwner::new("hog"), Box::new(|_ctx| {})),
            Err(SdkError::Schedule(ScheduleError::QueueFull { .. }))
        ));
        GlobalRegionScheduler::run(&mut sched, &FoliaOwner::new("other"), Box::new(|_ctx| {}))?;

        let mut async_sched = TestFoliaScheduler::new();
        for _ in 0..MAX_PENDING_TASKS {
            AsyncScheduler::run_now(
                &mut async_sched,
                &FoliaOwner::new("hog"),
                Box::new(|_handle| {}),
            )?;
        }
        assert!(matches!(
            AsyncScheduler::run_now(
                &mut async_sched,
                &FoliaOwner::new("hog"),
                Box::new(|_handle| {})
            ),
            Err(SdkError::Schedule(ScheduleError::QueueFull { .. }))
        ));
        Ok(())
    }

    #[test]
    fn pending_retired_tasks_are_capped_and_isolate_panics() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let entity = EntityId::new(88);
        sched.retire_entity(entity);
        for _ in 0..MAX_PENDING_TASKS {
            EntityScheduler::run_delayed(
                &mut sched,
                &FoliaOwner::new("hog"),
                entity,
                1,
                Box::new(|_ctx| {}),
                Some(Box::new(|_ctx| {})),
            )?;
        }
        assert!(matches!(
            EntityScheduler::run_delayed(
                &mut sched,
                &FoliaOwner::new("hog"),
                entity,
                1,
                Box::new(|_ctx| {}),
                Some(Box::new(|_ctx| {}))
            ),
            Err(SdkError::Schedule(ScheduleError::QueueFull { .. }))
        ));

        let mut host = LiveServerHost::new();
        let mut panicked = TestFoliaScheduler::new();
        let retired = EntityId::new(91);
        panicked.retire_entity(retired);
        EntityScheduler::run_delayed(
            &mut panicked,
            &FoliaOwner::new("demo"),
            retired,
            1,
            Box::new(|_ctx| {}),
            Some(Box::new(|_ctx| panic!("retired panic"))),
        )?;
        let hits = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&hits);
        EntityScheduler::run_delayed(
            &mut panicked,
            &FoliaOwner::new("demo"),
            retired,
            1,
            Box::new(|_ctx| {}),
            Some(Box::new(move |_ctx| {
                counted.fetch_add(1, Ordering::SeqCst);
            })),
        )?;

        panicked.tick_with(&mut host);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(panicked.state_len(), 0);
        Ok(())
    }

    #[test]
    fn cancel_all_for_plugin_clears_async_and_queued_work_only_for_that_plugin() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let owned = Arc::new(AtomicU32::new(0));
        let sibling = Arc::new(AtomicU32::new(0));

        let demo = Arc::clone(&owned);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("demo"),
            Box::new(move |_handle| {
                demo.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let other = Arc::clone(&sibling);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("sibling"),
            Box::new(move |_handle| {
                other.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        GlobalRegionScheduler::run(&mut sched, &FoliaOwner::new("demo"), Box::new(|_ctx| {}))?;
        sched
            .folia_handle()
            .owned_by("demo", FoliaOwner::new("demo").generation())
            .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))?;

        assert_eq!(sched.cancel_all_for_plugin("demo"), 3);
        sched.advance_async(Duration::from_millis(1));
        sched.tick_with(&mut host);
        assert_eq!(owned.load(Ordering::SeqCst), 0);
        assert_eq!(sibling.load(Ordering::SeqCst), 1);
        assert_eq!(sched.state_len(), 0);
        Ok(())
    }

    #[test]
    fn handle_submit_cap_is_enforced_per_plugin() -> SdkResult<()> {
        let handle = FoliaSchedulerHandle::new();
        let hog = handle.owned_by("hog", FoliaOwner::new("hog").generation());
        assert_eq!(FoliaOwner::new("hog").plugin_name(), "hog");
        for _ in 0..MAX_PENDING_TASKS {
            hog.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))?;
        }
        assert!(matches!(
            hog.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {})),
            Err(SdkError::Schedule(ScheduleError::QueueFull { .. }))
        ));
        handle
            .owned_by("other", FoliaOwner::new("other").generation())
            .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))?;
        handle.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))?;
        Ok(())
    }

    #[test]
    fn cancel_requires_the_owning_token() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let id =
            GlobalRegionScheduler::run(&mut sched, &FoliaOwner::new("owner"), Box::new(|_ctx| {}))?;
        assert_eq!(
            GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("thief"), id),
            Err(SdkError::TaskNotFound(id.0))
        );
        assert!(sched.task_state(id).is_some());
        assert_eq!(
            GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("owner"), id),
            Ok(())
        );
        Ok(())
    }

    #[test]
    fn async_callback_submissions_are_charged_to_the_scheduling_plugin() -> SdkResult<()> {
        const ATTEMPTS: u32 = 400;
        let mut sched = TestFoliaScheduler::new();
        let accepted = Arc::new(AtomicU32::new(0));
        let refused = Arc::new(AtomicU32::new(0));
        let wrong_error = Arc::new(AtomicBool::new(false));

        let ok = Arc::clone(&accepted);
        let no = Arc::clone(&refused);
        let wrong = Arc::clone(&wrong_error);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("burst"),
            Box::new(move |handle| {
                for _ in 0..ATTEMPTS {
                    match handle.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {})) {
                        Ok(_) => {
                            ok.fetch_add(1, Ordering::SeqCst);
                        }
                        Err(SdkError::Schedule(ScheduleError::QueueFull { pending, cap })) => {
                            if pending != MAX_PENDING_TASKS || cap != MAX_PENDING_TASKS {
                                wrong.store(true, Ordering::SeqCst);
                            }
                            no.fetch_add(1, Ordering::SeqCst);
                        }
                        Err(_) => {
                            wrong.store(true, Ordering::SeqCst);
                            no.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
            }),
        )?;
        sched.advance_async(Duration::from_millis(1));

        assert_eq!(accepted.load(Ordering::SeqCst), MAX_PENDING_TASKS as u32);
        assert_eq!(
            refused.load(Ordering::SeqCst),
            ATTEMPTS - MAX_PENDING_TASKS as u32
        );
        assert!(
            !wrong_error.load(Ordering::SeqCst),
            "the cap error must name the scheduling plugin"
        );
        assert_eq!(sched.folia_handle().pending_len(), MAX_PENDING_TASKS);

        // The measured 128/272/0: withdrawal works only if the callback submissions are owned.
        assert_eq!(sched.cancel_all_for_plugin("burst"), MAX_PENDING_TASKS);
        assert!(sched.folia_handle().is_empty());
        Ok(())
    }

    #[test]
    fn async_callback_caps_are_separate_per_plugin() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let alpha = Arc::new(AtomicU32::new(0));
        let beta = Arc::new(AtomicU32::new(0));

        let a = Arc::clone(&alpha);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("alpha"),
            Box::new(move |handle| {
                for _ in 0..(MAX_PENDING_TASKS * 2) {
                    if handle
                        .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))
                        .is_ok()
                    {
                        a.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }),
        )?;
        let b = Arc::clone(&beta);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("beta"),
            Box::new(move |handle| {
                for _ in 0..MAX_PENDING_TASKS {
                    if handle
                        .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))
                        .is_ok()
                    {
                        b.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }),
        )?;
        sched.advance_async(Duration::from_millis(1));

        assert_eq!(alpha.load(Ordering::SeqCst), MAX_PENDING_TASKS as u32);
        assert_eq!(beta.load(Ordering::SeqCst), MAX_PENDING_TASKS as u32);
        assert_eq!(sched.folia_handle().pending_len(), MAX_PENDING_TASKS * 2);

        assert_eq!(sched.cancel_all_for_plugin("alpha"), MAX_PENDING_TASKS);
        assert_eq!(sched.folia_handle().pending_len(), MAX_PENDING_TASKS);
        Ok(())
    }

    #[test]
    fn foreign_plugin_cannot_cancel_async_callback_submissions() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let submitted: Arc<Mutex<Vec<FoliaTaskId>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&submitted);
        AsyncScheduler::run_now(
            &mut sched,
            &FoliaOwner::new("victim"),
            Box::new(move |handle| {
                for _ in 0..3 {
                    let id = handle
                        .submit(FoliaTaskTarget::Global, Box::new(|_ctx| {}))
                        .unwrap_or_else(|_| panic!("submission must fit"));
                    if let Ok(mut ids) = sink.lock() {
                        ids.push(id);
                    }
                }
            }),
        )?;
        sched.advance_async(Duration::from_millis(1));

        let ids = submitted.lock().map(|ids| ids.clone()).unwrap_or_default();
        assert_eq!(ids.len(), 3);
        for id in &ids {
            assert_eq!(
                GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("thief"), *id),
                Err(SdkError::TaskNotFound(id.0))
            );
        }
        assert_eq!(sched.folia_handle().pending_len(), 3);

        assert_eq!(
            GlobalRegionScheduler::cancel(&mut sched, &FoliaOwner::new("victim"), ids[0]),
            Ok(())
        );
        assert_eq!(sched.folia_handle().pending_len(), 2);
        Ok(())
    }

    #[test]
    fn repeating_async_callback_submissions_are_owned_too() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let submitted = Arc::new(AtomicU32::new(0));
        let failed = Arc::new(AtomicU32::new(0));

        let s = Arc::clone(&submitted);
        let f = Arc::clone(&failed);
        AsyncScheduler::run_at_fixed_rate(
            &mut sched,
            &FoliaOwner::new("repeat"),
            Duration::from_millis(1),
            Duration::from_millis(1),
            Box::new(
                move |_handle: &mut FoliaTaskHandle, scheduler: &FoliaSchedulerHandle| {
                    match scheduler.submit(FoliaTaskTarget::Global, Box::new(|_ctx| {})) {
                        Ok(_) => {
                            s.fetch_add(1, Ordering::SeqCst);
                        }
                        Err(_) => {
                            f.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                },
            ),
        )?;
        sched.advance_async(Duration::from_millis(1));

        assert_eq!(submitted.load(Ordering::SeqCst), 1);
        assert_eq!(failed.load(Ordering::SeqCst), 0);
        assert_eq!(sched.folia_handle().pending_len(), 1);

        // One repeating async task plus the one queued submission it owns.
        assert_eq!(sched.cancel_all_for_plugin("repeat"), 2);
        assert!(sched.folia_handle().is_empty());
        Ok(())
    }

    #[test]
    fn tick_budget_defers_due_and_submitted_tasks_per_plugin_until_next_tick() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        sched.set_tick_budget(TickBudget::new(
            Duration::from_micros(500),
            Duration::from_millis(1),
        ));
        let hot = FoliaOwner::new("hot");
        let cool = FoliaOwner::new("cool");

        let hot_hits = Arc::new(AtomicU32::new(0));
        let hot_second_hits = Arc::new(AtomicU32::new(0));
        let cool_hits = Arc::new(AtomicU32::new(0));
        let hot_submitted = Arc::new(AtomicU32::new(0));
        let cool_submitted = Arc::new(AtomicU32::new(0));

        let h = Arc::clone(&hot_hits);
        GlobalRegionScheduler::run_delayed(
            &mut sched,
            &hot,
            1,
            Box::new(move |_| {
                std::thread::sleep(Duration::from_millis(3));
                h.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let h = Arc::clone(&hot_second_hits);
        let hot_second = GlobalRegionScheduler::run_delayed(
            &mut sched,
            &hot,
            1,
            Box::new(move |_| {
                h.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let c = Arc::clone(&cool_hits);
        GlobalRegionScheduler::run_delayed(
            &mut sched,
            &cool,
            1,
            Box::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let h = Arc::clone(&hot_submitted);
        sched
            .folia_handle()
            .owned_by("hot", hot.generation())
            .submit(
                FoliaTaskTarget::Global,
                Box::new(move |_| {
                    h.fetch_add(1, Ordering::SeqCst);
                }),
            )?;
        let c = Arc::clone(&cool_submitted);
        sched
            .folia_handle()
            .owned_by("cool", cool.generation())
            .submit(
                FoliaTaskTarget::Global,
                Box::new(move |_| {
                    c.fetch_add(1, Ordering::SeqCst);
                }),
            )?;

        sched.tick_with(&mut host);
        assert_eq!(hot_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_second_hits.load(Ordering::SeqCst), 0);
        assert_eq!(cool_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_submitted.load(Ordering::SeqCst), 0);
        assert_eq!(cool_submitted.load(Ordering::SeqCst), 1);
        assert_eq!(sched.folia_handle().pending_len(), 1);
        assert!(sched.is_over_budget("hot"));
        assert!(!sched.is_over_budget("cool"));
        assert!(sched.task_state(hot_second).is_some());

        let telemetry = sched.tick_budget_telemetry("hot");
        assert_eq!(telemetry.hard_overruns, 1);
        assert_eq!(telemetry.soft_overruns, 1);
        assert_eq!(telemetry.skipped_tasks, 2);
        assert!(telemetry.max_tick_nanos >= Duration::from_millis(1).as_nanos() as u64);

        assert!(matches!(
            GlobalRegionScheduler::run(&mut sched, &hot, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::TickBudgetExceeded))
        ));

        sched.tick_with(&mut host);
        assert_eq!(hot_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_second_hits.load(Ordering::SeqCst), 1);
        assert_eq!(hot_submitted.load(Ordering::SeqCst), 1);
        assert_eq!(sched.folia_handle().pending_len(), 0);
        assert!(sched.task_state(hot_second).is_none());
        assert!(!sched.is_over_budget("hot"));
        GlobalRegionScheduler::run(&mut sched, &hot, Box::new(|_| {}))?;
        Ok(())
    }

    #[test]
    fn cancel_all_revokes_generation_and_no_old_task_runs() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let old = FoliaOwner::new("alpha");
        let runs = Arc::new(AtomicU32::new(0));

        let r = Arc::clone(&runs);
        let tick_id = GlobalRegionScheduler::run(
            &mut sched,
            &old,
            Box::new(move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        let r = Arc::clone(&runs);
        let async_id = AsyncScheduler::run_now(
            &mut sched,
            &old,
            Box::new(move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        assert_eq!(sched.cancel_all_for_plugin("alpha"), 2);
        assert_eq!(sched.cancel_all_for_plugin("alpha"), 0);
        assert_eq!(
            GlobalRegionScheduler::cancel(&mut sched, &old, tick_id),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        );
        assert_eq!(
            AsyncScheduler::cancel(&mut sched, &old, async_id),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        );
        assert!(matches!(
            GlobalRegionScheduler::run(&mut sched, &old, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));

        sched.advance_with(3, &mut host);
        sched.advance_async(Duration::from_millis(10));
        assert_eq!(runs.load(Ordering::SeqCst), 0);

        let fresh = FoliaOwner::new("alpha");
        let fresh_runs = Arc::new(AtomicU32::new(0));
        let r = Arc::clone(&fresh_runs);
        GlobalRegionScheduler::run(
            &mut sched,
            &fresh,
            Box::new(move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        sched.advance_with(1, &mut host);
        assert_eq!(fresh_runs.load(Ordering::SeqCst), 1);
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn cancel_all_drops_pending_retired_callbacks_by_generation() -> SdkResult<()> {
        let mut sched = TestFoliaScheduler::new();
        let mut host = LiveServerHost::new();
        let old = FoliaOwner::new("alpha");
        let entity = EntityId::new(99);
        let retired_runs = Arc::new(AtomicU32::new(0));

        let r = Arc::clone(&retired_runs);
        EntityScheduler::run_delayed(
            &mut sched,
            &old,
            entity,
            5,
            Box::new(|_| {}),
            Some(Box::new(move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            })),
        )?;
        assert_eq!(sched.retire_entity(entity), 1);
        assert_eq!(sched.cancel_all_for_plugin("alpha"), 1);
        sched.advance_with(3, &mut host);
        assert_eq!(retired_runs.load(Ordering::SeqCst), 0);
        Ok(())
    }
}
