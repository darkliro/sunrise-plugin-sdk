use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, Instant};

use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::plugin::owner_generation_ceiling;

/// Soft and hard wall-time budgets for one plugin's work inside a single tick.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TickBudget {
    soft: Duration,
    hard: Duration,
}

impl TickBudget {
    pub const DEFAULT_SOFT: Duration = Duration::from_millis(2);
    pub const DEFAULT_HARD: Duration = Duration::from_millis(5);

    pub const fn new(soft: Duration, hard: Duration) -> Self {
        Self { soft, hard }
    }

    pub const fn soft(&self) -> Duration {
        self.soft
    }

    pub const fn hard(&self) -> Duration {
        self.hard
    }
}

impl Default for TickBudget {
    fn default() -> Self {
        Self {
            soft: Self::DEFAULT_SOFT,
            hard: Self::DEFAULT_HARD,
        }
    }
}

/// Cumulative tick-budget counters observed for one plugin.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TickBudgetTelemetry {
    pub soft_overruns: u64,
    pub hard_overruns: u64,
    pub skipped_tasks: u64,
    pub max_tick_nanos: u64,
}

#[derive(Debug)]
pub(crate) struct BudgetTracker {
    budget: TickBudget,
    spent: BTreeMap<String, Duration>,
    soft_hit: BTreeSet<String>,
    over_budget: BTreeSet<String>,
    telemetry: BTreeMap<String, TickBudgetTelemetry>,
}

impl BudgetTracker {
    pub(crate) fn new(budget: TickBudget) -> Self {
        Self {
            budget,
            spent: BTreeMap::new(),
            soft_hit: BTreeSet::new(),
            over_budget: BTreeSet::new(),
            telemetry: BTreeMap::new(),
        }
    }

    pub(crate) fn begin_tick(&mut self) {
        self.spent.clear();
        self.soft_hit.clear();
        self.over_budget.clear();
    }

    pub(crate) fn is_over_budget(&self, plugin: &str) -> bool {
        self.over_budget.contains(plugin)
    }

    pub(crate) fn record_run(&mut self, plugin: &str, elapsed: Duration) {
        let total = {
            let spent = self
                .spent
                .entry(plugin.to_owned())
                .or_insert(Duration::ZERO);
            *spent = spent.saturating_add(elapsed);
            *spent
        };
        let hit_soft =
            total >= self.budget.soft && self.soft_hit.insert(plugin.to_owned());
        let hit_hard =
            total >= self.budget.hard && self.over_budget.insert(plugin.to_owned());
        let nanos = u64::try_from(total.as_nanos()).unwrap_or(u64::MAX);
        let telemetry = self.telemetry.entry(plugin.to_owned()).or_default();
        if nanos > telemetry.max_tick_nanos {
            telemetry.max_tick_nanos = nanos;
        }
        if hit_soft {
            telemetry.soft_overruns = telemetry.soft_overruns.saturating_add(1);
        }
        if hit_hard {
            telemetry.hard_overruns = telemetry.hard_overruns.saturating_add(1);
        }
    }

    pub(crate) fn record_skip(&mut self, plugin: &str) {
        let telemetry = self.telemetry.entry(plugin.to_owned()).or_default();
        telemetry.skipped_tasks = telemetry.skipped_tasks.saturating_add(1);
    }

    pub(crate) fn budget(&self) -> TickBudget {
        self.budget
    }

    pub(crate) fn set_budget(&mut self, budget: TickBudget) {
        self.budget = budget;
    }

