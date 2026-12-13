//! Event registration and dispatch.
//!
//! Dispatch has two fault semantics:
//!
//! * **Notification** — [`dispatch_event`], [`dispatch_sub_event`], and
//!   [`dispatch_level_event`](crate::level::dispatch_level_event) catch a panicking handler,
//!   report it through the panic-free fault reporter, and keep dispatching the remaining
//!   siblings. They return `Ok(())`. The event keeps whatever the failed handler mutated before
//!   it panicked, because a panicked handler cannot be rolled back. For a [`SubEvent`], if any
//!   parent-phase handler faults, `apply_parent` is skipped so a half-mutated parent is never
//!   copied into the child.
//! * **Deny** — [`dispatch_event_deny_on_panic`] is for mutation paths. The first fault cancels
//!   the event, stops the remaining siblings, and returns [`SdkError::PluginError`] naming the
//!   plugin and subscription.
//!
//! Containment requires `panic = "unwind"`. Under `panic = "abort"` the process terminates
//! before any guard can run, so the crate refuses to build in that mode.

use std::any::{Any, TypeId};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{SdkError, SdkResult};
use crate::level::LevelContext;
use crate::panic::record_fault;
use crate::server::{MAX_DISPATCH_DEPTH, ServerContext};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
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

/// Marker for event types carried by the [`EventBus`].
pub trait Event: 'static {}

/// Plugin-to-plugin message on a named channel; only `PluginContext` can mint one, so `source_plugin` is unforgeable.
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

impl Event for CustomPluginEvent {}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SubscriptionId(pub u64);

pub type HandlerFn = Arc<dyn Fn(&mut dyn Any, &mut dyn ServerContext) + Send + Sync>;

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
    pub(crate) handler: HandlerFn,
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
    pub(crate) handler: LevelHandlerFn,
}

#[derive(Default)]
struct BusInner {
    next_id: AtomicU64,
    handlers: HashMap<TypeId, Vec<RegisteredHandler>>,
    level_handlers: HashMap<TypeId, Vec<LevelRegisteredHandler>>,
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
        removed
    }

    pub fn listener_count(&self) -> usize {
        let inner = self.lock();
        inner.handlers.values().map(Vec::len).sum::<usize>()
            + inner.level_handlers.values().map(Vec::len).sum::<usize>()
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

/// Dispatches a notification event, containing handler panics.
///
/// Each handler runs inside its own `catch_unwind`; a fault is counted and reported through the
/// panic-free path, then dispatch continues with the remaining siblings. The depth guard still
/// drops normally, so a contained panic never leaks depth.
pub fn dispatch_event<E: 'static>(ctx: &mut dyn ServerContext, event: &mut E) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let Some(handlers) = guard.0.event_bus().snapshot(TypeId::of::<E>()) else {
        return Ok(());
    };
    let event_name = std::any::type_name::<E>();
    for handler in handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            record_fault(
                Some(guard.0.logger()),
                &handler.plugin,
                handler.id.0,
                event_name,
                &*payload,
            );
        }
    }
    Ok(())
}

/// Dispatches a sub-event and its parent handlers, containing handler panics.
///
/// The sub-event handlers follow [`dispatch_event`]. In the parent phase a fault still lets the
/// remaining parent siblings run, but `apply_parent` is skipped entirely: the parent may be
/// half-mutated, and copying it into the child would launder that corruption.
pub fn dispatch_sub_event<E: SubEvent>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let event_name = std::any::type_name::<E>();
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
            record_fault(
                Some(guard.0.logger()),
                &handler.plugin,
                handler.id.0,
                event_name,
                &*payload,
            );
        }
    }
    let Some(parent_handlers) = guard.0.event_bus().snapshot(TypeId::of::<E::Parent>()) else {
        return Ok(());
    };
    let parent_name = std::any::type_name::<E::Parent>();
    let mut parent = event.to_parent();
    let mut parent_faulted = false;
    for handler in parent_handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(&mut parent, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            parent_faulted = true;
            record_fault(
                Some(guard.0.logger()),
                &handler.plugin,
                handler.id.0,
                parent_name,
                &*payload,
            );
        }
    }
    if !parent_faulted {
        event.apply_parent(parent);
    }
    Ok(())
}

