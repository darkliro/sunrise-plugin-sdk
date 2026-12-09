use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SubscriptionId(pub u64);

type HandlerFn = Arc<dyn Fn(&mut dyn Any) + Send + Sync>;

struct RegisteredHandler {
    id: SubscriptionId,
    plugin: String,
    priority: EventPriority,
    handler: HandlerFn,
}

#[derive(Default)]
pub struct EventBus {
    next_id: u64,
    handlers: HashMap<TypeId, Vec<RegisteredHandler>>,
}

impl fmt::Debug for EventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let listener_count: usize = self.handlers.values().map(Vec::len).sum();
        f.debug_struct("EventBus")
            .field("event_types", &self.handlers.len())
            .field("listener_count", &listener_count)
            .finish()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe<E: 'static>(
        &mut self,
        plugin: impl Into<String>,
        priority: EventPriority,
        handler: impl Fn(&mut E) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: HandlerFn = Arc::new(move |any: &mut dyn Any| {
            if let Some(event) = any.downcast_mut::<E>() {
                handler(event);
            }
        });
        self.register(TypeId::of::<E>(), plugin.into(), priority, wrapped)
    }

    pub fn subscribe_cancellable<E: Cancellable + 'static>(
        &mut self,
        plugin: impl Into<String>,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let wrapped: HandlerFn = Arc::new(move |any: &mut dyn Any| {
            if let Some(event) = any.downcast_mut::<E>() {
                if ignore_cancelled && event.is_cancelled() {
                    return;
                }
                handler(event);
            }
        });
        self.register(TypeId::of::<E>(), plugin.into(), priority, wrapped)
    }

    pub fn dispatch<E: 'static>(&self, event: &mut E) {
        if let Some(entries) = self.handlers.get(&TypeId::of::<E>()) {
            for entry in entries {
                (entry.handler)(event);
            }
        }
    }

    pub fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        let mut removed = false;
        self.handlers.retain(|_, entries| {
            if !removed {
                let before = entries.len();
                entries.retain(|entry| entry.id != id);
                if entries.len() != before {
                    removed = true;
                }
            }
            !entries.is_empty()
        });
        removed
    }

    pub fn unsubscribe_plugin(&mut self, plugin: &str) -> usize {
        let mut removed = 0;
        self.handlers.retain(|_, entries| {
            let before = entries.len();
            entries.retain(|entry| entry.plugin != plugin);
            removed += before - entries.len();
            !entries.is_empty()
        });
        removed
    }

    fn register(
        &mut self,
        type_id: TypeId,
        plugin: String,
        priority: EventPriority,
        handler: HandlerFn,
    ) -> SubscriptionId {
        self.next_id += 1;
        let id = SubscriptionId(self.next_id);
        let entries = self.handlers.entry(type_id).or_default();
        entries.push(RegisteredHandler {
            id,
            plugin,
            priority,
            handler,
        });
        entries.sort_by_key(|entry| (entry.priority, entry.id));
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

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
    fn priority_strict_order() {
        assert_eq!(EventPriority::Lowest.slot(), 0);
        assert_eq!(EventPriority::Low.slot(), 1);
        assert_eq!(EventPriority::Normal.slot(), 2);
        assert_eq!(EventPriority::High.slot(), 3);
        assert_eq!(EventPriority::Highest.slot(), 4);
        assert_eq!(EventPriority::Monitor.slot(), 5);

        let mut bus = EventBus::new();
        bus.subscribe_cancellable("p", EventPriority::Monitor, false, |e: &mut TestEvent| {
            e.trace.push("h_monitor");
        });
        bus.subscribe_cancellable("p", EventPriority::Normal, false, |e: &mut TestEvent| {
            e.trace.push("h_normal");
        });
        bus.subscribe_cancellable("p", EventPriority::Lowest, false, |e: &mut TestEvent| {
            e.trace.push("h_lowest");
        });
        bus.subscribe_cancellable("p", EventPriority::Highest, false, |e: &mut TestEvent| {
            e.trace.push("h_highest");
        });
        bus.subscribe_cancellable("p", EventPriority::Low, false, |e: &mut TestEvent| {
            e.trace.push("h_low");
        });
        bus.subscribe_cancellable("p", EventPriority::High, false, |e: &mut TestEvent| {
            e.trace.push("h_high");
        });

        let mut event = TestEvent::new();
        bus.dispatch(&mut event);

        assert_eq!(
            event.trace,
            vec![
                "h_lowest",
                "h_low",
                "h_normal",
                "h_high",
                "h_highest",
                "h_monitor",
            ]
        );
        assert!(!event.is_cancelled());
    }

    #[test]
    fn ignore_cancelled_skips_when_cancelled() {
        let mut bus = EventBus::new();
        bus.subscribe_cancellable("p", EventPriority::Lowest, false, |e: &mut TestEvent| {
            e.trace.push("h_cancel");
            e.set_cancelled(true);
        });
        bus.subscribe_cancellable("p", EventPriority::Normal, true, |e: &mut TestEvent| {
            e.trace.push("h_skip");
        });
        bus.subscribe_cancellable("p", EventPriority::High, false, |e: &mut TestEvent| {
            e.trace.push("h_observe");
        });
        bus.subscribe_cancellable("p", EventPriority::Monitor, false, |e: &mut TestEvent| {
            e.trace.push("h_monitor");
        });

        let mut event = TestEvent::new();
        bus.dispatch(&mut event);

        assert_eq!(event.trace, vec!["h_cancel", "h_observe", "h_monitor"]);
        assert!(event.is_cancelled());
    }

    #[test]
    fn uncancel_re_enables_ignore_cancelled() {
        let mut bus = EventBus::new();
        bus.subscribe_cancellable("p", EventPriority::Lowest, false, |e: &mut TestEvent| {
            e.trace.push("h_cancel");
            e.set_cancelled(true);
        });
        bus.subscribe_cancellable("p", EventPriority::Low, true, |e: &mut TestEvent| {
            e.trace.push("h_skipped_while_cancelled");
        });
        bus.subscribe_cancellable("p", EventPriority::Normal, false, |e: &mut TestEvent| {
            e.trace.push("h_uncancel");
            e.set_cancelled(false);
        });
        bus.subscribe_cancellable("p", EventPriority::High, true, |e: &mut TestEvent| {
            e.trace.push("h_runs_after_uncancel");
        });
        bus.subscribe_cancellable("p", EventPriority::Monitor, false, |e: &mut TestEvent| {
            e.trace.push("h_monitor");
        });

        let mut event = TestEvent::new();
        bus.dispatch(&mut event);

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
    }

    #[test]
    fn monitor_with_ignore_cancelled_skips_cancelled() {
        let mut bus = EventBus::new();
        bus.subscribe_cancellable("p", EventPriority::Normal, false, |e: &mut TestEvent| {
            e.trace.push("h_cancel");
            e.set_cancelled(true);
        });
        bus.subscribe_cancellable("p", EventPriority::Monitor, true, |e: &mut TestEvent| {
            e.trace.push("h_monitor_ignore");
        });
        bus.subscribe_cancellable("p", EventPriority::Monitor, false, |e: &mut TestEvent| {
            e.trace.push("h_monitor_all");
        });

        let mut event = TestEvent::new();
        bus.dispatch(&mut event);

        assert_eq!(event.trace, vec!["h_cancel", "h_monitor_all"]);
        assert!(event.is_cancelled());
    }

    #[test]
    fn unsubscribe_and_unsubscribe_plugin() {
        struct PingEvent {
            hits: Vec<&'static str>,
        }

        let mut bus = EventBus::new();
        let id_a1 = bus.subscribe("alpha", EventPriority::Low, |e: &mut PingEvent| {
            e.hits.push("a1");
        });
        bus.subscribe("alpha", EventPriority::Normal, |e: &mut PingEvent| {
            e.hits.push("a2");
        });
        bus.subscribe("beta", EventPriority::High, |e: &mut PingEvent| {
            e.hits.push("b1");
        });

        assert!(bus.unsubscribe(id_a1));
        assert!(!bus.unsubscribe(id_a1));

        let mut first = PingEvent { hits: Vec::new() };
        bus.dispatch(&mut first);
        assert_eq!(first.hits, vec!["a2", "b1"]);

        assert_eq!(bus.unsubscribe_plugin("alpha"), 1);
        assert_eq!(bus.unsubscribe_plugin("alpha"), 0);

        let mut second = PingEvent { hits: Vec::new() };
        bus.dispatch(&mut second);
        assert_eq!(second.hits, vec!["b1"]);
    }

    #[test]
    fn nested_dispatch_preserves_order_and_no_deadlock() {
        struct EventA;
        struct EventB;

        let trace = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let bus_slot: Arc<Mutex<Option<Arc<EventBus>>>> = Arc::new(Mutex::new(None));

        let mut bus = EventBus::new();

        {
            let trace = Arc::clone(&trace);
            let bus_slot = Arc::clone(&bus_slot);
            bus.subscribe("p", EventPriority::Lowest, move |_e: &mut EventA| {
                if let Ok(mut log) = trace.lock() {
                    log.push("EventA:Lowest");
                }
                let inner_bus = bus_slot
                    .lock()
                    .ok()
                    .and_then(|guard| guard.as_ref().map(Arc::clone));
                if let Some(bus_ref) = inner_bus {
                    let mut inner = EventB;
                    bus_ref.dispatch(&mut inner);
                }
            });
        }
        {
            let trace = Arc::clone(&trace);
            bus.subscribe("p", EventPriority::Monitor, move |_e: &mut EventA| {
                if let Ok(mut log) = trace.lock() {
                    log.push("EventA:Monitor");
                }
            });
        }
        {
            let trace = Arc::clone(&trace);
            bus.subscribe("p", EventPriority::Lowest, move |_e: &mut EventB| {
                if let Ok(mut log) = trace.lock() {
                    log.push("EventB:Lowest");
                }
            });
        }
        {
            let trace = Arc::clone(&trace);
            bus.subscribe("p", EventPriority::Monitor, move |_e: &mut EventB| {
                if let Ok(mut log) = trace.lock() {
                    log.push("EventB:Monitor");
                }
            });
        }

        let bus = Arc::new(bus);
        if let Ok(mut slot) = bus_slot.lock() {
            *slot = Some(Arc::clone(&bus));
        }

        let mut outer = EventA;
        bus.dispatch(&mut outer);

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
    }
}
