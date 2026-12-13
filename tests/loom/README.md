# Event-bus concurrency suites (loom model + OS-thread stress)

Opt-in concurrency coverage for `EventBus` (`src/event.rs`): subscribe, unsubscribe, and the
dispatch snapshot must not lose a registration, must not duplicate a handler inside one dispatch,
must not remove a sibling, and the dispatch-depth budget must stay per thread.

This package is deliberately **not** a member of the `sunrise-plugin-sdk` workspace and is listed
in the root `package.exclude`. The root `cargo test --all-features` gate therefore never resolves
`loom` (`loom` + `generator` + `scoped-tls`); the published crate's dependency graph is unchanged.

## Suites

| File | What it exercises | Dependencies |
| --- | --- | --- |
| `tests/bus_stress.rs` | The real `std::sync::Mutex`-backed table, driven by 8 OS threads with barriers: subscribe → dispatch → unsubscribe rounds, registry churn against a live dispatcher, and per-thread nested dispatch depth across hosts. | none |
| `tests/bus_model_loom.rs` | A loom model of the same lock discipline (`Mutex<Vec<Handler>>`, armed check and clone under one lock) with loom enumerating interleavings: no lost subscribe, no sibling removal, no torn or duplicated snapshot, in-flight handler clones outliving removal, per-thread depth budget. Gated by the `loom-test` feature. | `loom` |

## Commands

```bash
# Shipped-code stress only, no third-party dependencies:
cargo test --manifest-path tests/loom/Cargo.toml

# Stress + loom model (fetches loom):
cargo test --manifest-path tests/loom/Cargo.toml --features loom-test

# Gates for this package:
cargo fmt --manifest-path tests/loom/Cargo.toml --check
cargo clippy --manifest-path tests/loom/Cargo.toml --all-targets --features loom-test -- -D warnings

# Root gates are unchanged and never build this package:
cargo test --all-features
```

`LOOM_MAX_PREEMPTIONS` and `LOOM_MAX_BRANCHES` can bound a model run if a future model grows.

## Why the loom suite models the bus instead of linking it

`EventBus` takes the registry lock with `std::sync::Mutex`, so loom cannot observe it: loom only
instruments `loom::sync` operations. Loom's `thread::spawn` also requires the code under test to
reach a loom operation for the scheduler to preempt it, so wrapping the real bus in
`loom::model` would run each actor to completion and report success without exploring anything.
Making the bus loom-aware (`#[cfg(loom)] use loom::sync as sync;`) is the correct long-term
shape, but it is a change to `src/event.rs`, outside this suite's ownership. The model mirrors the
protocol exactly (including the armed check and clone-while-locked), and `bus_stress.rs` covers
the shipped implementation so the two cannot silently diverge on behaviour, only on interleaving
coverage.

## Known gaps

- The model duplicates the registry protocol; it cannot catch a regression that only exists in
  `src/event.rs`. The stress suite catches those when a scheduler hits the interleaving, but it is
  not exhaustive. Follow-up: make `src/event.rs` use `loom::sync` under a `cfg(loom)` alias and
  point a `loom::model` test at the real `EventBus`.
- ThreadSanitizer is not wired: the stable CI gate cannot use it, and `-Zsanitizer=thread` on
  `nightly` needs `rustup component add rust-src --toolchain nightly` plus `-Zbuild-std` so std is
  instrumented:
  `RUSTFLAGS=-Zsanitizer=thread cargo +nightly test -Zbuild-std --target x86_64-unknown-linux-gnu --manifest-path tests/loom/Cargo.toml`.
  The OS-thread stress suite is the portable substitute; run TSAN locally when the bus internals
  change.
- `EventBus::snapshot` is `pub(crate)`, so the stress suite observes it only through
  `dispatch_event`; there is no external test that calls `snapshot` directly.