/// Dispatches a cancellable event for mutation paths, denying on the first handler panic.
///
/// Semantics differ from [`dispatch_event`] on purpose: a panic on a mutation path could leave a
/// half-applied change, so the first fault cancels the event, stops the remaining siblings, and
/// returns [`SdkError::PluginError`] naming the plugin and subscription. The depth guard drops on
/// the early return, and the event stays cancelled so the host can reject the mutation.
pub fn dispatch_event_deny_on_panic<E: Cancellable + 'static>(
    ctx: &mut dyn ServerContext,
    event: &mut E,
) -> SdkResult<()> {
    ctx.enter_dispatch()?;
    let guard = DispatchGuard(ctx);
    let Some(handlers) = guard.0.event_bus().snapshot(TypeId::of::<E>()) else {
        return Ok(());
    };
    let event_name = std::any::type_name::<E>();
    for handler in handlers {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (handler.handler)(event, &mut *guard.0);
        }));
        if let Err(payload) = outcome {
            event.set_cancelled(true);
            let fault = record_fault(
                Some(guard.0.logger()),
                &handler.plugin,
                handler.id.0,
                event_name,
                &*payload,
            );
            return Err(SdkError::PluginError(format!(
                "handler for plugin '{}' (subscription {}) panicked while dispatching {}; event cancelled: {}",
                fault.plugin, fault.subscription, fault.event, fault.message
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::any::{Any, TypeId};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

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
        dispatch_event(&mut host, &mut first)?;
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
        dispatch_event(&mut host, &mut second)?;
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
        dispatch_event(&mut host, &mut event)?;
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
                    let _ = dispatch_event(ctx, &mut inner);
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
        dispatch_event(&mut host, &mut outer)?;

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
                let _ = dispatch_event(ctx, e);
            },
        );

        let mut event = LoopEvent { count: 0 };
        let res = dispatch_event(&mut host, &mut event);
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
        dispatch_sub_event(&mut host, &mut event)?;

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
                            let _ = dispatch_event(ctx, e);
                        },
                    );
                    let mut event = LoopEvent { count: 0 };
                    let res = dispatch_event(&mut host, &mut event);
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
                    let _ = dispatch_event(ctx, &mut inner);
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

        dispatch_event(&mut host, &mut Outer)?;

        let recorded = depths.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(recorded, vec![1, 2, 1]);
        assert_eq!(late_hits.load(Ordering::Relaxed), 0);
        assert_eq!(host.dispatch_depth(), 0);
        assert!(host.event_bus().is_armed(TypeId::of::<Outer>()));

        dispatch_event(&mut host, &mut Outer)?;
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
        dispatch_event(&mut host, &mut event)?;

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
        let result = dispatch_event_deny_on_panic(&mut host, &mut event);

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
        fault::set_fault_hook(Arc::new(move |_record: &fault::FaultRecord| {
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
        dispatch_sub_event(&mut host, &mut event)?;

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
        dispatch_event(&mut host, &mut notification)?;
        assert_eq!(notification.hits, 1);
        assert_eq!(host.dispatch_depth(), 0);

        let mut mutation = DepthEvent {
            cancelled: false,
            hits: 0,
        };
        assert!(dispatch_event_deny_on_panic(&mut host, &mut mutation).is_err());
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
        dispatch_event(&mut host, &mut armed)?;
        assert_eq!(armed.hits, 1);

        assert!(bus.unsubscribe(EventOwner::new("p"), id));
        assert!(!bus.is_armed(type_id));

        let mut removed = ChurnEvent { hits: 0 };
        dispatch_event(&mut host, &mut removed)?;
        assert_eq!(removed.hits, 0);

        bus.subscribe(
            EventOwner::new("p"),
            EventPriority::Normal,
            |event: &mut ChurnEvent, _| event.hits += 1,
        );
        assert!(bus.is_armed(type_id));

        let mut rearmed = ChurnEvent { hits: 0 };
        dispatch_event(&mut host, &mut rearmed)?;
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
        dispatch_event(&mut host, &mut notified)?;
        assert!(!notified.is_cancelled());

        let mut denied = Quiet { cancelled: false };
        dispatch_event_deny_on_panic(&mut host, &mut denied)?;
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
        dispatch_sub_event(&mut host, &mut child)?;

        assert_eq!(PARENT_BUILDS.load(Ordering::SeqCst), 0);
        assert_eq!(
            snapshot_builds(),
            baseline,
            "an unarmed sub-event must not build a snapshot"
        );
        Ok(())
    }
}