    pub(crate) fn telemetry(&self, plugin: &str) -> TickBudgetTelemetry {
        self.telemetry.get(plugin).copied().unwrap_or_default()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TaskId(pub u64);

impl TaskId {
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TaskSchedule {
    Immediate,
    Delayed(u64),
    Repeating { delay: u64, period: u64 },
}

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged scheduler token; only [`PluginContext`](crate::manager::PluginContext)
    /// mints one, and mutating calls borrow it.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::scheduler::SchedulerOwner;
    /// let _ = SchedulerOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::scheduler::SchedulerOwner;
    /// let _ = SchedulerOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: SchedulerOwner) {}
    /// ```
    SchedulerOwner
);

#[derive(Debug)]
pub struct TaskHandle {
    task_id: TaskId,
    cancelled_self: bool,
    pending_cancels: Vec<TaskId>,
}

impl TaskHandle {
    pub fn new(task_id: TaskId) -> Self {
        Self {
            task_id,
            cancelled_self: false,
            pending_cancels: Vec::new(),
        }
    }

    pub const fn task_id(&self) -> TaskId {
        self.task_id
    }

    pub fn cancel_self(&mut self) {
        self.cancelled_self = true;
    }

    pub fn cancel(&mut self, id: TaskId) {
        if id == self.task_id {
            self.cancelled_self = true;
        } else {
            self.pending_cancels.push(id);
        }
    }

    pub const fn is_self_cancelled(&self) -> bool {
        self.cancelled_self
    }

    pub fn drain_cancels(&mut self) -> Vec<TaskId> {
        std::mem::take(&mut self.pending_cancels)
    }
}

/// Owner-bound task scheduler.
///
/// Every mutating operation takes a [`SchedulerOwner`] minted by
/// [`PluginContext`](crate::manager::PluginContext), mirroring the Folia scheduler: a plugin can
/// only register and cancel work under its own name, and cancelling another plugin's task fails
/// with [`SdkError::TaskNotFound`] rather than reaching across the ownership boundary.
///
/// Bulk teardown by name is deliberately **not** on this trait. It is a host concern, exactly
/// like [`FoliaHost::cancel_plugin`](crate::folia::FoliaHost::cancel_plugin), and lives on
/// [`PluginHost::cancel_plugin_tasks`](crate::server::PluginHost::cancel_plugin_tasks).
pub trait Scheduler {
    /// Schedules work whose callback receives **no** [`ServerContext`](crate::server::ServerContext).
    ///
    /// The name says what the signature cannot: the callback gets only a [`TaskHandle`], so it
    /// cannot touch a world, a player, or the event bus. Use the Folia entity/region schedulers
    /// when a repeating task must reach the server
    /// ([`EntityScheduler::run_at_fixed_rate`](crate::folia::EntityScheduler::run_at_fixed_rate)
    /// passes `&mut dyn ServerContext` on every run). Passing the server from this scheduler
    /// would be a real API change, not a rename, and is deferred.
    fn schedule_without_server(
        &mut self,
        owner: &SchedulerOwner,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
    ) -> SdkResult<TaskId>;

    /// Cancels `id` when it belongs to `owner`; a foreign id is `SdkError::TaskNotFound`.
    ///
    /// Implementations must honour the same ownership for [`TaskHandle::cancel`]: a callback may
    /// only reach tasks of its own plugin, because a `TaskId` is a guessable counter.
    fn cancel(&mut self, owner: &SchedulerOwner, id: TaskId) -> SdkResult<()>;

    fn is_scheduled(&self, id: TaskId) -> bool;

    fn current_tick(&self) -> u64;
}

struct ScheduledTask {
    plugin: String,
    generation: u64,
    next_run_tick: u64,
    period: Option<u64>,
    callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
}

pub struct TestScheduler {
    current_tick: u64,
    next_id: u64,
    tasks: BTreeMap<TaskId, ScheduledTask>,
    revoked_before: BTreeMap<String, u64>,
    budget: BudgetTracker,
}

impl Default for TestScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl TestScheduler {
    pub fn new() -> Self {
        Self {
            current_tick: 0,
            next_id: 1,
            tasks: BTreeMap::new(),
            revoked_before: BTreeMap::new(),
            budget: BudgetTracker::new(TickBudget::default()),
        }
    }

    fn generation_valid(&self, plugin: &str, generation: u64) -> bool {
        !self
            .revoked_before
            .get(plugin)
            .is_some_and(|cutoff| generation <= *cutoff)
    }

    fn ensure_owner(&self, owner: &SchedulerOwner) -> SdkResult<()> {
        if !self.generation_valid(owner.plugin(), owner.generation()) {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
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

    pub fn tick(&mut self) {
        self.tick_at(self.current_tick.saturating_add(1));
    }

    /// Advances to `now` (never backwards) and runs due tasks, returning how many callbacks ran.
    pub fn tick_at(&mut self, now: u64) -> usize {
        if now > self.current_tick {
            self.current_tick = now;
            self.budget.begin_tick();
        }
        let now = self.current_tick;

        let due_ids: Vec<TaskId> = self
            .tasks
            .iter()
            .filter_map(|(&id, task)| (task.next_run_tick <= now).then_some(id))
            .collect();

        let mut ran = 0;
        for id in due_ids {
            let Some(mut task) = self.tasks.remove(&id) else {
                continue;
            };
            if !self.generation_valid(&task.plugin, task.generation) {
                continue;
            }
            if self.budget.is_over_budget(&task.plugin) {
                self.budget.record_skip(&task.plugin);
                self.tasks.insert(id, task);
                continue;
            }

            let started = Instant::now();
            let mut handle = TaskHandle::new(id);
            (task.callback)(&mut handle);
            self.budget.record_run(&task.plugin, started.elapsed());
            ran += 1;

            // A handle can only cancel inside its own plugin: `TaskId` is a guessable counter,
            // so an unchecked drain would let one plugin cancel another's task from its callback.
            for target_id in handle.drain_cancels() {
                if self
                    .tasks
                    .get(&target_id)
                    .is_some_and(|target| target.plugin == task.plugin)
                {
                    self.tasks.remove(&target_id);
                }
            }

            if !handle.is_self_cancelled()
                && let Some(period) = task.period
                && self.generation_valid(&task.plugin, task.generation)
            {
                task.next_run_tick = now.saturating_add(period);
                self.tasks.insert(id, task);
            }
        }
        ran
    }

    pub fn advance(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.tick();
        }
    }

    pub fn active_count(&self) -> usize {
        self.tasks.len()
    }

    /// Host-only teardown: drops every task registered under `plugin`, returning how many were
    /// removed. Mirrors [`TestFoliaScheduler::cancel_all_for_plugin`](crate::folia::TestFoliaScheduler::cancel_all_for_plugin);
    /// plugins cancel their own work through [`Scheduler::cancel`] with a [`SchedulerOwner`].
    pub fn cancel_plugin_tasks(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.tasks.len();
        self.tasks.retain(|_, task| task.plugin != plugin);
        before - self.tasks.len()
    }
}

impl Scheduler for TestScheduler {
    fn schedule_without_server(
        &mut self,
        owner: &SchedulerOwner,
        schedule: TaskSchedule,
        callback: Box<dyn FnMut(&mut TaskHandle) + Send + Sync>,
    ) -> SdkResult<TaskId> {
        self.ensure_owner(owner)?;
        if self.budget.is_over_budget(owner.plugin()) {
            return Err(SdkError::Schedule(ScheduleError::TickBudgetExceeded));
        }
        let (next_run_tick, period) = match schedule {
            TaskSchedule::Immediate => (self.current_tick, None),
            TaskSchedule::Delayed(delay) => (self.current_tick.saturating_add(delay), None),
            TaskSchedule::Repeating { delay, period } => {
                if period == 0 {
                    return Err(SdkError::InvalidArgument(
                        "repeating task period must be greater than 0".to_owned(),
                    ));
                }
                (self.current_tick.saturating_add(delay), Some(period))
            }
        };

        let id = TaskId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);

        self.tasks.insert(
            id,
            ScheduledTask {
                plugin: owner.plugin().to_owned(),
                generation: owner.generation(),
                next_run_tick,
                period,
                callback,
            },
        );

        Ok(id)
    }

    fn cancel(&mut self, owner: &SchedulerOwner, id: TaskId) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        match self.tasks.get(&id) {
            Some(task) if task.plugin == owner.plugin() => {
                self.tasks.remove(&id);
                Ok(())
            }
            _ => Err(SdkError::TaskNotFound(id.0)),
        }
    }

    fn is_scheduled(&self, id: TaskId) -> bool {
        self.tasks.contains_key(&id)
    }

    fn current_tick(&self) -> u64 {
        self.current_tick
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn push_log(log: &Arc<Mutex<Vec<String>>>, entry: impl Into<String>) {
        if let Ok(mut guard) = log.lock() {
            guard.push(entry.into());
        }
    }

    fn read_log(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        log.lock().map(|g| g.clone()).unwrap_or_default()
    }

    #[test]
    fn immediate_runs_once_on_next_tick_in_task_id_order() {
        let mut sched = TestScheduler::new();
        let log = Arc::new(Mutex::new(Vec::new()));

        let log1 = Arc::clone(&log);
        let id1 = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Immediate,
            Box::new(move |_| push_log(&log1, "first")),
        );
        let log2 = Arc::clone(&log);
        let id2 = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Immediate,
            Box::new(move |_| push_log(&log2, "second")),
        );

        let Ok(id1) = id1 else {
            panic!("expected schedule ok");
        };
        let Ok(id2) = id2 else {
            panic!("expected schedule ok");
        };
        assert!(id1 < id2);
        assert_eq!(sched.active_count(), 2);
        assert!(sched.is_scheduled(id1));

        sched.tick();
        assert_eq!(sched.current_tick(), 1);
        assert_eq!(read_log(&log), vec!["first", "second"]);
        assert_eq!(sched.active_count(), 0);
        assert!(!sched.is_scheduled(id1));

        sched.advance(3);
        assert_eq!(read_log(&log), vec!["first", "second"]);
    }

