//! Event registration and dispatch.
//!
//! Dispatch is fail-closed by construction. [`dispatch_event`] and [`dispatch_sub_event`] accept
//! only [`Cancellable`] events and use the deny path: the first handler fault cancels the event,
//! stops the remaining siblings, and returns [`SdkError::PluginError`] naming the plugin and
//! subscription.
//!
//! Notification-only events that a host cannot cancel take the explicitly named observe path,
//! [`dispatch_event_observe`] and [`dispatch_sub_event_observe`]. It catches a panicking handler,
//! reports it through the panic-free fault reporter, and keeps dispatching the remaining
//! siblings; it returns `Ok(())`. The event keeps whatever the failed handler mutated before it
//! panicked, because a panicked handler cannot be rolled back. For a [`SubEvent`], if any
//! parent-phase handler faults, `apply_parent` is skipped so a half-mutated parent is never
//! copied into the child.
//!
//! [`dispatch_level_event`](crate::level::dispatch_level_event) is the level-scoped notification
//! path and follows the observe semantics.
//!
//! Both paths also keep a bounded ring of the last faults on the bus, readable with
//! [`EventBus::faults`]. Writing a record is part of the reporting path, so it never runs user
//! code and never panics.
//!
//! Containment requires `panic = "unwind"`. Under `panic = "abort"` the process terminates
//! before any guard can run, so the crate refuses to build in that mode.

use std::any::{Any, TypeId};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::capabilities::BatchRegion;
use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::level::LevelContext;
use crate::lifecycle::PluginLogger;
use crate::panic::record_fault;
use crate::server::{MAX_DISPATCH_DEPTH, ServerContext};
use crate::spatial::BlockPos;
use crate::world::BlockState;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
#[non_exhaustive]
pub enum EventPriority {
    Lowest = 0,
    Low = 1,
    #[default]
    Normal = 2,
    High = 3,
    Highest = 4,
    Monitor = 5,
}

impl EventPriority {
    pub const fn slot(self) -> u8 {
        self as u8
    }
}

pub trait Cancellable {
    fn is_cancelled(&self) -> bool;
    fn set_cancelled(&mut self, cancelled: bool);
}

pub trait SubEvent: 'static {
    type Parent: 'static;
    fn to_parent(&self) -> Self::Parent;
    fn apply_parent(&mut self, parent: Self::Parent);
}

/// Plugin-to-plugin message on a named channel; only `PluginContext` can mint one, so `source_plugin` is unforgeable.
///
/// The 5.0 cut deleted the marker `Event` trait: dispatch is generic over `E: 'static`, so an
/// event type needs no impl and the old bound no longer resolves.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// fn requires_event_marker<E: Event>() {}
/// ```
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let event = CustomPluginEvent::new("chan", "rogue", Vec::new());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomPluginEvent {
    channel: String,
    source_plugin: String,
    payload: Vec<u8>,
}

impl CustomPluginEvent {
    pub(crate) fn new(
        channel: impl Into<String>,
        source_plugin: impl Into<String>,
        payload: Vec<u8>,
    ) -> Self {
        Self {
            channel: channel.into(),
            source_plugin: source_plugin.into(),
            payload,
        }
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    pub fn source_plugin(&self) -> &str {
        &self.source_plugin
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SubscriptionId(pub u64);

/// Upper bound on the per-bus fault ring; a faulting handler in a hot loop must not grow memory.
const FAULT_RING_CAPACITY: usize = 64;

/// Which dispatch path contained a fault.
///
/// The two paths recover differently, so reports keep them apart: a notification fault is
/// logged and its siblings still run, while a deny fault cancels the event and fails dispatch.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaultPath {
    /// Notification dispatch contained the fault and kept going.
    Notification,
    /// Mutation dispatch cancelled the event and stopped with an error.
    Deny,
}

/// One contained handler panic, kept for inspection through [`EventBus::faults`].
///
/// The message is already redacted; the raw payload is never retained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultRecord {
    /// Plugin that owned the panicking subscription.
    pub plugin: Arc<str>,
    /// Type of the event being dispatched.
    pub event_type: TypeId,
    /// `std::any::type_name` of [`event_type`](FaultRecord::event_type), for readable reports.
    pub event_name: &'static str,
    /// Subscription that panicked.
    pub subscription_id: SubscriptionId,
    /// Priority the subscription was registered with.
    pub priority: EventPriority,
    /// Dispatch path that contained the fault.
    pub path: FaultPath,
    /// Redacted panic payload: control characters removed, length capped.
    pub message: String,
    /// Wall-clock instant the fault was recorded.
    pub at: SystemTime,
}

pub type HandlerFn = Arc<dyn Fn(&mut dyn Any, &mut dyn ServerContext) + Send + Sync>;

/// One `subscribe_block_changes` registration: a handler plus the region it asked about.
struct RegisteredBlockChange {
    id: SubscriptionId,
    plugin: Arc<str>,
    priority: EventPriority,
    interest: BatchRegion,
    handler: HandlerFn,
}

impl FaultSource for RegisteredBlockChange {
    fn plugin(&self) -> &Arc<str> {
        &self.plugin
    }

    fn subscription_id(&self) -> SubscriptionId {
        self.id
    }

    fn priority(&self) -> EventPriority {
        self.priority
    }
}

/// Unforgeable event-registration owner; only [`PluginContext`](crate::manager::PluginContext) mints one.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = EventOwner::new("rogue");
/// ```
#[derive(Clone, Copy)]
pub struct EventOwner<'a> {
    plugin: &'a str,
}

impl<'a> EventOwner<'a> {
    pub(crate) const fn new(plugin: &'a str) -> Self {
        Self { plugin }
    }

    /// Name of the plugin this token was minted for.
    pub const fn plugin_name(&self) -> &'a str {
        self.plugin
    }

    pub(crate) const fn plugin(&self) -> &'a str {
        self.plugin
    }
}

struct RegisteredHandler {
    id: SubscriptionId,
    plugin: Arc<str>,
    priority: EventPriority,
    handler: HandlerFn,
}

/// A dispatch snapshot entry: the cloned handler plus the identity needed to blame a fault.
pub(crate) struct HandlerEntry {
    pub(crate) id: SubscriptionId,
    pub(crate) plugin: Arc<str>,
    pub(crate) priority: EventPriority,
    pub(crate) handler: HandlerFn,
}

/// Identity shared by server- and level-dispatch entries, so both can report a fault.
pub(crate) trait FaultSource {
    fn plugin(&self) -> &Arc<str>;
    fn subscription_id(&self) -> SubscriptionId;
    fn priority(&self) -> EventPriority;
}

impl FaultSource for HandlerEntry {
    fn plugin(&self) -> &Arc<str> {
        &self.plugin
    }

    fn subscription_id(&self) -> SubscriptionId {
        self.id
    }

    fn priority(&self) -> EventPriority {
        self.priority
    }
}

pub type LevelHandlerFn = Arc<dyn Fn(&mut dyn Any, &mut dyn LevelContext) + Send + Sync>;

struct LevelRegisteredHandler {
    id: SubscriptionId,
    plugin: Arc<str>,
    priority: EventPriority,
    handler: LevelHandlerFn,
}

/// Level-dispatch counterpart of [`HandlerEntry`].
pub(crate) struct LevelHandlerEntry {
    pub(crate) id: SubscriptionId,
    pub(crate) plugin: Arc<str>,
    pub(crate) priority: EventPriority,
    pub(crate) handler: LevelHandlerFn,
}

impl FaultSource for LevelHandlerEntry {
    fn plugin(&self) -> &Arc<str> {
        &self.plugin
    }

    fn subscription_id(&self) -> SubscriptionId {
        self.id
    }

    fn priority(&self) -> EventPriority {
        self.priority
    }
}

#[derive(Default)]
struct BusInner {
    next_id: AtomicU64,
    handlers: HashMap<TypeId, Vec<RegisteredHandler>>,
    level_handlers: HashMap<TypeId, Vec<LevelRegisteredHandler>>,
    /// Per-block batch veto interests, in priority order. Kept apart from `handlers` because a
    /// block-change callback is scoped to a region and only an intersecting change reaches it.
    block_changes: Vec<RegisteredBlockChange>,
    faults: VecDeque<FaultRecord>,
}

impl BusInner {
    /// Armed means at least one handler is registered for this event type. Unsubscribe prunes
    /// empty vectors, but the emptiness check keeps the fast path honest if one ever survives.
    fn is_armed(&self, type_id: TypeId) -> bool {
        self.handlers
            .get(&type_id)
            .is_some_and(|entries| !entries.is_empty())
    }

    fn is_level_armed(&self, type_id: TypeId) -> bool {
        self.level_handlers
            .get(&type_id)
            .is_some_and(|entries| !entries.is_empty())
    }
}

