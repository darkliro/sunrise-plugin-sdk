//! Loom models for the `EventBus` registry protocol (behind the `loom-test` feature).
//!
//! The shipped bus keeps one `BusInner` behind a `std::sync::Mutex`: `subscribe`,
//! `unsubscribe`, `listener_count`, and `snapshot` all take that lock, and `snapshot` clones the
//! handler `Arc`s into a `Vec` under it before dispatch runs anything (`src/event.rs`). Loom can
//! only instrument `loom::sync` primitives, so this file re-expresses the same protocol with loom
//! primitives — one `Mutex<Vec<Handler>>` stands in for the per-event-type table, with the same
//! armed check and clone-while-locked rule — and lets loom enumerate the interleavings.
//! `bus_stress.rs` drives the real table with OS threads.

#![cfg(feature = "loom-test")]

use loom::cell::Cell;
use loom::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use loom::sync::{Arc, Mutex};

const PLUGIN_A: &str = "plugin-a";
const PLUGIN_B: &str = "plugin-b";

/// Depth cap for the model; the shape of the check is what matters, not the production value.
const MAX_DEPTH: usize = 2;

#[derive(Clone, Debug)]
struct Handler {
    id: u64,
    plugin: &'static str,
    calls: Arc<AtomicUsize>,
}

/// Stand-in for `BusInner` with a single event-type bucket.
#[derive(Default)]
struct Bus {
    next_id: AtomicU64,
    handlers: Mutex<Vec<Handler>>,
}

impl Bus {
    fn new() -> Self {
        Self::default()
    }

    fn subscribe(&self, plugin: &'static str) -> u64 {
        let mut handlers = self.handlers.lock().unwrap();
        let id = self
            .next_id
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        handlers.push(Handler {
            id,
            plugin,
            calls: Arc::new(AtomicUsize::new(0)),
        });
        id
    }

    fn unsubscribe(&self, id: u64) -> bool {
        let mut handlers = self.handlers.lock().unwrap();
        let before = handlers.len();
        handlers.retain(|handler| handler.id != id);
        handlers.len() != before
    }

    /// Armed check and clone in one critical section, like `EventBus::snapshot`.
    fn snapshot(&self) -> Option<Vec<Handler>> {
        let handlers = self.handlers.lock().unwrap();
        if handlers.is_empty() {
            return None;
        }
        Some(handlers.clone())
    }

    fn len(&self) -> usize {
        self.handlers.lock().unwrap().len()
    }
}

