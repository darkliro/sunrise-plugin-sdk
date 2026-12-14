//! Concurrency stress suite for the shipped [`EventBus`], with no third-party dependencies.
//!
//! `bus_model_loom.rs` proves the registry protocol on a model; this file drives the real
//! `std::sync::Mutex`-backed table with OS threads and barriers so the code that ships is
//! exercised under interleavings a scheduler actually produces. See `README.md` for why loom
//! cannot instrument the real bus from outside the crate.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use sunrise_plugin_sdk::event::{EventPriority, dispatch_event_observe};
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::server::{MAX_DISPATCH_DEPTH, ServerContext};

/// One static plugin name per racer keeps the minted `EventOwner` borrow `'static`, so the token
/// can move into a worker thread alongside a cloned bus handle.
const PLUGINS: [&str; 8] = ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7"];

/// Event type whose handlers the racers add and remove.
struct Ping;

/// Event type used for the nested-depth workers.
struct LoopEvent {
    count: usize,
}

#[test]
fn subscribe_and_unsubscribe_race_the_dispatcher() {
    const ROUNDS: usize = 64;
    const BATCH: usize = 3;
    let racers = PLUGINS.len();

    let mut host = LiveServerHost::new();
    let bus = host.event_bus().clone();
    let subscribe_done = Arc::new(Barrier::new(racers + 1));
    let first_batch_done = Arc::new(Barrier::new(racers + 1));
    let unsubscribe_done = Arc::new(Barrier::new(racers + 1));
    let second_batch_done = Arc::new(Barrier::new(racers + 1));

    let hits: Vec<Arc<AtomicUsize>> = (0..racers).map(|_| Arc::new(AtomicUsize::new(0))).collect();

    let workers: Vec<_> = (0..racers)
        .map(|index| {
            let bus = bus.clone();
            let owner = host.event_owner(PLUGINS[index]);
            let hits = Arc::clone(&hits[index]);
            let subscribe_done = Arc::clone(&subscribe_done);
            let first_batch_done = Arc::clone(&first_batch_done);
            let unsubscribe_done = Arc::clone(&unsubscribe_done);
            let second_batch_done = Arc::clone(&second_batch_done);
            std::thread::spawn(move || {
                for round in 1..=ROUNDS {
                    let counter = Arc::clone(&hits);
                    let id = bus.subscribe::<Ping>(owner, EventPriority::Normal, move |_, _| {
                        counter.fetch_add(1, Ordering::SeqCst);
                    });
                    subscribe_done.wait();

                    // Registered before the first batch: every handler must be called once per
                    // dispatch, and never twice (a torn or duplicated snapshot would overshoot).
                    first_batch_done.wait();
                    let expected = round * BATCH;
                    assert_eq!(
                        hits.load(Ordering::SeqCst),
                        expected,
                        "handler {index} missed or repeated calls while subscribed"
                    );

                    assert!(
                        bus.unsubscribe(owner, id),
                        "unsubscribe must remove the subscription it was given"
                    );
                    unsubscribe_done.wait();

                    // The snapshot that dispatch takes after this point must not contain the
                    // removed handler, so the second batch cannot add a single call.
                    second_batch_done.wait();
                    assert_eq!(
                        hits.load(Ordering::SeqCst),
                        expected,
                        "handler {index} ran after unsubscribe returned"
                    );
                }
                assert_eq!(hits.load(Ordering::SeqCst), ROUNDS * BATCH);
            })
        })
        .collect();

    for _ in 0..ROUNDS {
        subscribe_done.wait();
        for _ in 0..BATCH {
            dispatch_event_observe(&mut host, &mut Ping)
                .expect("notification dispatch must not fail");
        }
        first_batch_done.wait();
        unsubscribe_done.wait();
        assert_eq!(
            bus.listener_count_for::<Ping>(),
            0,
            "unsubscribe left entries in the table"
        );
        for _ in 0..BATCH {
            dispatch_event_observe(&mut host, &mut Ping)
                .expect("notification dispatch must not fail");
        }
        second_batch_done.wait();
    }

    for worker in workers {
        worker.join().expect("racing worker panicked");
    }
    assert_eq!(bus.listener_count(), 0);
}

#[test]
fn registry_churn_keeps_the_table_exact() {
    const ITERATIONS: usize = 400;

    let mut host = LiveServerHost::new();
    let bus = host.event_bus().clone();
    let finished = Arc::new(AtomicUsize::new(0));

    let workers: Vec<_> = (0..PLUGINS.len())
        .map(|index| {
            let bus = bus.clone();
            let owner = host.event_owner(PLUGINS[index]);
            let finished = Arc::clone(&finished);
            let calls = Arc::new(AtomicUsize::new(0));
            let worker_calls = Arc::clone(&calls);
            std::thread::spawn(move || {
                for _ in 0..ITERATIONS {
                    let counter = Arc::clone(&worker_calls);
                    let id = bus.subscribe::<Ping>(owner, EventPriority::Normal, move |_, _| {
                        counter.fetch_add(1, Ordering::SeqCst);
                    });
                    assert!(
                        bus.unsubscribe(owner, id),
                        "worker {index} could not remove its own subscription"
                    );
                }
                finished.fetch_add(1, Ordering::SeqCst);
                worker_calls
            })
        })
        .collect();

    let mut dispatches = 0usize;
    while finished.load(Ordering::SeqCst) != PLUGINS.len() {
        dispatch_event_observe(&mut host, &mut Ping).expect("notification dispatch must not fail");
        dispatches += 1;
    }

    for worker in workers {
        let calls = worker.join().expect("churn worker panicked");
        assert!(
            calls.load(Ordering::SeqCst) <= dispatches,
            "a subscription was dispatched more often than a dispatch happened"
        );
    }
    assert_eq!(bus.listener_count(), 0, "churn leaked a handler");
}

#[test]
fn dispatch_depth_budget_is_thread_local() {
    const THREADS: usize = 4;

    let rendezvous = Arc::new(Barrier::new(THREADS));
    let workers: Vec<_> = (0..THREADS)
        .map(|_| {
            let rendezvous = Arc::clone(&rendezvous);
            std::thread::spawn(move || {
                let mut host = LiveServerHost::new();
                host.subscribe::<LoopEvent>(
                    "depth",
                    EventPriority::Normal,
                    move |event: &mut LoopEvent, ctx| {
                        event.count += 1;
                        // Force the threads to overlap mid-recursion: a shared depth counter
                        // would make this rendezvous trip the other threads' budget.
                        if event.count == MAX_DISPATCH_DEPTH / 2 {
                            rendezvous.wait();
                        }
                        let _ = dispatch_event_observe(ctx, event);
                    },
                );
                let mut event = LoopEvent { count: 0 };
                dispatch_event_observe(&mut host, &mut event)
                    .expect("nesting below the cap must succeed");
                (event.count, host.dispatch_depth())
            })
        })
        .collect();

    for worker in workers {
        let (count, depth) = worker.join().expect("depth worker panicked");
        assert_eq!(
            count, MAX_DISPATCH_DEPTH,
            "a worker lost depth budget to another thread"
        );
        assert_eq!(depth, 0, "the depth guard leaked");
    }
}