// Per-thread nesting counter for the dispatch guards. One bus can be shared by several hosts
// running on different threads; a shared counter would let unrelated chains exhaust
// `MAX_DISPATCH_DEPTH` together and trip a false depth error.
thread_local! {
    /// Per-thread depth of nested dispatches entering this bus.
    static DISPATCH_DEPTH: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Test-only count of snapshots that actually cloned handlers on this thread. A zero-listener
    /// dispatch must leave it unchanged; thread-local keeps parallel tests from seeing each other.
    static SNAPSHOT_BUILDS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn snapshot_builds() -> usize {
    SNAPSHOT_BUILDS.with(Cell::get)
}

/// Cheaply cloneable handle to one shared subscription table; clones observe the same handlers.
///
/// `EventBus` is `Send + Sync`, so hosts can hand a clone to another thread and keep
/// subscribing while dispatch runs there. Dispatch depth is *not* shared: it is tracked per
/// call-chain (per thread) via `DISPATCH_DEPTH`.
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<Mutex<BusInner>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(BusInner::default())),
        }
    }
}

impl fmt::Debug for EventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.lock();
        let listener_count: usize = inner.handlers.values().map(Vec::len).sum();
        let level_listener_count: usize = inner.level_handlers.values().map(Vec::len).sum();
        f.debug_struct("EventBus")
            .field("event_types", &inner.handlers.len())
            .field("listener_count", &listener_count)
            .field("level_event_types", &inner.level_handlers.len())
            .field("level_listener_count", &level_listener_count)
            .field("block_change_interests", &inner.block_changes.len())
            .field("fault_count", &inner.faults.len())
            .finish()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Poisoning only means a handler panicked while a snapshot was being taken; the tables stay
    /// structurally sound, so recover the data instead of failing every later dispatch.
    fn lock(&self) -> MutexGuard<'_, BusInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn subscribe<E: 'static>(
        &self,
        owner: EventOwner<'_>,
        priority: EventPriority,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: HandlerFn = Arc::new(move |any: &mut dyn Any, ctx: &mut dyn ServerContext| {
            if let Some(event) = any.downcast_mut::<E>() {
                handler(event, ctx);
            }
        });
        self.register(
            TypeId::of::<E>(),
            Arc::from(owner.plugin()),
            priority,
            wrapped,
        )
    }

    pub fn subscribe_cancellable<E: Cancellable + 'static>(
        &self,
        owner: EventOwner<'_>,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: HandlerFn = Arc::new(move |any: &mut dyn Any, ctx: &mut dyn ServerContext| {
            if let Some(event) = any.downcast_mut::<E>() {
                if ignore_cancelled && event.is_cancelled() {
                    return;
                }
                handler(event, ctx);
            }
        });
        self.register(
            TypeId::of::<E>(),
            Arc::from(owner.plugin()),
            priority,
            wrapped,
        )
    }

    pub fn subscribe_level<E: 'static>(
        &self,
        owner: EventOwner<'_>,
        priority: EventPriority,
        handler: impl Fn(&mut E, &mut dyn LevelContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: LevelHandlerFn =
            Arc::new(move |any: &mut dyn Any, level: &mut dyn LevelContext| {
                if let Some(event) = any.downcast_mut::<E>() {
                    handler(event, level);
                }
            });
        self.register_level(
            TypeId::of::<E>(),
            Arc::from(owner.plugin()),
            priority,
            wrapped,
        )
    }

    pub fn subscribe_level_cancellable<E: Cancellable + 'static>(
        &self,
        owner: EventOwner<'_>,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn LevelContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: LevelHandlerFn =
            Arc::new(move |any: &mut dyn Any, level: &mut dyn LevelContext| {
                if let Some(event) = any.downcast_mut::<E>() {
                    if ignore_cancelled && event.is_cancelled() {
                        return;
                    }
                    handler(event, level);
                }
            });
        self.register_level(
            TypeId::of::<E>(),
            Arc::from(owner.plugin()),
            priority,
            wrapped,
        )
    }

    /// Clones the handler list and releases the registry lock before any handler runs, so a
    /// handler may subscribe, unsubscribe, or dispatch again without deadlocking.
    ///
    /// Returns `None` when no handler is armed for `type_id`. The armed check and the clone
    /// happen under the same lock, so the zero-listener hot path builds no vector and clones no
    /// handler `Arc`, while a subscribe or unsubscribe that lands after the snapshot still
    /// cannot affect the in-flight dispatch.
    pub(crate) fn snapshot(&self, type_id: TypeId) -> Option<Vec<HandlerEntry>> {
        let inner = self.lock();
        if !inner.is_armed(type_id) {
            return None;
        }
        let entries = inner.handlers.get(&type_id)?;
        #[cfg(test)]
        SNAPSHOT_BUILDS.with(|count| count.set(count.get() + 1));
        Some(
            entries
                .iter()
                .map(|entry| HandlerEntry {
                    id: entry.id,
                    plugin: Arc::clone(&entry.plugin),
                    priority: entry.priority,
                    handler: Arc::clone(&entry.handler),
                })
                .collect(),
        )
    }

    pub(crate) fn snapshot_level(&self, type_id: TypeId) -> Option<Vec<LevelHandlerEntry>> {
        let inner = self.lock();
        if !inner.is_level_armed(type_id) {
            return None;
        }
        let entries = inner.level_handlers.get(&type_id)?;
        #[cfg(test)]
        SNAPSHOT_BUILDS.with(|count| count.set(count.get() + 1));
        Some(
            entries
                .iter()
                .map(|entry| LevelHandlerEntry {
                    id: entry.id,
                    plugin: Arc::clone(&entry.plugin),
                    priority: entry.priority,
                    handler: Arc::clone(&entry.handler),
                })
                .collect(),
        )
    }

    /// Cheap per-event armed check, read under the registry lock. Never allocates. Test-only:
    /// dispatch itself reads the same predicate through [`EventBus::snapshot`].
    #[cfg(test)]
    pub(crate) fn is_armed(&self, type_id: TypeId) -> bool {
        self.lock().is_armed(type_id)
    }

    /// Level-dispatch counterpart of [`EventBus::is_armed`].
    #[cfg(test)]
    pub(crate) fn is_level_armed(&self, type_id: TypeId) -> bool {
        self.lock().is_level_armed(type_id)
    }

    /// Registers a per-block batch veto interest.
    ///
    /// This is the documented opt-out from the single batch event: a batch that opened with
    /// [`BatchOptions::per_block_veto`](crate::capabilities::BatchOptions::per_block_veto) set
    /// delivers one [`BlockChangeEvent`] per changed position whose block lies inside `interest`,
    /// before the single [`BatchEvent`]. `interest` is a pre-filter, not a lock: only changes inside
    /// the registered region are delivered, and the batch is still refused as a whole whenever one
    /// of them is vetoed.
    ///
    /// Registering here does not force any batch into the per-block path: the flag on the batch is
    /// consent, the registration is willingness. A protection plugin that covers the world
    /// therefore does not turn every paste into an event storm; it costs one armed check per flush
    /// instead.
    pub fn subscribe_block_changes(
        &self,
        owner: EventOwner<'_>,
        interest: BatchRegion,
        priority: EventPriority,
        handler: impl Fn(&mut BlockChangeEvent, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: HandlerFn = Arc::new(move |any: &mut dyn Any, ctx: &mut dyn ServerContext| {
            if let Some(event) = any.downcast_mut::<BlockChangeEvent>() {
                handler(event, ctx);
            }
        });
        let mut inner = self.lock();
        let id = SubscriptionId(
            inner
                .next_id
                .fetch_add(1, Ordering::Relaxed)
                .saturating_add(1),
        );
        let entry = RegisteredBlockChange {
            id,
            plugin: Arc::from(owner.plugin()),
            priority,
            interest,
            handler: wrapped,
        };
        let insert_idx = inner
            .block_changes
            .iter()
            .position(|existing| existing.priority > priority)
            .unwrap_or(inner.block_changes.len());
        inner.block_changes.insert(insert_idx, entry);
        id
    }

    /// Whether a flush has to build a diff at all.
    ///
    /// True when a [`BatchEvent`] listener is registered or any [`subscribe_block_changes`]
    /// interest exists. A false answer is the fast path every batch without a protection or
    /// rollback listener takes: no diff is built, no old state is kept, one armed check is the
    /// whole cost.
    ///
    /// [`subscribe_block_changes`]: EventBus::subscribe_block_changes
    pub fn has_batch_listeners(&self) -> bool {
        let inner = self.lock();
        inner.is_armed(TypeId::of::<BatchEvent>()) || !inner.block_changes.is_empty()
    }

    /// The block-change interests that intersect `region`, in priority order, or `None` when none
    /// does. Dispatch already holds the lock-free snapshot, so this clones only what it runs.
    fn block_change_snapshot(&self, region: &BatchRegion) -> Option<Vec<RegisteredBlockChange>> {
        let inner = self.lock();
        if inner.block_changes.is_empty() {
            return None;
        }
        let intersecting: Vec<RegisteredBlockChange> = inner
            .block_changes
            .iter()
            .filter(|entry| entry.interest.overlaps(region))
            .map(|entry| RegisteredBlockChange {
                id: entry.id,
                plugin: Arc::clone(&entry.plugin),
                priority: entry.priority,
                interest: entry.interest.clone(),
                handler: Arc::clone(&entry.handler),
            })
            .collect();
        (!intersecting.is_empty()).then_some(intersecting)
    }

    pub fn unsubscribe(&self, owner: EventOwner<'_>, id: SubscriptionId) -> bool {
        let plugin = owner.plugin();
        let mut removed = false;
        let mut inner = self.lock();
        {
            inner.handlers.retain(|_, entries| {
                if !removed {
                    let before = entries.len();
                    entries.retain(|entry| !(entry.id == id && entry.plugin.as_ref() == plugin));
                    if entries.len() != before {
                        removed = true;
                    }
                }
                !entries.is_empty()
            });
        }
        {
            inner.level_handlers.retain(|_, entries| {
                if !removed {
                    let before = entries.len();
                    entries.retain(|entry| !(entry.id == id && entry.plugin.as_ref() == plugin));
                    if entries.len() != before {
                        removed = true;
                    }
                }
                !entries.is_empty()
            });
        }
        {
            let before = inner.block_changes.len();
            inner
                .block_changes
                .retain(|entry| !(entry.id == id && entry.plugin.as_ref() == plugin));
            if inner.block_changes.len() != before {
                removed = true;
            }
        }
        removed
    }

    pub(crate) fn unsubscribe_plugin(&self, owner: EventOwner<'_>) -> usize {
        let plugin = owner.plugin();
        let mut removed = 0;
        let mut inner = self.lock();
        {
            inner.handlers.retain(|_, entries| {
                let before = entries.len();
                entries.retain(|entry| entry.plugin.as_ref() != plugin);
                removed += before - entries.len();
                !entries.is_empty()
            });
        }
        {
            inner.level_handlers.retain(|_, entries| {
                let before = entries.len();
                entries.retain(|entry| entry.plugin.as_ref() != plugin);
                removed += before - entries.len();
                !entries.is_empty()
            });
        }
        let before = inner.block_changes.len();
        inner
            .block_changes
            .retain(|entry| entry.plugin.as_ref() != plugin);
        removed += before - inner.block_changes.len();
        removed
    }

    pub fn listener_count(&self) -> usize {
        let inner = self.lock();
        inner.handlers.values().map(Vec::len).sum::<usize>()
            + inner.level_handlers.values().map(Vec::len).sum::<usize>()
            + inner.block_changes.len()
    }

    pub fn listener_count_for<E: 'static>(&self) -> usize {
        self.lock()
            .handlers
            .get(&TypeId::of::<E>())
            .map_or(0, Vec::len)
    }

    pub fn listener_count_level_for<E: 'static>(&self) -> usize {
        self.lock()
            .level_handlers
            .get(&TypeId::of::<E>())
            .map_or(0, Vec::len)
    }

    /// Most recent contained handler faults on this bus, oldest first.
    ///
    /// The ring keeps at most 64 records and drops the oldest on overflow, so a plugin that
    /// panics in a hot loop cannot grow host memory. Reading clones the ring and never clears
    /// it, so several reporters can inspect the same faults.
    pub fn faults(&self) -> Vec<FaultRecord> {
        self.lock().faults.iter().cloned().collect()
    }

    /// Counts, logs, and stores one contained handler fault, returning what it stored.
    ///
    /// The reporting path must never become a second fault. The logger call and the optional
    /// fault hook are already contained in [`crate::panic`], and everything added here is a
    /// timestamp, a clone, and a ring push: no user code runs and nothing below can panic. The
    /// registry lock is taken only after the handler has unwound, so reporting cannot deadlock a
    /// dispatch.
    pub(crate) fn report_fault<E: 'static>(
        &self,
        logger: Option<&dyn PluginLogger>,
        source: &dyn FaultSource,
        path: FaultPath,
        payload: &(dyn Any + Send),
    ) -> FaultRecord {
        let raw = record_fault(
            logger,
            source.plugin(),
            source.subscription_id().0,
            std::any::type_name::<E>(),
            payload,
        );
        let report = FaultRecord {
            plugin: Arc::clone(source.plugin()),
            event_type: TypeId::of::<E>(),
            event_name: raw.event,
            subscription_id: source.subscription_id(),
            priority: source.priority(),
            path,
            message: raw.message,
            at: SystemTime::now(),
        };
        self.push_fault(report.clone());
        report
    }

    fn push_fault(&self, record: FaultRecord) {
        let mut inner = self.lock();
        if inner.faults.len() >= FAULT_RING_CAPACITY {
            inner.faults.pop_front();
        }
        inner.faults.push_back(record);
    }

    pub(crate) fn enter_dispatch(&self) -> SdkResult<()> {
        DISPATCH_DEPTH.with(|depth| {
            if depth.get() >= MAX_DISPATCH_DEPTH {
                return Err(SdkError::PluginError(format!(
                    "max event dispatch depth ({MAX_DISPATCH_DEPTH}) exceeded"
                )));
            }
            depth.set(depth.get() + 1);
            Ok(())
        })
    }

    pub(crate) fn exit_dispatch(&self) {
        DISPATCH_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }

    pub fn dispatch_depth(&self) -> usize {
        DISPATCH_DEPTH.with(Cell::get)
    }

    fn register(
        &self,
        type_id: TypeId,
        plugin: Arc<str>,
        priority: EventPriority,
        handler: HandlerFn,
    ) -> SubscriptionId {
        let mut inner = self.lock();
        let id = SubscriptionId(
            inner
                .next_id
                .fetch_add(1, Ordering::Relaxed)
                .saturating_add(1),
        );
        let entry = RegisteredHandler {
            id,
            plugin,
            priority,
            handler,
        };
        let entries = inner.handlers.entry(type_id).or_default();
        let insert_idx = entries
            .iter()
            .position(|existing| existing.priority > priority)
            .unwrap_or(entries.len());
        entries.insert(insert_idx, entry);
        id
    }

    fn register_level(
        &self,
        type_id: TypeId,
        plugin: Arc<str>,
        priority: EventPriority,
        handler: LevelHandlerFn,
    ) -> SubscriptionId {
        let mut inner = self.lock();
        let id = SubscriptionId(
            inner
                .next_id
                .fetch_add(1, Ordering::Relaxed)
                .saturating_add(1),
        );
        let entry = LevelRegisteredHandler {
            id,
            plugin,
            priority,
            handler,
        };
        let entries = inner.level_handlers.entry(type_id).or_default();
        let insert_idx = entries
            .iter()
            .position(|existing| existing.priority > priority)
            .unwrap_or(entries.len());
        entries.insert(insert_idx, entry);
        id
    }
}