    #[test]
    fn delayed_runs_at_exact_tick() {
        let mut sched = TestScheduler::new();
        let count = Arc::new(Mutex::new(0u32));

        let c = Arc::clone(&count);
        let Ok(id) = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Delayed(4),
            Box::new(move |_| {
                if let Ok(mut g) = c.lock() {
                    *g += 1;
                }
            }),
        ) else {
            panic!("expected schedule ok");
        };

        sched.advance(3);
        assert_eq!(sched.current_tick(), 3);
        assert_eq!(count.lock().map(|g| *g).unwrap_or(99), 0);
        assert!(sched.is_scheduled(id));

        sched.tick();
        assert_eq!(sched.current_tick(), 4);
        assert_eq!(count.lock().map(|g| *g).unwrap_or(99), 1);
        assert!(!sched.is_scheduled(id));

        sched.advance(5);
        assert_eq!(count.lock().map(|g| *g).unwrap_or(99), 1);
    }

    #[test]
    fn repeating_runs_at_delay_then_every_period() {
        let mut sched = TestScheduler::new();
        let runs = Arc::new(Mutex::new(0u32));

        let r = Arc::clone(&runs);
        let Ok(id) = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Repeating {
                delay: 2,
                period: 3,
            },
            Box::new(move |_| {
                if let Ok(mut g) = r.lock() {
                    *g += 1;
                }
            }),
        ) else {
            panic!("expected schedule ok");
        };

        sched.tick();
        assert_eq!(runs.lock().map(|g| *g).unwrap_or(99), 0);
        sched.tick();
        assert_eq!(runs.lock().map(|g| *g).unwrap_or(99), 1);
        sched.advance(2);
        assert_eq!(runs.lock().map(|g| *g).unwrap_or(99), 1);
        sched.tick();
        assert_eq!(runs.lock().map(|g| *g).unwrap_or(99), 2);
        assert!(sched.is_scheduled(id));
    }

    #[test]
    fn repeating_period_zero_is_rejected() {
        let mut sched = TestScheduler::new();
        let res = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 0,
            },
            Box::new(|_| {}),
        );
        assert!(matches!(res, Err(SdkError::InvalidArgument(_))));
        assert_eq!(sched.active_count(), 0);
    }

    #[test]
    fn repeating_task_self_cancel_matches_oracle() {
        let mut sched = TestScheduler::new();
        let invocations = Arc::new(Mutex::new(0u32));

        let inv = Arc::clone(&invocations);
        let Ok(id) = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |handle| {
                if let Ok(mut g) = inv.lock() {
                    *g += 1;
                    if *g == 2 {
                        handle.cancel_self();
                    }
                }
            }),
        ) else {
            panic!("expected schedule ok");
        };

        sched.advance(5);
        assert_eq!(invocations.lock().map(|g| *g).unwrap_or(99), 2);
        assert!(!sched.is_scheduled(id));
        assert_eq!(sched.active_count(), 0);
    }

    #[test]
    fn task_cancels_sibling_task_matches_oracle() {
        let mut sched = TestScheduler::new();
        let a_runs = Arc::new(Mutex::new(0u32));
        let b_runs = Arc::new(Mutex::new(0u32));

        let b_slot: Arc<Mutex<Option<TaskId>>> = Arc::new(Mutex::new(None));

        let a_runs_c = Arc::clone(&a_runs);
        let b_slot_c = Arc::clone(&b_slot);
        let Ok(id_a) = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |handle| {
                if let Ok(mut g) = a_runs_c.lock() {
                    *g += 1;
                    if *g == 1
                        && let Ok(slot) = b_slot_c.lock()
                        && let Some(target) = *slot
                    {
                        handle.cancel(target);
                    }
                }
            }),
        ) else {
            panic!("expected schedule ok");
        };

        let b_runs_c = Arc::clone(&b_runs);
        let Ok(id_b) = sched.schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |_| {
                if let Ok(mut g) = b_runs_c.lock() {
                    *g += 1;
                }
            }),
        ) else {
            panic!("expected schedule ok");
        };

        if let Ok(mut slot) = b_slot.lock() {
            *slot = Some(id_b);
        }

        sched.advance(3);
        assert_eq!(a_runs.lock().map(|g| *g).unwrap_or(99), 3);
        assert_eq!(b_runs.lock().map(|g| *g).unwrap_or(99), 0);
        assert!(sched.is_scheduled(id_a));
        assert!(!sched.is_scheduled(id_b));
    }

    #[test]
    fn cancel_and_host_teardown() {
        let mut sched = TestScheduler::new();

        let Ok(id1) = sched.schedule_without_server(
            &SchedulerOwner::new("alpha"),
            TaskSchedule::Delayed(10),
            Box::new(|_| {}),
        ) else {
            panic!("expected schedule ok");
        };
        let Ok(id2) = sched.schedule_without_server(
            &SchedulerOwner::new("alpha"),
            TaskSchedule::Delayed(10),
            Box::new(|_| {}),
        ) else {
            panic!("expected schedule ok");
        };
        let Ok(id3) = sched.schedule_without_server(
            &SchedulerOwner::new("beta"),
            TaskSchedule::Delayed(10),
            Box::new(|_| {}),
        ) else {
            panic!("expected schedule ok");
        };

        assert_eq!(sched.cancel(&SchedulerOwner::new("alpha"), id1), Ok(()));
        assert_eq!(
            sched.cancel(&SchedulerOwner::new("alpha"), id1),
            Err(SdkError::TaskNotFound(id1.0))
        );
        assert_eq!(
            sched.cancel(&SchedulerOwner::new("alpha"), TaskId(999)),
            Err(SdkError::TaskNotFound(999))
        );

        assert_eq!(sched.cancel_plugin_tasks("alpha"), 1);
        assert!(!sched.is_scheduled(id2));
        assert!(sched.is_scheduled(id3));
        assert_eq!(sched.active_count(), 1);
    }

    /// The oracle that used to live in `tests/layer2_oracles.rs`: self-cancel, then a sibling
    /// cancel inside one plugin. It moved in-crate because minting a token is crate-private, which
    /// is exactly the property that keeps a plugin from forging one.
    #[test]
    fn oracle_reentrancy_scheduler_self_cancel_and_sibling_cancel() -> SdkResult<()> {
        use std::sync::{Arc, Mutex};

        let mut scheduler = TestScheduler::new();
        let invocations = Arc::new(Mutex::new(0_u32));
        let invocations_cb = Arc::clone(&invocations);
        let task_id = scheduler.schedule_without_server(
            &SchedulerOwner::new("oracle"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |handle: &mut TaskHandle| {
                if let Ok(mut count) = invocations_cb.lock() {
                    *count += 1;
                    if *count == 2 {
                        handle.cancel_self();
                    }
                }
            }),
        )?;

        scheduler.advance(5);
        assert_eq!(invocations.lock().map(|c| *c).unwrap_or(0), 2);
        assert!(!scheduler.is_scheduled(task_id));

        let mut sibling_scheduler = TestScheduler::new();
        let a_count = Arc::new(Mutex::new(0_u32));
        let b_after_cancel = Arc::new(Mutex::new(0_u32));
        let b_cancelled = Arc::new(Mutex::new(false));

        let b_after_cb = Arc::clone(&b_after_cancel);
        let b_cancelled_cb = Arc::clone(&b_cancelled);
        let task_b = sibling_scheduler.schedule_without_server(
            &SchedulerOwner::new("oracle"),
            TaskSchedule::Repeating {
                delay: 1,
                period: 1,
            },
            Box::new(move |_handle: &mut TaskHandle| {
                if b_cancelled_cb.lock().map(|flag| *flag).unwrap_or(false)
                    && let Ok(mut count) = b_after_cb.lock()
                {
                    *count += 1;
                }
            }),
        )?;

        let a_count_cb = Arc::clone(&a_count);
        let b_cancelled_a = Arc::clone(&b_cancelled);
        sibling_scheduler.schedule_without_server(
            &SchedulerOwner::new("oracle"),
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |handle: &mut TaskHandle| {
                if let Ok(mut count) = a_count_cb.lock() {
                    *count += 1;
                    if *count == 1 {
                        handle.cancel(task_b);
                        if let Ok(mut flag) = b_cancelled_a.lock() {
                            *flag = true;
                        }
                    }
                }
            }),
        )?;

        sibling_scheduler.advance(3);
        assert_eq!(a_count.lock().map(|c| *c).unwrap_or(0), 3);
        assert_eq!(b_after_cancel.lock().map(|c| *c).unwrap_or(99), 0);
        assert!(!sibling_scheduler.is_scheduled(task_b));
        Ok(())
    }

    #[test]
    fn a_callback_cannot_cancel_another_plugins_task() -> SdkResult<()> {
        let mut scheduler = TestScheduler::new();
        let victim = scheduler.schedule_without_server(
            &SchedulerOwner::new("beta"),
            TaskSchedule::Repeating {
                delay: 1,
                period: 1,
            },
            Box::new(|_handle: &mut TaskHandle| {}),
        )?;

        scheduler.schedule_without_server(
            &SchedulerOwner::new("alpha"),
            TaskSchedule::Immediate,
            Box::new(move |handle: &mut TaskHandle| handle.cancel(victim)),
        )?;

        scheduler.advance(1);
        assert!(
            scheduler.is_scheduled(victim),
            "a guessed TaskId must not let a callback cancel another plugin's task"
        );
        Ok(())
    }

    #[test]
    fn scheduler_owner_cannot_cancel_another_plugins_tasks() {
        let mut sched = TestScheduler::new();
        let alpha = SchedulerOwner::new("alpha");
        let rogue = SchedulerOwner::new("rogue");

        let Ok(victim) =
            sched.schedule_without_server(&alpha, TaskSchedule::Delayed(10), Box::new(|_| {}))
        else {
            panic!("expected schedule ok");
        };
        assert_eq!(alpha.plugin_name(), "alpha");

        // Token-bound cancellation stops at the ownership boundary.
        assert_eq!(
            sched.cancel(&rogue, victim),
            Err(SdkError::TaskNotFound(victim.0))
        );
        assert!(sched.is_scheduled(victim));

        // The real owner still can.
        assert_eq!(sched.cancel(&alpha, victim), Ok(()));
        assert!(!sched.is_scheduled(victim));
    }

    #[test]
    fn tick_budget_skips_only_the_over_budget_plugins_remaining_tasks() -> SdkResult<()> {
        let mut sched = TestScheduler::new();
        sched.set_tick_budget(TickBudget::new(
            Duration::from_micros(500),
            Duration::from_millis(1),
        ));
        let hot = SchedulerOwner::new("hot");
        let cool = SchedulerOwner::new("cool");
        let run_log = Arc::new(Mutex::new(Vec::new()));

        let log = Arc::clone(&run_log);
        sched.schedule_without_server(
            &hot,
            TaskSchedule::Immediate,
            Box::new(move |_| {
                std::thread::sleep(Duration::from_millis(3));
                push_log(&log, "hot-1");
            }),
        )?;
        let log = Arc::clone(&run_log);
        let hot_second = sched.schedule_without_server(
            &hot,
            TaskSchedule::Immediate,
            Box::new(move |_| push_log(&log, "hot-2")),
        )?;
        let log = Arc::clone(&run_log);
        sched.schedule_without_server(
            &cool,
            TaskSchedule::Immediate,
            Box::new(move |_| push_log(&log, "cool-1")),
        )?;

        assert_eq!(sched.tick_at(1), 2);
        assert_eq!(read_log(&run_log), vec!["hot-1", "cool-1"]);
        assert!(sched.is_scheduled(hot_second));
        assert!(sched.is_over_budget("hot"));
        assert!(!sched.is_over_budget("cool"));

        let telemetry = sched.tick_budget_telemetry("hot");
        assert_eq!(telemetry.hard_overruns, 1);
        assert_eq!(telemetry.soft_overruns, 1);
        assert_eq!(telemetry.skipped_tasks, 1);
        assert!(telemetry.max_tick_nanos >= Duration::from_millis(1).as_nanos() as u64);

        assert!(matches!(
            sched.schedule_without_server(&hot, TaskSchedule::Immediate, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::TickBudgetExceeded))
        ));
        assert!(
            sched
                .schedule_without_server(&cool, TaskSchedule::Immediate, Box::new(|_| {}))
                .is_ok()
        );

        assert_eq!(sched.tick_at(2), 2);
        assert_eq!(read_log(&run_log), vec!["hot-1", "cool-1", "hot-2"]);
        assert!(!sched.is_scheduled(hot_second));
        assert!(!sched.is_over_budget("hot"));
        assert!(
            sched
                .schedule_without_server(&hot, TaskSchedule::Immediate, Box::new(|_| {}))
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn cancel_plugin_tasks_revokes_generation_and_no_old_task_runs() -> SdkResult<()> {
        let mut sched = TestScheduler::new();
        let old = SchedulerOwner::new("alpha");
        let runs = Arc::new(Mutex::new(0u32));
        let r = Arc::clone(&runs);
        let old_id = sched.schedule_without_server(
            &old,
            TaskSchedule::Repeating {
                delay: 0,
                period: 1,
            },
            Box::new(move |_| {
                if let Ok(mut count) = r.lock() {
                    *count += 1;
                }
            }),
        )?;
        assert_eq!(sched.cancel_plugin_tasks("alpha"), 1);
        assert!(!sched.is_scheduled(old_id));
        assert_eq!(sched.cancel_plugin_tasks("alpha"), 0);
        assert_eq!(
            sched.cancel(&old, old_id),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        );
        assert!(matches!(
            sched.schedule_without_server(&old, TaskSchedule::Immediate, Box::new(|_| {})),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        sched.advance(3);
        assert_eq!(runs.lock().map(|c| *c).unwrap_or(99), 0);

        let fresh = SchedulerOwner::new("alpha");
        let fresh_runs = Arc::new(Mutex::new(0u32));
        let r = Arc::clone(&fresh_runs);
        sched.schedule_without_server(
            &fresh,
            TaskSchedule::Immediate,
            Box::new(move |_| {
                if let Ok(mut count) = r.lock() {
                    *count += 1;
                }
            }),
        )?;
        sched.advance(1);
        assert_eq!(fresh_runs.lock().map(|c| *c).unwrap_or(99), 1);
        assert_eq!(runs.lock().map(|c| *c).unwrap_or(99), 0);
        Ok(())
    }
}