#[test]
fn concurrent_subscribes_are_not_lost() {
    loom::model(|| {
        let bus = Arc::new(Bus::new());
        let first = {
            let bus = Arc::clone(&bus);
            loom::thread::spawn(move || bus.subscribe(PLUGIN_A))
        };
        let second = {
            let bus = Arc::clone(&bus);
            loom::thread::spawn(move || bus.subscribe(PLUGIN_B))
        };
        // Dispatch may snapshot while both registrations are still landing.
        let raced = bus.snapshot();

        let id_a = first.join().unwrap();
        let id_b = second.join().unwrap();
        assert_ne!(id_a, id_b, "subscription ids must stay unique");
        assert_eq!(bus.len(), 2, "a concurrent subscribe was lost");

        if let Some(entries) = raced {
            let mut ids: Vec<u64> = entries.iter().map(|entry| entry.id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(
                ids.len(),
                entries.len(),
                "snapshot repeated a handler entry"
            );
        }

        assert!(bus.unsubscribe(id_a));
        assert!(
            !bus.unsubscribe(id_a),
            "a second unsubscribe must report false"
        );
        assert_eq!(bus.len(), 1);
    });
}

#[test]
fn unsubscribe_removes_only_its_own_subscription() {
    loom::model(|| {
        let bus = Arc::new(Bus::new());
        let kept = bus.subscribe(PLUGIN_A);
        let removed = bus.subscribe(PLUGIN_B);
        let remover = {
            let bus = Arc::clone(&bus);
            loom::thread::spawn(move || bus.unsubscribe(removed))
        };

        let entries = bus
            .snapshot()
            .expect("the kept handler keeps the bucket armed");
        assert!(
            entries.iter().any(|entry| entry.id == kept),
            "removing a sibling dropped the kept handler"
        );

        assert!(remover.join().unwrap());
        assert_eq!(bus.len(), 1);
        let remaining = bus.snapshot().expect("one handler remains");
        assert_eq!(remaining[0].id, kept);
        assert_eq!(remaining[0].plugin, PLUGIN_A);
    });
}

#[test]
fn snapshot_never_observes_a_torn_table() {
    loom::model(|| {
        let bus = Arc::new(Bus::new());
        let first = bus.subscribe(PLUGIN_A);
        let second = bus.subscribe(PLUGIN_B);
        let remover = {
            let bus = Arc::clone(&bus);
            loom::thread::spawn(move || bus.unsubscribe(first))
        };

        // Valid observations: the table before the remove, or after it. Never a half-retained
        // vector and never an empty `Some`.
        let ids: Vec<u64> = bus
            .snapshot()
            .expect("the bucket stays armed in both orders")
            .iter()
            .map(|entry| entry.id)
            .collect();
        assert!(
            ids == [first, second] || ids == [second],
            "snapshot observed a torn table: {ids:?}"
        );

        assert!(remover.join().unwrap());
        assert_eq!(bus.snapshot().expect("one remains")[0].id, second);
    });
}

#[test]
fn in_flight_snapshot_clones_outlive_the_subscription() {
    loom::model(|| {
        let bus = Arc::new(Bus::new());
        let id = bus.subscribe(PLUGIN_A);
        let in_flight = bus.snapshot().expect("armed");
        let calls = Arc::clone(&in_flight[0].calls);

        // Dispatch reads the cloned handler while the registry drops its own copy.
        let dispatcher = {
            let handler = in_flight[0].clone();
            loom::thread::spawn(move || handler.calls.fetch_add(1, Ordering::SeqCst))
        };
        let remover = {
            let bus = Arc::clone(&bus);
            loom::thread::spawn(move || bus.unsubscribe(id))
        };

        dispatcher.join().unwrap();
        assert!(remover.join().unwrap());
        assert!(
            bus.snapshot().is_none(),
            "unsubscribe prunes the empty bucket"
        );
        assert_eq!(in_flight[0].id, id);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    });
}

loom::thread_local! {
    /// Model of the bus's `DISPATCH_DEPTH` counter.
    static DEPTH: Cell<usize> = Cell::new(0);
}

fn enter_depth() -> Result<(), ()> {
    DEPTH.with(|depth| {
        if depth.get() >= MAX_DEPTH {
            return Err(());
        }
        depth.set(depth.get() + 1);
        Ok(())
    })
}

fn exit_depth() {
    DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
}

fn climb() {
    for _ in 0..MAX_DEPTH {
        enter_depth().expect("depth below the cap must be accepted");
    }
    assert_eq!(DEPTH.with(Cell::get), MAX_DEPTH);
    assert!(
        enter_depth().is_err(),
        "the cap must trip on the owning thread"
    );
    for _ in 0..MAX_DEPTH {
        exit_depth();
    }
    assert_eq!(DEPTH.with(Cell::get), 0);
}

#[test]
fn dispatch_depth_budget_is_per_thread() {
    loom::model(|| {
        let arrived = Arc::new(AtomicUsize::new(0));
        let worker = {
            let arrived = Arc::clone(&arrived);
            loom::thread::spawn(move || {
                climb();
                arrived.fetch_add(1, Ordering::SeqCst);
            })
        };
        // Interleave with the worker while it is mid-climb: a shared depth counter would make one
        // thread spend the other's budget and trip the cap early.
        climb();
        while arrived.load(Ordering::SeqCst) == 0 {
            loom::thread::yield_now();
        }
        worker.join().unwrap();
    });
}