struct DispatchGuard<'a>(&'a mut dyn ServerContext);

impl Drop for DispatchGuard<'_> {
    fn drop(&mut self) {
        self.0.exit_dispatch();
    }
}

/// Dispatches a cancellable event for mutation paths, denying on the first handler panic.
///
/// This is the default dispatch path: the [`Cancellable`] bound means a mutation event cannot be
/// routed through the containment-only observe path by accident. A panic on a mutation path could
/// leave a half-applied change, so the first fault cancels the event, stops the remaining
/// siblings, and returns [`SdkError::PluginError`] naming the plugin and subscription. The depth
/// guard drops on the early return, and the event stays cancelled so the host can reject the
/// mutation.
///
/// A notification-only event that cannot be cancelled dispatches through
/// [`dispatch_event_observe`]. Rust cannot express "does not implement `Cancellable`" without
/// specialization, so the observe path is an explicit, distinctly named opt-in rather than a
/// compiler-forbidden one.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::event::dispatch_event;
/// use sunrise_plugin_sdk::server::ServerContext;
///
/// struct Ping;
///
/// fn publish(ctx: &mut dyn ServerContext, ping: &mut Ping) {
///     let _ = dispatch_event(ctx, ping);
/// }
/// ```
pub fn dispatch_event<E: Cancellable + 'static>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let Some(handlers) = guard.0.event_bus().snapshot(TypeId::of::<E>()) else {
        return Ok(());
    };
    for handler in handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            event.set_cancelled(true);
            let fault = guard.0.event_bus().report_fault::<E>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Deny,
                &*payload,
            );
            return Err(denied_fault(&fault));
        }
    }
    Ok(())
}

