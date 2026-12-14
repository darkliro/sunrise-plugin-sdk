# Changelog

All notable changes to `sunrise-plugin-sdk` are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the crate adheres to [Semantic Versioning](https://semver.org/).

## [5.0.0] - 2026-12-14

Breaking release. Five changes stop a plugin compiling or loading. The crate version is `5.0.0`
and `CURRENT_API_VERSION` is `{ major: 5, minor: 0 }`. A 5.0 host **rejects every 4.x plugin**, so
this is a coordinated flag day, not a rolling upgrade: every plugin, including third-party plugins,
must re-pin to 5.x and re-declare `ApiVersion::new(5, 0)` in the same move. There is no compatibility
shim; the major is the signal that the 4.x config contract is no longer negotiable.

### Changed (breaking)

- **Scheduler entry points require a `SchedulerOwner`.** Before 5.0, `ctx.server().scheduler_mut()`
  handed a plugin the public scheduler surface, so a plugin could call
  `cancel_plugin("victim")` and withdraw every queued task another plugin owned. It could also call
  `schedule("victim", ..)` to book work under a name it did not own, so disabling the victim
  withdrew the attacker's tasks while the attacker's own disable left them running. `schedule`,
  and `cancel` now take a `SchedulerOwner` that only `PluginContext` can mint, bound to the
  context's own plugin name, and a callback's `TaskHandle::cancel` only reaches tasks of its own
  plugin. `cancel_plugin` is gone from the plugin surface: bulk teardown is the host-only
  `PluginHost::cancel_plugin_tasks`. Cross-plugin cancellation and impersonation are no longer
  expressible from a plugin, and a forged token is a compile error. Migration: take `ctx.scheduler_owner()` and pass it where the caller-supplied name used to
  go.
- **`CURRENT_API_VERSION` is `{ major: 5, minor: 0 }`, and a 5.0 host rejects 4.x plugins.** The
  per-plugin `config()` default introduced in 4.1 is now part of the 5.x contract; because
  negotiation compares the major, a 4.1 plugin that a 4.x host accepted no longer loads on 5.0. That
  makes the config change visible at load time instead of a silent semantic shift. Migration:
  re-declare `ApiVersion::new(5, 0)` in `PluginMeta` and re-pin the crate to `v5.0.0` in the same
  change. This is a flag day: no 4.x plugin loads on a 5.0 host.
- **The scoped config view rejects path traversal itself.** `ScopedConfigStore` now rejects
  parent-directory (`..`) and absolute paths before it prefixes `plugins/<name>/`, returning
  `SdkError::ConfigError`, instead of forwarding whatever the caller passed to the host store. The
  `ConfigStore` trait documents the relative-path contract, so SDK isolation no longer depends on a
  third-party host implementing `root.join(path)` safely. Migration: pass paths relative to the
  plugin root (`config.toml`, `sub/dir/file.toml`); a `..` component or a leading `/` is now an
  error, and a path already prefixed with the plugin name is double-scoped and wrong.
- **Plugin names are validated at registration.** `PluginManager::register` rejects a name that is
  empty, contains a NUL byte, or contains `/`, `\`, or `..`, because the name is also the
  `plugins/<name>/` directory component. A name such as `../shop` or `a/b` can no longer address
  another plugin's directory. Migration: use a plain kebab-case identifier such as `sunrise-shop`;
  every known plugin already does.

### Removed

- **The `Event` trait was removed.** `pub trait Event: 'static {}` was an empty marker: no method
  used it, and dispatch/subscription are bounded by `'static`, so it added a bound without adding a
  contract. It is gone from the prelude, along with the `impl Event for CustomPluginEvent {}` that
  existed only to satisfy it. Migration: delete any `impl Event for MyEvent {}` block, change an
  `E: Event` bound to `E: 'static`, and drop `Event` from imports. No runtime behaviour changes.

## [4.1.0] - 2026-12-14

Minor release. Two documented behaviours change. Neither breaks a consumer in its usual form, but
one of them does change a return type at source level, so read its entry before bumping. A 4.1 host
still accepts a plugin that declares `ApiVersion::new(4, 0)`: negotiation compares the major and
refuses only a newer minor, so the `4.x` ecosystem does not have to move again. The crate version
is `4.1.0` and `CURRENT_API_VERSION` is `{ major: 4, minor: 1 }`.

### Changed

- **A plugin that declares no `api_version` is refused.** `PluginMeta::api_version` used to be
  optional in a way that let a plugin load on any host, which meant a 3.x-era plugin could be
  enabled on a 4.x surface it cannot survive. The check now runs through
  `ApiVersion::is_compatible_with`, and a missing version fails the enable: the plugin is
  quarantined as `PluginState::Failed(reason)`, the reason names the plugin, and it carries the
  one-line fix — declare the API the plugin targets, e.g.
  `PluginMeta::new("name", "1.0.0").with_api_version(ApiVersion::new(4, 0))`.
  A plugin that already calls `with_api_version` needs no change.
- **`PluginContext::config()` is namespaced per plugin.** The plugin config store now lives under
  `plugins/<name>/`, the same root as `data_dir()`, so two plugins that both read `config.txt`
  can no longer collide or overwrite each other. The host-shared store is still reachable through
  `PluginContext::host_config()` for the rare legitimate cross-plugin or host-config read; it is no
  longer what `config()` returns. A plugin that kept its config in the host-shared store has to
  move that file under `plugins/<name>/` once; the SDK does not migrate it, and the plugin
  otherwise starts from its defaults.
  Source-level break: `config()` now returns the `ScopedConfigStore` view by value instead of
  `&dyn ConfigStore`. A call site that relied on the borrow, e.g.
  `load_or_default_raw(ctx.config(), ...)`, must take it: `&ctx.config()`. `ConfigStore` is
  implemented for the view, so everything else works unchanged.

## [4.0.0] - 2026-12-14

Breaking release. Four API breaks: dispatch is fail-closed by construction, container access is
only reachable through `ContainerWorld`, every public enum is `#[non_exhaustive]`, and plugins and
callbacks are `Send + Sync`.

### Changed (breaking)

- **Dispatch is fail-closed by construction.** `dispatch_event` and `dispatch_sub_event` now
  require `Cancellable` and use the deny path: the first handler fault cancels the event, stops
  the remaining siblings, and returns `SdkError::PluginError`. The old containment-only path is
  now the explicitly named `dispatch_event_observe` / `dispatch_sub_event_observe` for events that
  cannot be cancelled. `dispatch_event_deny_on_panic` was removed.
  Migration: mutation call sites keep `dispatch_event`; notification call sites whose event is not
  `Cancellable` switch to `dispatch_event_observe` (or `dispatch_sub_event_observe`).
- **Container access is only `ContainerWorld`.** `World::with_container` (deprecated in 3.9.0) was
  removed, and `ContainerWorld` joined the prelude.
  Migration: implement `ContainerWorld` on the host world type and call
  `ContainerWorld::with_container`; a host without container support simply does not implement the
  trait.
- **Public enums are `#[non_exhaustive]`.** Every public enum, plus `SdkError`, is
  `#[non_exhaustive]`, so downstream matches must include a wildcard arm.
  Migration: add the wildcard arm; a variant added in a minor release is additive.
- **`CURRENT_API_VERSION` is now `{ major: 4, minor: 0 }`.** The negotiation constant tracks the
  crate's major, so a 4.0.0 host rejects 3.x plugins instead of loading one into a surface it
  cannot survive. Migration: plugin metas declare `ApiVersion::new(4, 0)`.
- **Plugins and callbacks are `Send + Sync`.** `Plugin`, `PluginBootstrap`, `LifecycleHandler`,
  the `Scheduler`/`DynScheduler` task callback, the Folia task aliases (`OnceTask`,
  `RepeatingTask`, `AsyncOnceTask`, `AsyncRepeatingTask`) and `LevelTask` all require `Sync` in
  addition to `Send`. That is what makes `LiveServerHost` `Send + Sync`, pinned by a compile-time
  assertion alongside `PluginRuntime`, `MockServer` and `EventBus`.
  Migration: a plugin or callback capturing `Rc`, `RefCell` or `Cell` must move that state to
  `Arc`/`Mutex` (or a thread-local, if it really is per-thread). Owned data and captures that were
  already `Send + Sync` need no change.
- **Observe dispatch cannot forbid a cancellable event.** Stable Rust has no negative bounds, so
  routing a `Cancellable` event through `dispatch_event_observe` compiles and gives up
  cancel-on-fault for that call. The split is enforced by the type system on the deny path only;
  the observe path is an explicit opt-in the caller makes on purpose.

### Added

- `ServerContext::with_container_world` (and `Server::with_container_world`) hands out the
  `ContainerWorld` capability for one world as a scoped view. Both are defaulted to `false`: a host
  that cannot reach containers reports no support, and a host that can must override them. Making
  the capability reachable is all this release does — the `sunrise-main` host does not implement
  `ContainerWorld` yet, so container logging is not functional there and is tracked as a follow-up. Making container access
  `ContainerWorld`-only had left plugins without a way to reach the trait: `with_world` yields
  `&mut dyn World`, which cannot be downcast to a capability trait. The method is defaulted to
  `false`, so a host written before 4.0.0 keeps compiling and reports no container support.
- `dispatch_event_observe`, `dispatch_sub_event_observe`, and `PluginContext::dispatch_observe`.

## [3.9.0] - 2026-12-13

Host-integration and dispatch-robustness release. Existing plugins still compile: the new world
capability is additive, `World::with_container` keeps a deprecated default, and command handlers
still see their raw `&[String]` arguments.

### Added

- `CommandContext::parsed`: typed command arguments (integer, bool, block position, entity
  selector, quoted string, greedy string) parsed on each call (validation already ran) into
  `ParsedArgs`, while the raw `&[String]` arguments stay available unchanged.
- `ContainerWorld`, an additive world capability for container block access. `World::with_container`
  remains as a deprecated default that returns `false` unless overridden, with removal scheduled
  for v4; hosts implement the capability trait instead.
- Host command and service minting: `ServerContext::register_host_command`,
  `register_host_command_with_completer`, and `register_host_service`, all bound to a crate-private
  `HOST_OWNER` (`sunrise.host`) that no plugin may claim. There is no public `HOST` token.
- `LevelServerContext` and `LevelContext::with_server`: handlers opt in to a world-scoped server
  view lent synchronously for the call, without widening `LevelContext`'s read-only surface.
- A bounded fault ring on every bus: the newest 64 `FaultRecord`s (plugin, event `TypeId` and name,
  subscription id, priority, notification/deny path, redacted message, wall-clock instant) are
  readable through `EventBus::faults`; overflow drops the oldest record. Level dispatch reports
  through the same ring instead of stderr only.
- The offline name-to-UUID contract is documented: known players only, ASCII case-insensitive
  matching, `None` for unknown names or ids, and no disk-backed index before v4.
- A foreign-host integration double (`tests/sdk_v38_foreign_host_e2e.rs`) that implements the public
  host traits from scratch, outside `LiveServerHost` and `MockServer`, and tears them down.
- A fuzz/property harness (`fuzz/`): `cargo fuzz` targets for command-line tokenization, Brigadier
  argument parsing, and namespaced keys, plus a dependency-free seeded property runner proving that
  malformed input never panics.
- Host-emission parity ledger (`parity/PARITY_LEDGER.toml`): one `[[family]]` row per
  CoreProtect listener family, recording the SDK events it requires and whether the engine host
  emits them today, with `family_count`, `emitted_count`, and `event_total` drift-gated.
  `python3 tools/parity_check.py . --strict` rejects a ledger whose counts, families, or declared
  event types no longer match the reference set or the crate.
- A real plugin template. `templates/new-sunrise-plugin` is now a complete, standalone plugin
  (config store, data-directory marker, one command with a required argument, one event
  subscription, and teardown), rendered by `tools/scaffold.sh` with the plugin name and command
  label substituted. It declares `ApiVersion::new(3, 8)` and carries an empty `[workspace]` so a
  scaffolded copy is never absorbed into another Cargo project.
- CI gates: `fmt`, `clippy -D warnings`, `test --all-features`, `doc` with warnings denied,
  a required `cargo deny` policy check, and the MSRV job. `deny.toml` permits only permissive
  licenses, one version per crate, and crates.io as the only source.
- Loom model and OS-thread stress suites for `EventBus` in `tests/loom`, an excluded package gated
  by its `loom-test` feature: no lost subscribe, no duplicated or torn snapshot, in-flight handler
  clones outliving removal, and per-thread dispatch depth.

### Changed

- `EventBus` is now `Send + Sync`: the subscription table lives behind `Arc<Mutex<..>>` with plain
  maps and an atomic id source. Dispatch snapshots clone handler `Arc`s and drop the registry lock
  before any handler runs, so a handler may subscribe, unsubscribe, or dispatch re-entrantly.
- Dispatch-depth bookkeeping is per call-chain (thread-local) instead of on the shared bus, so two
  threads sharing one bus each get the full `MAX_DISPATCH_DEPTH` budget. The limit stays 16.
- Zero-listener dispatch is allocation-free: snapshotting returns `None` when no handler is armed,
  so an unarmed dispatch builds no `Vec`, clones no `Arc`, and skips building a sub-event parent
  payload, while snapshot-on-write semantics stay intact.
- `MockServer` is now `Send + Sync`; its test scheduler queue is mutex-guarded internally.
- MSRV is now Rust 1.88, measured rather than aspirational: the crate relies on let-chains
  (stable 1.88) and trait-upcasting coercion (stable 1.86). Two `Entry::insert_entry` calls became
  `or_insert` (same `&mut`, no behaviour change), `Cargo.toml` declares `rust-version = "1.88"`,
  and CI checks the crate on a 1.88.0 toolchain, so an older compiler now fails with a clear error
  instead of a wall of feature-gate diagnostics.

### Fixed

- Event-dispatch panic handling is split by fault semantics. Notification dispatch
  (`dispatch_event`, `dispatch_sub_event`, `dispatch_level_event`) catches each panicking handler,
  reports it through a panic-free fault reporter, and keeps dispatching siblings; a fault in the
  parent phase of a sub-event skips `apply_parent` instead of copying a half-mutated parent.
  Mutation paths use `dispatch_event_deny_on_panic`, which cancels the event, stops the remaining
  siblings, and returns `SdkError::PluginError` naming the plugin and subscription.
- Panic containment now refuses to build under `panic = "abort"` (a `compile_error!` in
  `src/panic.rs`), because no guard can run there. `panic = "unwind"` is a build requirement, not
  an assumption.
- `World::spawn_entity_with_data` no longer drops `Some(data)` when a host inherits the default:
  it returns `SdkError::Unsupported("entity data not supported by this host")` and spawns nothing.
  `None` still delegates to `World::spawn_entity`, and `MockWorld` still stores the payload and
  exposes it through `Entity::persistent_data`.
- Entity persistent-data provenance: the `bool` from `Entity::set_persistent_data` is an applied
  flag, not a capability flag. A host returns `true` only after the write reaches its durable
  entity store and `persistent_data()` reads the same bytes back; hosts without entity persistence
  keep the default `false`, and a bare `Entity` impl is tested to reject the write and read `None`.
- `LiveServerHost` stays `Send` but not `Sync` until the v4 callback-sync sweep, because plugin and
  task callbacks are only bounded by `Send`; the contract is documented alongside the thread-safety
  notes.

## [3.8.0] - 2026-12-11

Level-scoped event release. Existing plugins still compile: `EventBus` becomes a cheap clone
handle and every previous method keeps its name and behaviour.

### Added

- `LevelContext`, a narrow read-only view of the level an event fired in (world id, block,
  chunk load state, surface height, day/game time, weather, difficulty, game rules, world border,
  biome). It deliberately cannot write blocks, reach players, run commands, or schedule tasks.
- `EventBus::subscribe_level` / `subscribe_level_cancellable`, `PluginContext::subscribe_level` /
  `subscribe_level_cancellable`, `EventBus::listener_count_level_for`, and
  `dispatch_level_event`.
- `EventBus` is now a cloneable handle over one shared subscription table and dispatch depth, so a
  host can hold a handle while a plugin context registers through another.

### Validation

- Unit tests cover shared clones, level listener counts, and level dispatch sharing the recursion
  budget with server dispatch.

## [3.7.0] - 2026-12-11

CoreProtect listener-parity release. Existing plugins still load: every new event is additive, the
one changed payload only gains fields, and the new `ServerContext` method has a default.

### Added

- Block events: `BlockFertilizeEvent` (clicked block, actor, bone-meal item, and every grown
  `(pos, state)`), `BlockFormEvent` (old and new state for snow/ice/cobblestone formation), and
  `CampfireStartEvent` (campfire position, source item, optional player).
- Player events: `PlayerItemBreakEvent`, `PlayerPickupArrowEvent` (arrow entity plus the produced
  item), and `PlayerTakeLecternBookEvent`.
- Client messaging: `PluginMessageEvent`, `PlayerRegisterChannelEvent`,
  `PlayerUnregisterChannelEvent`, and `ServerContext::send_plugin_message`, a defaulted method that
  hosts without client messaging reject with `SdkError::Unsupported`. `MockServer` records the
  payloads (`MockServer::plugin_messages`) so hosts and plugins can be tested end to end.
- `InventoryMoveItemEvent` now carries `source_holder`, `destination_holder`, `source_slot`, and
  `destination_slot`, so hopper moves can be located instead of only classified by inventory kind.
- `CURRENT_API_VERSION` is now `{ major: 3, minor: 7 }`.

### Validation

- New unit tests cover the added event payloads and the plugin-message sink on `LiveServerHost`.

## [3.6.0] - 2026-12-10

CoreProtect-facing seam release. Existing v3.5.0 plugins compile and load unchanged: every new trait method has a default implementation.

### Added

- `World::with_container`, a scoped accessor for the container inventory at a `BlockPos`, defaulting to `false`. `MockWorld` stores containers for real (`MockWorld::set_container`, `World::with_container`), so `LiveServerHost` inherits the behaviour through its worlds.
- `Entity::persistent_data` / `Entity::set_persistent_data`, opaque host-native entity data, defaulting to `None` / `false`. `MockEntity` stores it for real.
- `World::spawn_entity_with_data`, which adds opaque persistent data to a spawn request; it defaults to `World::spawn_entity` (dropping the data) and is implemented on `MockWorld`.
- `BlockEntityData::encode_into` / `BlockEntityData::decode_from`, a self-describing codec that round-trips `Sign`, `Chest`, `Spawner`, and `Beacon` snapshots (including item stacks and their data components) through a `PersistentDataContainer`, so plugins can persist block-entity contents via `World::with_block_entity`.
- `CURRENT_API_VERSION` is now `{ major: 3, minor: 6 }`.

### Validation

- New integration test `tests/sdk_v36_coreprotect_seams_e2e.rs` exercises S1 (containers), S2 (entity persistent data), and S3 (block-entity data) end-to-end on `LiveServerHost`.

## [3.5.0] - 2026-12-10

World lifecycle release. Existing v3.4.0 plugins compile and load unchanged: the new `ServerContext` methods have default implementations.

### Added

- `ServerContext::create_world`, `ServerContext::unload_world`, and `ServerContext::delete_world`, defaulting to `SdkError::Unsupported` so custom `ServerContext` implementations only opt in.
- `LiveServerHost` (via `MockServer::create_world`/`unload_world`/`delete_world`) manages its world map for real: a duplicate create is rejected, unloading detaches a loaded world, and the default `overworld` cannot be unloaded or deleted.
- `SdkError::Unsupported(String)` for capabilities a host does not provide.
- `DEFAULT_WORLD_ID` (`"overworld"`).
- `ApiVersion` for plugin metadata is unchanged; `CURRENT_API_VERSION` is now `{ major: 3, minor: 5 }`.

### Validation

- New unit and integration tests cover create/unload/delete on `LiveServerHost` and `MockServer`, including duplicate ids, missing worlds, and default-overworld guards.

## [3.4.0] - 2026-12-10

Backwards-compatible host/plugin negotiation and dev-reload release. Existing v3.3.0 plugins compile and load unchanged; every new field defaults.

### Added

- `ApiVersion` with `CURRENT_API_VERSION = { major: 3, minor: 4 }` and `is_compatible_with` (same major, required minor not newer than the host). Unversioned plugins keep loading.
- `PluginMeta::threading` (declared host-scheduling metadata: `ThreadingMode::Serialized` by default, `Concurrent` opt-in, queried through `PluginManager::threading_mode`) plus `with_threading` and `with_api_version` builders; `PluginMeta::new` still takes just name and version. The in-memory `TestFoliaScheduler` remains single-threaded and never spawns OS threads; honouring the preference is up to the host.
- Incompatible `PluginMeta::api_version` requirements are isolated as `PluginState::Failed` during `enable_all` and `enable_plugin` instead of enabling the plugin.
- `Plugin::save_state` / `Plugin::restore_state` default hooks and `PluginManager::reload_plugin`, which snapshots, disables, re-enables, and restores under panic isolation.
- `CustomPluginEvent` (private fields with `channel()`, `source_plugin()`, and `payload()` getters) and `PluginContext::emit_custom_event`. Its constructor is `pub(crate)`, so only the context can mint one and `source_plugin` is unforgeable.
- `deny.toml` allow-list for dependency licenses.

### Validation

- New tests cover API compatibility rejection, threading defaults/builders and `threading_mode` reporting, reload save/restore ordering, restore panic containment, and custom-event source stamping, plus a `compile_fail` doctest for forged `CustomPluginEvent` construction.

## [3.3.0] - 2026-12-10

The owner-bound security release. Registry entries, scheduler tasks, and teardown are now tied to the plugin that created them, and hostile or buggy plugins are contained instead of trusted.

### Security

- Added unforgeable owner tokens: `EventOwner`, `ServiceOwner`, `FoliaOwner`, `CommandOwner`. Constructors are `pub(crate)`; only `PluginContext` mints them, so plugins cannot act under another plugin's identity. Forged-token attempts are covered by `compile_fail` doctests.
- Owner-bound event subscription, service registration, command registration, and Folia scheduling. There is no plugin-facing way to remove, replace, or unregister another plugin's entries.
- Host-only cleanup surfaces: `EventBus::unsubscribe_plugin`, `ServiceRegistry::unregister_plugin`, `CommandDispatcher::unregister_plugin`, `FoliaHost::cancel_plugin`.
- Commands are owner-checked across primaries and aliases; a primary name now takes precedence over another plugin's alias (`reclaim_alias`), closing alias-squatting.
- Exposed `plugin_name()` on every owner token so the host and logs can attribute ownership without guessing.
- Capped handle submissions and owner-checked unsubscribe on the Folia scheduler handle.

### Reliability

- Panic isolation across the whole lifecycle: `on_load`, `on_enable`, and `on_disable` run under `catch_unwind`; panic payloads become `SdkError::PluginError` and the plugin is quarantined as `PluginState::Failed`.
- Panic isolation in event dispatch and in every Folia scheduler callback — global, region, entity, async, repeating, and retired-entity tasks — so one plugin cannot abort a tick.
- RAII-style `cleanup_plugin` on disable, enable failure, and panic: events, services, scheduler tasks, Folia tasks, and commands are all released.
- Per-plugin backpressure: `MAX_PENDING_TASKS = 128` bounds queued submissions, scheduled tick tasks, and retired-entity tasks per plugin.
- `LoadPlan` topological dependency resolution with transitive failure isolation, cycle detection, and partial-enable rollback. `enable_all` enables everything that can succeed and returns the enabled set.
- `disable_all` disables in reverse enable order, reporting the first error without leaking registrations.

### Validation

- 32/32 adversarial pentest containment cases pass, covering forged ownership, cross-plugin teardown, panic in each callback class, queue exhaustion, alias squatting, dependency cycles, and reentrant dispatch.
- 298 unit, integration, and doctests pass across the crate and `tests/`; no ignored tests.

## [3.2.0] - 2026-12-10

### Changed (breaking)

- Replaced borrowed world/entity/block-entity access with scoped, non-reentrant callbacks: `with_world`, and scoped entity and block-entity mutation through the world view. Nested access is a compile error, and the authoritative view stays on the server.
- `ServerContext::with_world` and `Server::with_world` return `false` without invoking the callback when the world is unknown.
- Migration notes are attached to `ServerContext` as `compile_fail` doctests.

### Fixed

- Entity ids are allocated server-wide and renumbered on world attach, so ids stay unique across worlds.
- Retired entities are shared with the host and pruned during scheduling.

## [3.1.0] - 2026-12-09

### Added

- `PluginContext` seam with owner checks, config, logger, per-plugin data directory, and service/command/event registration.
- `CommandSpec`, Brigadier-style `ArgumentType`/`ParsedArgs`, context-aware command handlers, dynamic tab completion, and permission gating.
- `FoliaSchedulerHandle` with async-to-region hops, global/region/entity/async schedulers, and cancellable task handles.
- Live mutable entity access and entity removal on `World`.
- Infallible vanilla `MaterialId` and `NamespacedKey` ergonomics helpers.
- Offline player access, permission providers, and `PluginManager` cleanup on failure.

### Changed

- Renamed and tightened the prelude; Folia scheduler traits and `DynScheduler` are intentionally omitted there to avoid method ambiguity.

### Fixed

- Folia task identity, cancellation, scheduler tick accounting, and entity retirement.
- Global entity ids, plugin-owned Folia submissions, and bounded plugin state.
- Typed argument dispatch and command-hijack rejection.
- Closed a command-registration bypass and restricted command unregistration to the owning plugin.

## [3.0.0] - 2026-12-09

### Added

- `ServerContext` as the strict, object-safe plugin-facing server surface.
- Deep `World`, `Player`, `Entity`, `InventoryView`, and `DataComponents` models.
- Snapshot `EventBus` with priorities and cancellable dispatch.
- Folia scheduler and `PluginContext` seam.
- `MAX_DISPATCH_DEPTH` guard with RAII `DispatchGuard`.
- Paper-parity layer-2 oracle tests.

### Fixed

- Linear-time JSON string parsing in component JSON.
- Checked arithmetic in Folia `advance_async`.
- `max_stack_size` serde behavior and Folia cleanup issues from the v3.0.0 hostile review.

## Earlier milestones

- `2.x` — Paper-parity core: components, inventories, items, PDC, scoreboard, recipes, config, permissions, and mock server/world/player models used by the test suite.
- Command and event scaffolding, text formatting helpers, and the initial service registry.

[3.9.0]: https://github.com/darkliro/sunrise-plugin-sdk/compare/v3.8.0...v3.9.0
[3.3.0]: https://github.com/darkliro/sunrise-plugin-sdk/compare/v3.2.0...v3.3.0
[3.2.0]: https://github.com/darkliro/sunrise-plugin-sdk/compare/v3.1.0...v3.2.0
[3.1.0]: https://github.com/darkliro/sunrise-plugin-sdk/compare/v3.0.0...v3.1.0
[3.0.0]: https://github.com/darkliro/sunrise-plugin-sdk/releases/tag/v3.0.0
