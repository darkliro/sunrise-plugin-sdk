# `Server` vs `ServerContext`: options for DE1

Design input, not a patch. The probe (ChestShop + DeluxeMenus, 10 green tests)
measured this as the largest ergonomic wart on v5.0.0. DE1 owns the trait
surface; this page gives the measurement and three shapes, with the invariant
each one breaks.

## Measurement

* `server::Server` declares **8** methods: `with_world`,
  `with_container_world`, `world_ids`, `online_players`, `with_player`,
  `player_by_name`, `online_player_ids`, `broadcast`.
* `server::ServerContext` declares the same 8 with identical signatures (plus
  the rest of the plugin surface, ~43 required methods).
* `LiveServerHost` implements **both**, so an unqualified call on it is
  ambiguous (`E0034`): `host.with_player(..)`, `host.with_world(..)`,
  `host.with_container_world(..)` all need UFCS (`ServerContext::with_player` /
  `Server::with_player`).
* `MockServer` implements `Server` but **not** `ServerContext`. README.md:228
  makes that deliberate: `MockServer` intentionally does not implement
  `PluginHost`, "so mocks cannot be used to bypass the host boundary". A test
  that drives both a live host and a mock therefore mixes the two traits, and
  the same call has a different qualification on each type.

The overlap is the whole of `Server`; there is no method that only `Server`
adds.

## Option A - `ServerContext: Server`

Make `Server` the base trait and declare the 8 shared methods **only** there;
`ServerContext` keeps its extra methods and inherits the 8.

```rust
pub trait Server { /* 8 methods */ }
pub trait ServerContext: Server { /* ~35 extra methods */ }
```

* Removes the ambiguity: one declaration, one method candidate.
* `LiveServerHost` already implements both, so its impl blocks only need the
  shared methods moved from `impl ServerContext` to `impl Server`.
* Keeps `MockServer: Server` only, so the mock-boundary invariant survives.
* Cost: every `ServerContext` implementor must also implement all 8 read/write
  `Server` methods. A third-party host that today implements only
  `ServerContext` grows a second impl block. That is the "big constraint on
  third-party hosts" the lead flagged. The compile_fail host stub in
  `server.rs` also has to implement `Server`, and the doctest that proves a
  missing capability fails must keep failing for the right reason.

## Option B - `Server: ServerContext`

Leave the 8 methods on `ServerContext` and make `Server` a marker/superset:

```rust
pub trait Server: ServerContext { /* no new shared methods */ }
```

* Removes the ambiguity cleanly: `Server` no longer declares its own copies.
* Cost: `MockServer` must implement `ServerContext` (~43 methods) to implement
  `Server`, which destroys the deliberate mock boundary at README.md:228. A
  mock would then be able to reach the plugin surface, the exact bypass the
  invariant exists to prevent. **Rejected on that invariant.**

## Option C - rename the 8 methods on `Server` (recommended)

Keep both traits independent and give the host-side methods names that say they
are host-side:

```rust
pub trait Server {
    fn host_with_world(..) -> bool;
    fn host_with_container_world(..) -> bool;
    fn host_world_ids(..) -> Vec<WorldId>;
    fn host_online_players(..) -> Vec<PlayerRef>;
    fn host_with_player(..) -> bool;
    fn host_player_by_name(..) -> Option<PlayerId>;
    fn host_online_player_ids(..) -> Vec<PlayerId>;
    fn host_broadcast(..);
}
```

* Removes `E0034`: no two traits declare the same method name on one type.
* Changes no invariant: `MockServer` stays `Server`-only; `LiveServerHost` keeps
  both.
* No third-party host is forced to grow a second impl block; only the host-side
  callers of `Server` rename.
* Cost: 8 renames on a host-facing trait (`MockServer`, its tests, the fork's
  test host, and any embedder that uses `Server` directly). Mechanical, and a
  migration note covers it.
* Naming: `host_*` is the existing vocabulary (`CommandHost`, `PluginHost`,
  `FoliaHost`); it reads as "this is the host side, not the plugin view".

## Recommendation

Option C. It fixes the measured defect without touching the plugin surface and
without weakening the mock boundary; Option A is acceptable if DE1 wants one
trait hierarchy and is willing to make the 8 read/write methods mandatory for
every host; Option B trades a real security invariant for ergonomics and should
not land.

Whichever shape DE1 picks, the capability note in `taxonomy.toml` should cite
`src/server.rs#ServerContext` (the plugin-visible handle) and keep `Server` out
of the plugin capability claims: it is host-side only.