/// Dispatches a notification event, containing handler panics.
///
/// Opt-in counterpart to [`dispatch_event`] for events that are not [`Cancellable`]. Each handler
/// runs inside its own `catch_unwind`; a fault is counted and reported through the panic-free
/// path, then dispatch continues with the remaining siblings. The depth guard still drops
/// normally, so a contained panic never leaks depth.
pub fn dispatch_event_observe<E: 'static>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let Some(handlers) = guard.0.event_bus().snapshot(TypeId::of::<E>()) else {
        return Ok(());
    };
    for handler in handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            guard.0.event_bus().report_fault::<E>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Notification,
                &*payload,
            );
        }
    }
    Ok(())
}

/// Dispatches a cancellable sub-event and its parent handlers, denying on the first handler panic.
///
/// Same fail-closed semantics as [`dispatch_event`]: a fault in the child phase or the parent
/// phase cancels the event, stops the remaining handlers, and returns
/// [`SdkError::PluginError`]. `apply_parent` is skipped when the parent phase faults, so a
/// half-mutated parent is never copied into the child.
///
/// A notification-only sub-event dispatches through [`dispatch_sub_event_observe`].
pub fn dispatch_sub_event<E: SubEvent + Cancellable>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let sub_handlers = guard
        .0
        .event_bus()
        .snapshot(TypeId::of::<E>())
        .unwrap_or_default();
    for handler in sub_handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            event.set_cancelled(true);
            let fault = guard.0.event_bus().report_fault::<E>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Deny,
                &*payload,
            );
            return Err(denied_fault(&fault));
        }
    }
    let Some(parent_handlers) = guard.0.event_bus().snapshot(TypeId::of::<E::Parent>()) else {
        return Ok(());
    };
    let mut parent = event.to_parent();
    for handler in parent_handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(&mut parent, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            event.set_cancelled(true);
            let fault = guard.0.event_bus().report_fault::<E::Parent>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Deny,
                &*payload,
            );
            return Err(denied_fault(&fault));
        }
    }
    event.apply_parent(parent);
    Ok(())
}

/// Dispatches a sub-event and its parent handlers, containing handler panics.
///
/// Opt-in counterpart to [`dispatch_sub_event`] for sub-events that are not [`Cancellable`]. The
/// sub-event handlers follow [`dispatch_event_observe`]. In the parent phase a fault still lets
/// the remaining parent siblings run, but `apply_parent` is skipped entirely: the parent may be
/// half-mutated, and copying it into the child would launder that corruption.
pub fn dispatch_sub_event_observe<E: SubEvent>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let sub_handlers = guard
        .0
        .event_bus()
        .snapshot(TypeId::of::<E>())
        .unwrap_or_default();
    for handler in sub_handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            guard.0.event_bus().report_fault::<E>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Notification,
                &*payload,
            );
        }
    }
    let Some(parent_handlers) = guard.0.event_bus().snapshot(TypeId::of::<E::Parent>()) else {
        return Ok(());
    };
    let mut parent = event.to_parent();
    let mut parent_faulted = false;
    for handler in parent_handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(&mut parent, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            parent_faulted = true;
            guard.0.event_bus().report_fault::<E::Parent>(
                Some(guard.0.logger()),
                &handler,
                FaultPath::Notification,
                &*payload,
            );
        }
    }
    if !parent_faulted {
        event.apply_parent(parent);
    }
    Ok(())
}

fn denied_fault(fault: &FaultRecord) -> SdkError {
    SdkError::PluginError(format!(
        "handler for plugin '{}' (subscription {}) panicked while dispatching {}; event cancelled: {}",
        fault.plugin, fault.subscription_id.0, fault.event_name, fault.message
    ))
}

// ---------------------------------------------------------------------------------------------
// Batch events
// ---------------------------------------------------------------------------------------------

/// Largest number of changes one batch may deliver through the per-block veto stream.
///
/// The per-block stream exists for small legacy callbacks, not as the scaling path. A protection
/// plugin that covers the world must express its claim on the single [`BatchEvent`]; a batch that
/// opts into [`per_block_veto`](crate::capabilities::BatchOptions::per_block_veto) and changes more
/// than this is refused before any write, with the count named in the error.
pub const MAX_VETO_EVENTS: usize = 16_384;

/// Most vetoed positions a veto error carries. The real total is reported alongside, so a caller
/// can subtract the reported set and retry with the complement without lying about how many
/// positions were vetoed.
pub const MAX_VETO_REPORT: usize = 64;

/// The diff one staged batch commits, in event order.
///
/// Positions are ordered ascending `(y, z, x)` and states are interned: one entry per changed
/// position holds two indices into `states`, so a million-block batch carries no per-block
/// [`BlockState`] clone. A host builds this once per flush, and only when
/// [`EventBus::has_batch_listeners`] is true.
#[derive(Clone, Debug, Default)]
pub struct BatchDiff {
    changes: Vec<(BlockPos, u32, u32)>,
    states: Vec<BlockState>,
}

impl BatchDiff {
    /// Host plumbing: `changes` are `(position, old state index, new state index)` in ascending
    /// `(y, z, x)` order, `states` the interned state table those indices name.
    pub fn new(changes: Vec<(BlockPos, u32, u32)>, states: Vec<BlockState>) -> Self {
        Self { changes, states }
    }

    /// Changed positions in this diff.
    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Whether this diff changes `pos`. Used by [`BatchEvent::veto`], which must refuse a position
    /// the batch does not touch.
    pub fn contains(&self, pos: BlockPos) -> bool {
        let key = (pos.y, pos.z, pos.x);
        self.changes
            .binary_search_by(|(changed, _, _)| (changed.y, changed.z, changed.x).cmp(&key))
            .is_ok()
    }

    fn get(&self, index: usize) -> Option<(BlockPos, &BlockState, &BlockState)> {
        let (pos, old, new) = self.changes.get(index)?;
        let old = self.states.get(*old as usize)?;
        let new = self.states.get(*new as usize)?;
        Some((*pos, old, new))
    }
}

/// One changed position of a [`BatchEvent`], borrowed from the interned diff.
pub type BatchChange<'a> = (BlockPos, &'a BlockState, &'a BlockState);

/// Iterator over a batch's changes, in ascending `(y, z, x)` order.
///
/// It borrows the diff; nothing is cloned per change, so inspecting a million-block batch costs
/// one index step per position and no allocation.
#[derive(Clone, Debug)]
pub struct BatchChanges<'a> {
    diff: Option<&'a BatchDiff>,
    index: usize,
}

impl<'a> Iterator for BatchChanges<'a> {
    type Item = BatchChange<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let diff = self.diff?;
        let (pos, old, new) = diff.get(self.index)?;
        self.index += 1;
        Some((pos, old, new))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self
            .diff
            .map_or(0, |diff| diff.len().saturating_sub(self.index));
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for BatchChanges<'_> {}

/// One pre-commit batch event: world, region, owner, and the lazily read diff.
///
/// Dispatched exactly once per non-empty flush, after capture and before any write. A veto here
/// aborts the whole batch: no block is written, and the error names the vetoed positions it could
/// carry.
#[derive(Debug)]
pub struct BatchEvent {
    world: WorldId,
    region: BatchRegion,
    owner: Arc<str>,
    diff: Arc<BatchDiff>,
    cancelled: bool,
    vetoed: Vec<BlockPos>,
    vetoed_total: usize,
}

impl BatchEvent {
    /// Host plumbing: one event over `diff`, owned by `owner` for the region it opened.
    pub fn new(world: WorldId, region: BatchRegion, owner: &str, diff: Arc<BatchDiff>) -> Self {
        Self {
            world,
            region,
            owner: Arc::from(owner),
            diff,
            cancelled: false,
            vetoed: Vec::new(),
            vetoed_total: 0,
        }
    }

    pub fn world(&self) -> &WorldId {
        &self.world
    }

    /// The region recorded when the batch opened, never the handle's own claim.
    pub fn region(&self) -> &BatchRegion {
        &self.region
    }

    /// Name of the plugin that opened the batch.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Number of changed positions; unchanged staged writes are not in the diff.
    pub fn len(&self) -> usize {
        self.diff.len()
    }

    pub fn is_empty(&self) -> bool {
        self.diff.is_empty()
    }

    /// The changes, in ascending `(y, z, x)` order, read lazily out of the interned diff.
    pub fn iter(&self) -> BatchChanges<'_> {
        BatchChanges {
            diff: Some(&self.diff),
            index: 0,
        }
    }

    /// Vetoes one changed position. The whole batch aborts; the veto is sticky.
    ///
    /// Returns `SdkError::InvalidArgument` for a position this batch does not change, so a
    /// listener cannot veto a block it would have left alone.
    pub fn veto(&mut self, pos: BlockPos) -> SdkResult<()> {
        if !self.diff.contains(pos) {
            return Err(SdkError::InvalidArgument(format!(
                "batch veto names {pos:?}, which this batch does not change"
            )));
        }
        self.cancelled = true;
        if !self.vetoed.contains(&pos) {
            self.vetoed_total += 1;
            if self.vetoed.len() < MAX_VETO_REPORT {
                self.vetoed.push(pos);
            }
        }
        Ok(())
    }

    /// Distinct positions vetoed so far.
    pub fn vetoed(&self) -> usize {
        self.vetoed_total
    }

    /// Up to [`MAX_VETO_REPORT`] vetoed positions, for the error a caller inspects.
    pub fn vetoed_positions(&self) -> &[BlockPos] {
        &self.vetoed
    }

    /// Marks the whole batch vetoed without naming a position; `Cancellable::set_cancelled(true)`.
    fn veto_all(&mut self) {
        self.cancelled = true;
    }

    fn snapshot_veto(&self) -> (bool, usize, usize) {
        (self.cancelled, self.vetoed.len(), self.vetoed_total)
    }

    fn restore_veto(&mut self, snapshot: (bool, usize, usize)) {
        let (cancelled, reported, total) = snapshot;
        self.cancelled = cancelled;
        self.vetoed.truncate(reported);
        self.vetoed_total = total;
    }

    fn veto_error(&self) -> SdkError {
        SdkError::PluginError(format!(
            "batch on '{}' vetoed: {} change(s) refused, {} sampled: {:?}",
            self.region.world(),
            self.vetoed_total,
            self.vetoed.len(),
            self.vetoed
        ))
    }
}

impl Cancellable for BatchEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Cancelling is sticky: a later listener cannot clear a veto another already made.
    fn set_cancelled(&mut self, cancelled: bool) {
        if cancelled {
            self.cancelled = true;
        }
    }
}

/// One changed position delivered to a [`EventBus::subscribe_block_changes`] interest.
///
/// The per-block stream is the opt-in legacy path: it exists so a protection plugin that only
/// understands single blocks is not silently bypassed by a batch. Any cancellation vetoes the
/// whole batch.
#[derive(Clone, Debug)]
pub struct BlockChangeEvent {
    world: WorldId,
    pos: BlockPos,
    old: BlockState,
    new: BlockState,
    cancelled: bool,
}

impl BlockChangeEvent {
    fn from_parts(world: WorldId, pos: BlockPos, old: BlockState, new: BlockState) -> Self {
        Self {
            world,
            pos,
            old,
            new,
            cancelled: false,
        }
    }

    pub fn world(&self) -> &WorldId {
        &self.world
    }

    pub fn pos(&self) -> BlockPos {
        self.pos
    }

    pub fn old(&self) -> &BlockState {
        &self.old
    }

    pub fn new(&self) -> &BlockState {
        &self.new
    }
}

impl Cancellable for BlockChangeEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        if cancelled {
            self.cancelled = true;
        }
    }
}

/// Runs the pre-commit event phase of one batch flush.
///
/// Host plumbing, called after capture and before the first write. Order, all normative:
///
/// 1. When `per_block_veto` is set **and** a live block-change interest intersects the region, the
///    capped per-block stream runs first, in `(y, z, x)` order. A veto, a cancel, or a handler panic
///    aborts the whole batch; the [`BatchEvent`] is then suppressed, because nothing will be
///    committed and a rollback listener must not be told otherwise.
/// 2. Then exactly one [`BatchEvent`]. `Monitor` listeners are observe-only: a veto or cancel they
///    set is discarded (and recorded as a deny-path conformance fault), while a panic in one is a
///    contained notification fault. A panic in any earlier listener is a veto.
///
/// Returns `Err` when the batch must not be committed; the caller must then write nothing.
pub fn dispatch_batch(
    ctx: &mut dyn ServerContext,
    event: &mut BatchEvent,
    per_block_veto: bool,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let ctx: &mut dyn ServerContext = &mut *guard.0;

    if per_block_veto {
        if let Some(interests) = ctx.event_bus().block_change_snapshot(event.region()) {
            if event.len() > MAX_VETO_EVENTS {
                return Err(SdkError::PluginError(format!(
                    "per-block batch veto stream refused: {} changes exceed MAX_VETO_EVENTS ({MAX_VETO_EVENTS}); express the claim on the batch event",
                    event.len()
                )));
            }
            let mut aborted = false;
            for index in 0..event.len() {
                let Some((pos, old, new)) = event.diff.get(index) else {
                    break;
                };
                let (old, new) = (old.clone(), new.clone());
                let mut change = BlockChangeEvent::from_parts(event.world.clone(), pos, old, new);
                for entry in &interests {
                    if !entry.interest.contains(pos) {
                        continue;
                    }
                    let outcome =
                        catch_unwind(AssertUnwindSafe(|| (entry.handler)(&mut change, ctx)));
                    if let Err(payload) = outcome {
                        change.set_cancelled(true);
                        ctx.event_bus().report_fault::<BlockChangeEvent>(
                            Some(ctx.logger()),
                            entry,
                            FaultPath::Deny,
                            &*payload,
                        );
                        break;
                    }
                }
                if change.is_cancelled() {
                    event.veto_all();
                    aborted = true;
                    break;
                }
            }
            if aborted {
                return Err(event.veto_error());
            }
        }
    }

    if let Some(handlers) = ctx.event_bus().snapshot(TypeId::of::<BatchEvent>()) {
        for handler in handlers {
            let monitor = handler.priority == EventPriority::Monitor;
            let before = event.snapshot_veto();
            let outcome = catch_unwind(AssertUnwindSafe(|| (handler.handler)(event, ctx)));
            match outcome {
                Err(payload) => {
                    if monitor {
                        event.restore_veto(before);
                        ctx.event_bus().report_fault::<BatchEvent>(
                            Some(ctx.logger()),
                            &handler,
                            FaultPath::Notification,
                            &*payload,
                        );
                        continue;
                    }
                    event.restore_veto(before);
                    event.veto_all();
                    let fault = ctx.event_bus().report_fault::<BatchEvent>(
                        Some(ctx.logger()),
                        &handler,
                        FaultPath::Deny,
                        &*payload,
                    );
                    let detail = format!(
                        "batch on '{}' vetoed: listener '{}' panicked ({})",
                        event.region.world(),
                        fault.plugin,
                        fault.message
                    );
                    return Err(SdkError::PluginError(detail));
                }
                Ok(()) => {
                    if monitor {
                        let (cancelled, reported, total) = event.snapshot_veto();
                        if cancelled != before.0 || total != before.2 {
                            event.restore_veto(before);
                            let payload = format!(
                                "Monitor listener '{}' {} a batch; the veto was discarded",
                                handler.plugin,
                                if cancelled != before.0 { "cancelled" } else { "vetoed" }
                            );
                            ctx.event_bus().report_fault::<BatchEvent>(
                                Some(ctx.logger()),
                                &handler,
                                FaultPath::Deny,
                                &payload,
                            );
                            let _ = (reported, total);
                        }
                    }
                }
            }
        }
    }

    if event.is_cancelled() {
        Err(event.veto_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::any::{Any, TypeId};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    use super::*;
    use crate::component::Component;
    use crate::lifecycle::{LogLevel, PluginLogger};
    use crate::live_host::LiveServerHost;
    use crate::panic as fault;
    use crate::server::MAX_DISPATCH_DEPTH;

    struct TestEvent {
        cancelled: bool,
        trace: Vec<&'static str>,
    }

    impl TestEvent {
        fn new() -> Self {
            Self {
                cancelled: false,
                trace: Vec::new(),
            }
        }
    }

    impl Cancellable for TestEvent {
        fn is_cancelled(&self) -> bool {
            self.cancelled
        }

        fn set_cancelled(&mut self, cancelled: bool) {
            self.cancelled = cancelled;
        }
    }

    #[test]
    fn priority_ordering_and_fifo_within_priority() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Monitor,
            |e: &mut TestEvent, _| {
                e.trace.push("monitor");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |e: &mut TestEvent, _| {
                e.trace.push("normal-1");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Lowest,
            |e: &mut TestEvent, _| {
                e.trace.push("lowest");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |e: &mut TestEvent, _| {
                e.trace.push("normal-2");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::High,
            |e: &mut TestEvent, _| {
                e.trace.push("high");
            },
        );

        let mut event = TestEvent::new();
        dispatch_event(&mut host, &mut event)?;

        assert_eq!(
            event.trace,
            vec!["lowest", "normal-1", "normal-2", "high", "monitor"]
        );
        Ok(())
    }

    #[test]
    fn cancellation_uncancellation_and_ignore_cancelled() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable(
            EventOwner::new("p"),
            EventPriority::Low,
            false,
            |e: &mut TestEvent, _| {
                e.trace.push("h_cancel");
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            EventOwner::new("p"),
            EventPriority::Normal,
            true,
            |e: &mut TestEvent, _| {
                e.trace.push("h_skipped");
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            EventOwner::new("p"),
            EventPriority::Normal,
            false,
            |e: &mut TestEvent, _| {
                e.trace.push("h_uncancel");
                e.set_cancelled(false);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            EventOwner::new("p"),
            EventPriority::High,
            true,
            |e: &mut TestEvent, _| {
                e.trace.push("h_runs_after_uncancel");
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            EventOwner::new("p"),
            EventPriority::Monitor,
            false,
            |e: &mut TestEvent, _| {
                e.trace.push("h_monitor");
            },
        );

        let mut event = TestEvent::new();
        dispatch_event(&mut host, &mut event)?;

        assert_eq!(
            event.trace,
            vec![
                "h_cancel",
                "h_uncancel",
                "h_runs_after_uncancel",
                "h_monitor",
            ]
        );
        assert!(!event.is_cancelled());
        Ok(())
    }

    #[test]
    fn unsubscribe_and_unsubscribe_plugin() -> SdkResult<()> {
        struct PingEvent {
            hits: Vec<&'static str>,
        }

        let mut host = LiveServerHost::new();
        let id_a1 = host.event_bus_mut().subscribe(
            EventOwner::new("alpha"),
            EventPriority::Low,
            |e: &mut PingEvent, _| {
                e.hits.push("a1");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            |e: &mut PingEvent, _| {
                e.hits.push("a2");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("beta"),
            EventPriority::High,
            |e: &mut PingEvent, _| {
                e.hits.push("b1");
            },
        );

        assert!(
            host.event_bus_mut()
                .unsubscribe(EventOwner::new("alpha"), id_a1)
        );
        assert!(
            !host
                .event_bus_mut()
                .unsubscribe(EventOwner::new("alpha"), id_a1)
        );

        let mut first = PingEvent { hits: Vec::new() };
        dispatch_event_observe(&mut host, &mut first)?;
        assert_eq!(first.hits, vec!["a2", "b1"]);

        assert_eq!(
            host.event_bus_mut()
                .unsubscribe_plugin(EventOwner::new("alpha")),
            1
        );
        assert_eq!(
            host.event_bus_mut()
                .unsubscribe_plugin(EventOwner::new("alpha")),
            0
        );

        let mut second = PingEvent { hits: Vec::new() };
        dispatch_event_observe(&mut host, &mut second)?;
        assert_eq!(second.hits, vec!["b1"]);
        Ok(())
    }

    #[test]
    fn rogue_owner_cannot_unsubscribe_a_guessed_subscription_id() -> SdkResult<()> {
        struct PingEvent {
            hits: u32,
        }

        let mut host = LiveServerHost::new();
        let victim = host.event_bus_mut().subscribe(
            EventOwner::new("victim"),
            EventPriority::Normal,
            |event: &mut PingEvent, _| {
                event.hits += 1;
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("rogue"),
            EventPriority::Normal,
            |event: &mut PingEvent, _| {
                event.hits += 10;
            },
        );
        assert_eq!(EventOwner::new("rogue").plugin_name(), "rogue");

        assert!(
            !host
                .event_bus_mut()
                .unsubscribe(EventOwner::new("rogue"), victim)
        );
        let mut event = PingEvent { hits: 0 };
        dispatch_event_observe(&mut host, &mut event)?;
        assert_eq!(event.hits, 11);
        assert_eq!(host.event_bus().listener_count_for::<PingEvent>(), 2);

        assert!(
            host.event_bus_mut()
                .unsubscribe(EventOwner::new("victim"), victim)
        );
        assert_eq!(host.event_bus().listener_count_for::<PingEvent>(), 1);
        Ok(())
    }

    #[test]
    fn unsubscribe_plugin_only_removes_its_own_owner() -> SdkResult<()> {
        struct PingEvent;

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("alpha"),
            EventPriority::Normal,
            |_e: &mut PingEvent, _| {},
        );

        assert_eq!(
            host.event_bus_mut()
                .unsubscribe_plugin(EventOwner::new("beta")),
            0
        );
        assert_eq!(host.event_bus().listener_count_for::<PingEvent>(), 1);
        assert_eq!(
            host.event_bus_mut()
                .unsubscribe_plugin(EventOwner::new("alpha")),
            1
        );
        assert_eq!(host.event_bus().listener_count_for::<PingEvent>(), 0);
        Ok(())
    }

    #[test]
    fn nested_dispatch_mutates_context_without_borrow_conflict() -> SdkResult<()> {
        struct EventA;
        struct EventB;

        let trace = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let mut host = LiveServerHost::new();

        {
            let trace = Arc::clone(&trace);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Lowest,
                move |_e: &mut EventA, ctx| {
                    if let Ok(mut log) = trace.lock() {
                        log.push("EventA:Lowest");
                    }
                    ctx.broadcast(&Component::text("from EventA"));
                    let mut inner = EventB;
                    let _ = dispatch_event_observe(ctx, &mut inner);
                },
            );
        }
        {
            let trace = Arc::clone(&trace);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Monitor,
                move |_e: &mut EventA, _| {
                    if let Ok(mut log) = trace.lock() {
                        log.push("EventA:Monitor");
                    }
                },
            );
        }
        {
            let trace = Arc::clone(&trace);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Lowest,
                move |_e: &mut EventB, _| {
                    if let Ok(mut log) = trace.lock() {
                        log.push("EventB:Lowest");
                    }
                },
            );
        }
        {
            let trace = Arc::clone(&trace);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Monitor,
                move |_e: &mut EventB, _| {
                    if let Ok(mut log) = trace.lock() {
                        log.push("EventB:Monitor");
                    }
                },
            );
        }

        let mut outer = EventA;
        dispatch_event_observe(&mut host, &mut outer)?;

        let recorded = trace.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(
            recorded,
            vec![
                "EventA:Lowest",
                "EventB:Lowest",
                "EventB:Monitor",
                "EventA:Monitor",
            ]
        );
        assert_eq!(host.server().broadcasts().len(), 1);
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn dispatch_depth_guard_prevents_infinite_recursion() {
        struct LoopEvent {
            count: usize,
        }

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |e: &mut LoopEvent, ctx| {
                e.count += 1;
                let _ = dispatch_event_observe(ctx, e);
            },
        );

        let mut event = LoopEvent { count: 0 };
        let res = dispatch_event_observe(&mut host, &mut event);
        assert!(res.is_ok());
        assert_eq!(event.count, MAX_DISPATCH_DEPTH);
        assert_eq!(host.dispatch_depth(), 0);
    }

    #[test]
    fn dispatch_sub_event_syncs_parent_both_ways() -> SdkResult<()> {
        struct ParentDamage {
            damage: f64,
            cancelled: bool,
        }

        struct ChildExplosionDamage {
            damage: f64,
            cancelled: bool,
            radius: f32,
        }

        impl SubEvent for ChildExplosionDamage {
            type Parent = ParentDamage;

            fn to_parent(&self) -> Self::Parent {
                ParentDamage {
                    damage: self.damage,
                    cancelled: self.cancelled,
                }
            }

            fn apply_parent(&mut self, parent: Self::Parent) {
                self.damage = parent.damage;
                self.cancelled = parent.cancelled;
            }
        }

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |e: &mut ChildExplosionDamage, _| {
                e.damage += 4.0;
                e.radius = 5.0;
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |e: &mut ParentDamage, _| {
                e.damage *= 2.0;
                e.cancelled = true;
            },
        );

        let mut event = ChildExplosionDamage {
            damage: 6.0,
            cancelled: false,
            radius: 3.0,
        };
        dispatch_sub_event_observe(&mut host, &mut event)?;

        assert_eq!(event.damage, 20.0);
        assert!(event.cancelled);
        assert_eq!(event.radius, 5.0);
        Ok(())
    }

    #[test]
    fn event_bus_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<EventBus>();
    }

    #[test]
    fn shared_bus_depth_is_per_thread() -> SdkResult<()> {
        fn climb(bus: &EventBus, barrier: &Barrier) -> SdkResult<()> {
            for _ in 0..MAX_DISPATCH_DEPTH / 2 {
                bus.enter_dispatch()?;
            }
            barrier.wait();
            for _ in 0..MAX_DISPATCH_DEPTH / 2 {
                bus.enter_dispatch()?;
            }
            assert_eq!(bus.dispatch_depth(), MAX_DISPATCH_DEPTH);
            assert!(bus.enter_dispatch().is_err());
            for _ in 0..MAX_DISPATCH_DEPTH {
                bus.exit_dispatch();
            }
            assert_eq!(bus.dispatch_depth(), 0);
            Ok(())
        }

        let bus = EventBus::new();
        let barrier = Arc::new(Barrier::new(2));
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let bus = bus.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || climb(&bus, &barrier))
            })
            .collect();
        for worker in workers {
            worker
                .join()
                .map_err(|_| SdkError::PluginError("dispatch worker panicked".to_owned()))??;
        }
        assert_eq!(bus.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn two_threads_dispatch_to_max_depth_without_false_trip() -> SdkResult<()> {
        struct LoopEvent {
            count: usize,
        }

        let workers: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut host = LiveServerHost::new();
                    host.event_bus_mut().subscribe(
                        EventOwner::new("p"),
                        EventPriority::Normal,
                        |e: &mut LoopEvent, ctx| {
                            e.count += 1;
                            let _ = dispatch_event_observe(ctx, e);
                        },
                    );
                    let mut event = LoopEvent { count: 0 };
                    let res = dispatch_event_observe(&mut host, &mut event);
                    (res, event.count, host.dispatch_depth())
                })
            })
            .collect();
        for worker in workers {
            let (res, count, depth) = worker
                .join()
                .map_err(|_| SdkError::PluginError("dispatch worker panicked".to_owned()))?;
            res?;
            assert_eq!(count, MAX_DISPATCH_DEPTH);
            assert_eq!(depth, 0);
        }
        Ok(())
    }

    #[test]
    fn reentrant_dispatch_reports_nested_depth_and_allows_registry_writes() -> SdkResult<()> {
        struct Outer;
        struct Inner;

        let depths = Arc::new(Mutex::new(Vec::<usize>::new()));
        let late_hits = Arc::new(AtomicUsize::new(0));
        let mut host = LiveServerHost::new();

        {
            let depths = Arc::clone(&depths);
            let late_hits = Arc::clone(&late_hits);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Normal,
                move |_e: &mut Outer, ctx| {
                    if let Ok(mut log) = depths.lock() {
                        log.push(ctx.dispatch_depth());
                    }
                    let late_hits = Arc::clone(&late_hits);
                    ctx.event_bus().subscribe(
                        EventOwner::new("late"),
                        EventPriority::Normal,
                        move |_e: &mut Outer, _| {
                            late_hits.fetch_add(1, Ordering::Relaxed);
                        },
                    );
                    let mut inner = Inner;
                    let _ = dispatch_event_observe(ctx, &mut inner);
                    if let Ok(mut log) = depths.lock() {
                        log.push(ctx.dispatch_depth());
                    }
                },
            );
        }
        {
            let depths = Arc::clone(&depths);
            host.event_bus_mut().subscribe(
                EventOwner::new("p"),
                EventPriority::Normal,
                move |_e: &mut Inner, ctx| {
                    if let Ok(mut log) = depths.lock() {
                        log.push(ctx.dispatch_depth());
                    }
                },
            );
        }

        dispatch_event_observe(&mut host, &mut Outer)?;

        let recorded = depths.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(recorded, vec![1, 2, 1]);
        assert_eq!(late_hits.load(Ordering::Relaxed), 0);
        assert_eq!(host.dispatch_depth(), 0);
        assert!(host.event_bus().is_armed(TypeId::of::<Outer>()));

        dispatch_event_observe(&mut host, &mut Outer)?;
        assert_eq!(late_hits.load(Ordering::Relaxed), 1);
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    struct PanickingLogger;

    impl PluginLogger for PanickingLogger {
        fn log(&self, _level: LogLevel, _plugin: &str, _message: &str) {
            panic!("logger boom");
        }
    }

    fn payload_for(message: &'static str) -> Box<dyn Any + Send> {
        match std::panic::catch_unwind(move || std::panic::panic_any(message)) {
            Ok(()) => panic!("expected a panic payload"),
            Err(payload) => payload,
        }
    }

    #[test]
    fn notification_dispatch_contains_panic_and_runs_siblings() -> SdkResult<()> {
        struct PingEvent {
            hits: Vec<&'static str>,
        }

        let mut host = LiveServerHost::new();
        let before = fault::fault_count();
        host.event_bus_mut().subscribe(
            EventOwner::new("faulty"),
            EventPriority::Low,
            |_e: &mut PingEvent, _| panic!("notify boom"),
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("healthy"),
            EventPriority::Normal,
            |e: &mut PingEvent, _| e.hits.push("sibling"),
        );

        let mut event = PingEvent { hits: Vec::new() };
        dispatch_event_observe(&mut host, &mut event)?;

        assert_eq!(event.hits, vec!["sibling"]);
        assert_eq!(host.dispatch_depth(), 0);
        assert!(fault::fault_count() > before);
        Ok(())
    }

    #[test]
    fn deny_dispatch_cancels_and_stops_after_panic() -> SdkResult<()> {
        struct MutationEvent {
            cancelled: bool,
            hits: Vec<&'static str>,
        }

        impl Cancellable for MutationEvent {
            fn is_cancelled(&self) -> bool {
                self.cancelled
            }

            fn set_cancelled(&mut self, cancelled: bool) {
                self.cancelled = cancelled;
            }
        }

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("faulty"),
            EventPriority::Low,
            |_e: &mut MutationEvent, _| panic!("mutation boom"),
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("later"),
            EventPriority::Normal,
            |e: &mut MutationEvent, _| e.hits.push("should-not-run"),
        );

        let mut event = MutationEvent {
            cancelled: false,
            hits: Vec::new(),
        };
        let result = dispatch_event(&mut host, &mut event);

        match result {
            Err(SdkError::PluginError(message)) => {
                assert!(message.contains("faulty"));
                assert!(message.contains("MutationEvent"));
            }
            other => panic!("expected PluginError, got {other:?}"),
        }
        assert!(event.is_cancelled());
        assert!(event.hits.is_empty());
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn panicking_logger_and_fault_hook_are_contained() {
        let payload = payload_for("line\nbreak\u{1b}[31m");
        let record =
            fault::record_fault(Some(&PanickingLogger), "noisy", 7, "TestEvent", &*payload);
        assert_eq!(record.plugin, "noisy");
        assert_eq!(record.subscription, 7);
        assert!(!record.message.contains('\n'));
        assert!(!record.message.contains('\u{1b}'));

        let hook_hits = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&hook_hits);
        fault::set_fault_hook(Arc::new(move |_record: &fault::PanicReport| {
            seen.fetch_add(1, Ordering::SeqCst);
            panic!("hook boom");
        }));
        let before = fault::fault_count();
        let payload = payload_for("hook payload");
        let _ = fault::record_fault(None, "noisy", 8, "TestEvent", &*payload);
        assert!(fault::fault_count() > before);
        assert!(hook_hits.load(Ordering::SeqCst) >= 1);
    }

    #[test]
    fn sub_event_parent_fault_skips_apply_parent() -> SdkResult<()> {
        struct ParentDamage {
            damage: f64,
        }

        struct ChildDamage {
            damage: f64,
            applied: usize,
        }

        impl SubEvent for ChildDamage {
            type Parent = ParentDamage;

            fn to_parent(&self) -> Self::Parent {
                ParentDamage {
                    damage: self.damage,
                }
            }

            fn apply_parent(&mut self, parent: Self::Parent) {
                self.damage = parent.damage;
                self.applied += 1;
            }
        }

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("faulty"),
            EventPriority::Low,
            |e: &mut ParentDamage, _| {
                e.damage = 99.0;
                panic!("parent boom");
            },
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("sibling"),
            EventPriority::Normal,
            |e: &mut ParentDamage, _| e.damage = 1_000.0,
        );

        let mut event = ChildDamage {
            damage: 6.0,
            applied: 0,
        };
        dispatch_sub_event_observe(&mut host, &mut event)?;

        assert_eq!(event.damage, 6.0);
        assert_eq!(event.applied, 0);
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn depth_resets_after_contained_panics_on_both_paths() -> SdkResult<()> {
        struct DepthEvent {
            cancelled: bool,
            hits: usize,
        }

        impl Cancellable for DepthEvent {
            fn is_cancelled(&self) -> bool {
                self.cancelled
            }

            fn set_cancelled(&mut self, cancelled: bool) {
                self.cancelled = cancelled;
            }
        }

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            EventOwner::new("faulty"),
            EventPriority::Low,
            |_e: &mut DepthEvent, _| panic!("depth boom"),
        );
        host.event_bus_mut().subscribe(
            EventOwner::new("healthy"),
            EventPriority::Normal,
            |e: &mut DepthEvent, _| e.hits += 1,
        );

        let mut notification = DepthEvent {
            cancelled: false,
            hits: 0,
        };
        dispatch_event_observe(&mut host, &mut notification)?;
        assert_eq!(notification.hits, 1);
        assert_eq!(host.dispatch_depth(), 0);

        let mut mutation = DepthEvent {
            cancelled: false,
            hits: 0,
        };
        assert!(dispatch_event(&mut host, &mut mutation).is_err());
        assert!(mutation.is_cancelled());
        assert_eq!(mutation.hits, 0);
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn armed_churn_never_drops_or_stales_a_listener() -> SdkResult<()> {
        struct ChurnEvent {
            hits: usize,
        }

        let mut host = LiveServerHost::new();
        let bus = host.event_bus().clone();
        let type_id = TypeId::of::<ChurnEvent>();
        let baseline = snapshot_builds();

        assert!(!bus.is_armed(type_id));
        let id = bus.subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |event: &mut ChurnEvent, _| event.hits += 1,
        );
        assert!(bus.is_armed(type_id));

        let mut armed = ChurnEvent { hits: 0 };
        dispatch_event_observe(&mut host, &mut armed)?;
        assert_eq!(armed.hits, 1);

        assert!(bus.unsubscribe(EventOwner::new("p"), id));
        assert!(!bus.is_armed(type_id));

        let mut removed = ChurnEvent { hits: 0 };
        dispatch_event_observe(&mut host, &mut removed)?;
        assert_eq!(removed.hits, 0);

        bus.subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |event: &mut ChurnEvent, _| event.hits += 1,
        );
        assert!(bus.is_armed(type_id));

        let mut rearmed = ChurnEvent { hits: 0 };
        dispatch_event_observe(&mut host, &mut rearmed)?;
        assert_eq!(rearmed.hits, 1);

        assert_eq!(
            snapshot_builds() - baseline,
            2,
            "only the two armed dispatches may build a snapshot"
        );
        Ok(())
    }

    #[test]
    fn zero_listener_dispatch_builds_no_snapshot() -> SdkResult<()> {
        struct Quiet {
            cancelled: bool,
        }

        impl Cancellable for Quiet {
            fn is_cancelled(&self) -> bool {
                self.cancelled
            }

            fn set_cancelled(&mut self, cancelled: bool) {
                self.cancelled = cancelled;
            }
        }

        let mut host = LiveServerHost::new();
        let baseline = snapshot_builds();
        assert!(!host.event_bus().is_armed(TypeId::of::<Quiet>()));

        let mut notified = Quiet { cancelled: false };
        dispatch_event_observe(&mut host, &mut notified)?;
        assert!(!notified.is_cancelled());

        let mut denied = Quiet { cancelled: false };
        dispatch_event(&mut host, &mut denied)?;
        assert!(!denied.is_cancelled());

        assert_eq!(
            snapshot_builds(),
            baseline,
            "an unarmed dispatch must not build a snapshot"
        );
        assert_eq!(host.dispatch_depth(), 0);
        Ok(())
    }

    #[test]
    fn zero_listener_sub_event_skips_parent_payload() -> SdkResult<()> {
        struct Parent;
        struct Child;

        static PARENT_BUILDS: AtomicUsize = AtomicUsize::new(0);

        impl SubEvent for Child {
            type Parent = Parent;

            fn to_parent(&self) -> Self::Parent {
                PARENT_BUILDS.fetch_add(1, Ordering::SeqCst);
                Parent
            }

            fn apply_parent(&mut self, _parent: Self::Parent) {}
        }

        let mut host = LiveServerHost::new();
        let baseline = snapshot_builds();

        let mut child = Child;
        dispatch_sub_event_observe(&mut host, &mut child)?;

        assert_eq!(PARENT_BUILDS.load(Ordering::SeqCst), 0);
        assert_eq!(
            snapshot_builds(),
            baseline,
            "an unarmed sub-event must not build a snapshot"
        );
        Ok(())
    }

    #[test]
    fn fault_ring_reports_plugin_event_and_priority() -> SdkResult<()> {
        struct FirstEvent;
        struct SecondEvent;

        let mut host = LiveServerHost::new();
        let bus = host.event_bus().clone();
        let first_id = bus.subscribe(
            EventOwner::new("alpha"),
            EventPriority::Low,
            |_e: &mut FirstEvent, _| panic!("alpha boom"),
        );
        let second_id = bus.subscribe(
            EventOwner::new("beta"),
            EventPriority::Monitor,
            |_e: &mut SecondEvent, _| panic!("beta boom"),
        );
        let before = SystemTime::now();

        dispatch_event_observe(&mut host, &mut FirstEvent)?;
        dispatch_event_observe(&mut host, &mut SecondEvent)?;

        let faults = bus.faults();
        assert_eq!(faults.len(), 2);

        let first = &faults[0];
        assert_eq!(first.plugin.as_ref(), "alpha");
        assert_eq!(first.event_type, TypeId::of::<FirstEvent>());
        assert!(first.event_name.ends_with("FirstEvent"));
        assert_eq!(first.subscription_id, first_id);
        assert_eq!(first.priority, EventPriority::Low);
        assert_eq!(first.path, FaultPath::Notification);
        assert!(first.message.contains("alpha boom"));
        assert!(first.at >= before);

        let second = &faults[1];
        assert_eq!(second.plugin.as_ref(), "beta");
        assert_eq!(second.event_type, TypeId::of::<SecondEvent>());
        assert!(second.event_name.ends_with("SecondEvent"));
        assert_eq!(second.subscription_id, second_id);
        assert_eq!(second.priority, EventPriority::Monitor);
        assert_eq!(second.path, FaultPath::Notification);
        assert!(second.message.contains("beta boom"));
        Ok(())
    }

    #[test]
    fn fault_ring_is_bounded_and_drops_oldest() -> SdkResult<()> {
        struct HotEvent;

        let mut host = LiveServerHost::new();
        let bus = host.event_bus().clone();
        let counter = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&counter);
        bus.subscribe(
            EventOwner::new("hot"),
            EventPriority::Normal,
            move |_e: &mut HotEvent, _| {
                let n = seen.fetch_add(1, Ordering::SeqCst) + 1;
                panic!("hot boom {n}");
            },
        );

        for _ in 0..FAULT_RING_CAPACITY + 36 {
            dispatch_event_observe(&mut host, &mut HotEvent)?;
        }

        let faults = bus.faults();
        assert_eq!(counter.load(Ordering::SeqCst), FAULT_RING_CAPACITY + 36);
        assert_eq!(faults.len(), FAULT_RING_CAPACITY);
        assert_eq!(faults[0].message, "hot boom 37");
        assert_eq!(
            faults[FAULT_RING_CAPACITY - 1].message,
            "hot boom 100",
            "the newest fault must survive the oldest eviction"
        );
        Ok(())
    }

    #[test]
    fn fault_records_distinguish_notification_from_deny() -> SdkResult<()> {
        struct NotifyEvent;
        struct DenyEvent {
            cancelled: bool,
            hits: usize,
        }

        impl Cancellable for DenyEvent {
            fn is_cancelled(&self) -> bool {
                self.cancelled
            }

            fn set_cancelled(&mut self, cancelled: bool) {
                self.cancelled = cancelled;
            }
        }

        let mut host = LiveServerHost::new();
        let bus = host.event_bus().clone();
        bus.subscribe(
            EventOwner::new("notifier"),
            EventPriority::Normal,
            |_e: &mut NotifyEvent, _| panic!("notify boom"),
        );
        bus.subscribe(
            EventOwner::new("denier"),
            EventPriority::Normal,
            |_e: &mut DenyEvent, _| panic!("deny boom"),
        );
        bus.subscribe(
            EventOwner::new("later"),
            EventPriority::High,
            |e: &mut DenyEvent, _| e.hits += 1,
        );

        dispatch_event_observe(&mut host, &mut NotifyEvent)?;
        let mut denied = DenyEvent {
            cancelled: false,
            hits: 0,
        };
        assert!(dispatch_event(&mut host, &mut denied).is_err());
        assert!(denied.is_cancelled());
        assert_eq!(denied.hits, 0, "deny stops the remaining siblings");

        let faults = bus.faults();
        assert_eq!(faults.len(), 2);
        assert_eq!(faults[0].path, FaultPath::Notification);
        assert_eq!(faults[0].event_type, TypeId::of::<NotifyEvent>());
        assert!(faults[0].message.contains("notify boom"));
        assert_eq!(faults[1].path, FaultPath::Deny);
        assert_eq!(faults[1].event_type, TypeId::of::<DenyEvent>());
        assert!(faults[1].message.contains("deny boom"));
        Ok(())
    }

    #[test]
    fn panicking_fault_hook_still_records_a_redacted_fault() -> SdkResult<()> {
        struct ReportEvent;

        let mut host = LiveServerHost::new();
        let bus = host.event_bus().clone();
        bus.subscribe(
            EventOwner::new("noisy"),
            EventPriority::High,
            |_e: &mut ReportEvent, _| panic!("report\nboom\u{1b}[31m"),
        );
        fault::set_fault_hook(Arc::new(|_record: &fault::PanicReport| panic!("hook boom")));

        dispatch_event_observe(&mut host, &mut ReportEvent)?;

        let faults = bus.faults();
        assert_eq!(faults.len(), 1, "a panicking hook must not lose the fault");
        assert_eq!(faults[0].priority, EventPriority::High);
        assert!(faults[0].message.contains("report boom"));
        assert!(!faults[0].message.contains('\n'));
        assert!(!faults[0].message.contains('\u{1b}'));
        Ok(())
    }
}
