# sunrise-plugin-sdk

Shared core types, traits, text formatting, and service registry for Sunrise Minecraft server plugins.

`sunrise-plugin-sdk` is the plugin-facing surface of [Sunrise](https://github.com/sunrise-org/sunrise), a Paper/Folia-style Minecraft server written in Rust. It defines the contracts plugins compile against — lifecycle, events, commands, world/player access, scheduling, services, persistence, and feedback — while the server host owns the runtime. The crate has no required dependencies, denies `unwrap`/`expect`, and ships a reference host (`LiveServerHost`) that implements the same seams the real server uses.

- **Version:** 8.1.2
- **Toolchain:** edition 2024, `rust-version = "1.88"` (MSRV)
- **License:** MIT
- **Default features:** none
- **Optional feature:** `serde` (derives `Serialize`/`Deserialize` on wire-adjacent types)
- **API stability:** the `8.0` API is frozen; evolution within `8.x` is additive only (no breaking changes until a coordinated major flag day).
- **Vanilla scope:** vanilla upstream Sunrise ticks one thread per level, so the `FoliaScheduler` is optional and returns `None` there; Folia region/entity scheduling applies only on hosts that provide it.

Upgrading a plugin written against 3.x or 4.x? Work through [MIGRATING-3.x-TO-4.0.md](MIGRATING-3.x-TO-4.0.md): the four 4.0 API breaks, the now-required `api_version`, the per-plugin config move, and the 5.0 flag day. Upgrading from 5.x? See [MIGRATING-5.x-TO-6.0.md](MIGRATING-5.x-TO-6.0.md). Upgrading from 6.x? See [MIGRATING-6.x-TO-7.0.md](MIGRATING-6.x-TO-7.0.md) for the 7.0 breaks. Upgrading from 7.x? See [MIGRATING-7.x-TO-8.0.md](MIGRATING-7.x-TO-8.0.md) for the 8.0 breaks.

**8.0 is a coordinated flag day.** An 8.0 host rejects every 7.x plugin, so upgrading the SDK is not a rolling change: every plugin, including third-party plugins, must re-pin to `v8.0.0` and re-declare `ApiVersion::new(8, 0)` in the same move.

Release claim for 8.0: "holograms/TextDisplay, typed particles and sounds, and bounded NBT custom entities join the owner-bound capability surface, generation-checked like every capability before them."

**8.0.0 Release Gate & Scope.** Corpus coverage and consumer migration measurements live in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) and are updated separately from this README.

## Design philosophy

**Zero production `unsafe`.** The crate contains zero production `unsafe`; the only `unsafe` is the test-only `CountingAllocator` in `src/nbt.rs`.

**Zero-dependency core.** The only optional dependency is `serde`. Everything else — component text, Brigadier-like command arguments, inventories, PDC, scheduler queues, the mock server — lives in this crate, so a plugin can be built and tested without dragging in a server build.

**Panics are not an error channel.** `#![deny(clippy::unwrap_used, clippy::expect_used)]` is applied crate-wide, and the runtime treats a plugin panic as a contained fault rather than a process abort. `dispatch_event` and `dispatch_sub_event` are fail-closed: a panicking handler cancels the event and returns `SdkError::PluginError`. Notification-only events use the explicitly named `dispatch_event_observe`/`dispatch_sub_event_observe`, and Folia callbacks contain a panicking handler and keep going. Lifecycle-hook faults also become `PluginError` and quarantine the plugin as `PluginState::Failed`; reload `save_state`/`restore_state` faults become `PluginError` (see [Panic isolation](#panic-isolation)). Containment needs a `panic = "unwind"` build; the crate refuses to compile under `panic = "abort"`.

**Paper/Folia ergonomics with Rust safety.** The API mirrors the shape Bukkit/Paper developers expect (`Plugin` lifecycle, `EventPriority`, cancellable events, `CommandSpec`, `Component`, world/player scoping, region and entity schedulers) but replaces shared mutable global state with scoped, non-reentrant access (`with_world`, `with_player`) and unforgeable ownership tokens.

**Host owns the runtime.** Plugins only ever receive a `PluginContext`, which is a narrow, owner-bound view over `&mut dyn ServerContext`. Registry mutation, command removal, and cross-plugin cleanup are host-only traits. That makes the security boundary a type-level one, not a convention.

**One seam, many hosts.** `PluginHost: ServerContext + CommandHost + FoliaHost` is the integration point. The in-crate `LiveServerHost` is a complete reference implementation. To run SDK 8.0 plugins on vanilla upstream Sunrise, `sunrise-sdk-bridge` implements the same traits as a `side = "server"` native mod on `sunrise-mod-api`. This is a compile-time registration bridge, not dynamic drop-in loading.

## Quick start

Add the crate:

```toml
[dependencies]
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v8.1.2" }
# or, with optional serde support:
# sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v8.1.2", features = ["serde"] }
```

Implement `Plugin`. Only `meta` is required; `on_load`, `on_enable`, and `on_disable` default to `Ok(())`. `meta` must declare an `api_version` — a plugin that leaves it `None` is refused at enable time — and an 8.0 host accepts only the `8.x` major (minor no newer than its own): it **rejects every 7.x plugin**, so the ecosystem re-declares `ApiVersion::new(8, 0)` together.

```rust
use std::sync::Arc;

use sunrise_plugin_sdk::prelude::*;

struct WelcomePlugin {
    meta: PluginMeta,
}

impl WelcomePlugin {
    fn new() -> Self {
        let mut meta = PluginMeta::new("welcome", "1.0.0")
            .with_api_version(ApiVersion::new(8, 0));
        meta.authors.push("you".to_owned());
        Self { meta }
    }
}

impl Plugin for WelcomePlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_load(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        ctx.logger().info(ctx.plugin_name(), "loaded welcome plugin");
        Ok(())
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        // Event subscriptions, services, commands, and Folia handles are all owner-bound
        // to "welcome" by the context that mints them.
        ctx.subscribe::<PlayerJoinEvent>(EventPriority::Normal, |event, server| {
            server.with_player(event.player, &mut |player| {
                player.send_component(&Component::text("Welcome to Sunrise!"));
            });
        });

        ctx.register_service(Arc::new(Greeter))?;

        ctx.register_command(
            CommandSpec::new("welcome")
                .description("Print a greeting")
                .permission("welcome.use"),
            Box::new(|_ctx, _server, sink| {
                sink.send_message("Hello from the welcome plugin!");
                CommandResult::Ok(None)
            }),
        )?;

        // Queued tasks belong to this plugin and are withdrawn when it is disabled.
        let folia = ctx.folia_handle();
        folia.submit(
            FoliaTaskTarget::Global,
            Box::new(|server| {
                server.broadcast(&Component::text("Server is waking up."));
            }),
        )?;

        Ok(())
    }

    fn on_disable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        ctx.logger().info(ctx.plugin_name(), "disabled");
        Ok(())
    }
}

struct Greeter;

fn main() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let mut manager = PluginManager::new();
    manager.register(Box::new(WelcomePlugin::new()))?;
    manager.enable_all(&mut host)?;
    manager.disable_all(&mut host)?;
    Ok(())
}
```

## How a plugin is installed and distributed

Sunrise plugins are compiled into the host. A plugin is a Rust crate the server depends on; the host's build produces one server binary that contains the plugin, and the host registers each compiled plugin type with `PluginManager` before `enable_all` (the Sunrise host does this from its built-in plugin list at boot). There is no dynamic library to drop into a plugin folder and no runtime plugin loader:

- **No drop-in install.** A plugin that is not compiled into the host binary and registered there is never loaded. Copying a `.so`, `.dll`, `.dylib`, or a config file next to the server does nothing.
- **Install and update mean rebuilding the host.** Adding, upgrading, or removing a plugin changes the host's `Cargo.toml`, followed by a host rebuild and redeploy. The `v8.1.2` tag is a build-time dependency, not an artifact a server loads at runtime.
- **Data and config outlive the binary.** `plugins/<name>/` (data directory) and the per-plugin config store under it survive a rebuild, so a plugin upgrade keeps its state.

## Scaffold a new plugin

`templates/new-sunrise-plugin` is a complete plugin, not a stub: it declares `ApiVersion::new(8, 0)`, reads a greeting from its config store, writes and removes a data-directory marker, registers one command with a required argument, and subscribes to `PlayerJoinEvent`. Render it instead of copying it by hand:

```sh
./tools/scaffold.sh my-plugin              # creates ./my-plugin
./tools/scaffold.sh my-plugin --dir ../my-plugin --sdk-path /path/to/sunrise-plugin-sdk
```

The scaffold substitutes the plugin name, the command label (`my_plugin`), and the SDK path dependency. The rendered crate is standalone — it carries an empty `[workspace]` table, so it is never absorbed into the SDK package or another enclosing Cargo project — and it builds and tests without a server build:

```sh
cd my-plugin
cargo test
```

Those tests drive a real enable/disable cycle through `LiveServerHost`, so the template stays a compile-and-behaviour check of the plugin API. Its dependency is a path, so the template is buildable only after rendering; scaffold from a checkout of this repository.

`PluginContext` is the only view a plugin gets. Useful members:

| Member | Purpose |
| --- | --- |
| `plugin_name()` | Name fixed when the manager created the context. |
| `server()` | Narrow `&mut dyn ServerContext` (scoped world/player access, feedback, permissions, config, logger, schedulers, event bus). |
| `config()`, `logger()`, `data_dir()` | Per-plugin config store namespaced under `plugins/<name>/`, per-plugin logger, and the same `plugins/<name>` data directory. |
| `subscribe::<E>(...)` / `subscribe_cancellable::<E>(...)` | Owner-bound event subscription with priority. |
| `register_service(Arc<T>)` | Publish a typed service other plugins can resolve. |
| `register_command(spec, handler)` / `register_command_with_completer(...)` | Owner-bound command registration. |
| `folia_handle()` | `FoliaSchedulerHandle` whose pending submissions are withdrawn on disable. |
| `folia_owner()` / `scheduler_owner()` / `event_owner()` / `service_owner()` | Unforgeable owner tokens, minted only by the context; `FoliaOwner` and `SchedulerOwner` are owned and generation-tagged. |
| `batch_owner()` / `chunk_ticket_owner()` / `display_owner()` / `inventory_tx_owner()` / `network_owner()` | Owned, `Clone + Send + Sync + 'static` capability tokens, usable from command handlers and task callbacks. |
| `advancement_owner()` / `loot_owner()` / `enchantment_owner()` | 8.1 owned, generation-tagged capability tokens for the optional advancement, loot, and enchantment hosts. |
| `capabilities()` | Diagnostics-only list of optional capabilities probed through the typed accessors. |
| `dispatch(&mut event)` | Dispatch through the host event bus with depth limits. |

Because `PluginContext::new` is `pub(crate)`, a plugin cannot construct a context for another plugin's name; the compile-fail doctests in the source enforce it.

`config()` is scoped per plugin: the config store is rooted at `plugins/<name>/`, the same root as `data_dir()`, so two plugins that both read `config.txt` cannot collide. `PluginContext::host_config()` exposes the host-shared store for the rare legitimate cross-plugin or host-config read; the default path is the plugin's own namespace, never the shared one. The scoped view rejects `..` and absolute paths before it prefixes the namespace, so a plugin path cannot climb out of `plugins/<name>/` even when the underlying host store is a naive `root.join(path)`; paths are always relative to the plugin root, with no plugin-name prefix of your own.

## Architecture & Security contract

The owner-bound model introduced with the v3.3 security release is still the base contract: every registry entry, scheduler task, capability object, and cleanup path is tied to the plugin that created it, and hostile plugins are contained rather than trusted. Later releases add API surface (v3.4 through v8.0) without weakening those guarantees.

### Unforgeable owner tokens

`EventOwner`, `ServiceOwner`, `CommandOwner`, `SchedulerOwner`, `FoliaOwner`, `BatchOwner`, `ChunkTicketOwner`, `DisplayOwner`, `HologramOwner`, `EffectOwner`, `CustomEntityOwner`, `InventoryTxOwner`, and `NetworkOwner` are tokens with `pub(crate)` constructors and no prelude export. Only `PluginContext` mints them, always with the context's own plugin name and generation. Capability methods take `&Owner`, so:

- A plugin cannot subscribe, register, schedule, or reach a capability under another plugin's identity. Scheduler `schedule_without_server`, `cancel`, and `cancel_plugin` take a `SchedulerOwner`, so a plugin cannot cancel the tasks of another plugin by id or name, nor book tasks under a name it does not own.
- A plugin cannot remove, replace, or unregister another plugin's entries from the plugin surface; `EventBus::unsubscribe_plugin`, `ServiceRegistry::unregister_plugin`, `CommandDispatcher::unregister_plugin`, and `FoliaHost::cancel_plugin` are host-only.
- Tokens carry a generation. Disabling, reloading, or failing a plugin revokes every token generation minted for it, so stale tokens fail with `ScheduleError::OwnerRevoked` (or `TxError::OwnerRevoked`) and queued work from that generation drains without running.
- The forged-token attempts are compile errors, documented as `compile_fail` doctests next to each token type.

Plugin names are validated where a plugin is registered. A name that is empty, contains a NUL byte, or contains `/`, `\`, or `..` is rejected, because the name is also the `plugins/<name>/` directory component; use a plain kebab-case identifier such as `sunrise-shop`.

### Panic isolation

Every lifecycle hook (`on_load`, `on_enable`, `on_disable`) runs under `catch_unwind(AssertUnwindSafe(..))`. A panic becomes `SdkError::PluginError` carrying the panic payload, and the plugin is marked `PluginState::Failed` instead of unwinding into the server tick; its registrations are rolled back. `save_state` and `restore_state` during `reload_plugin` use the same guard and surface a fault as `PluginError`, though a reload fault leaves the already re-enabled plugin in place.

Event dispatch is fail-closed by construction:

- **Deny** — `dispatch_event` and `dispatch_sub_event` accept only `Cancellable` events. The first fault cancels the event, stops the remaining siblings, and returns `SdkError::PluginError` naming the plugin and subscription, so the host can reject the mutation. A panicking parent-phase handler in a sub-event skips `apply_parent` rather than copying a half-mutated parent.
- **Observe** — `dispatch_event_observe`, `dispatch_sub_event_observe`, and `dispatch_level_event` are for notification-only events. They catch each panicking handler, report it through the panic-free fault reporter (redacted payload, fault counter, optional hook, stderr fallback), and continue with the remaining siblings. They return `Ok(())`.

Every Folia scheduler callback (global, region, entity, async, repeating, and retired-entity tasks) contains its own panic, so one broken plugin cannot abort a tick or poison another plugin's task. Containment requires a `panic = "unwind"` build: under `panic = "abort"` no guard can run, so the crate fails to compile instead of silently dropping the guarantee.

Teardown is RAII-style through `cleanup_plugin`, which runs on disable, on enable failure, and on panic: unsubscribe the plugin's events, drop its services, cancel its scheduler and Folia tasks, and unregister its commands. A partially registered plugin is never left behind.

**Containment covers panics, not hangs.** There is no watchdog and no preemptive timeout: a handler that blocks — sleeping, blocking I/O, waiting on a lock another thread holds, or looping forever — freezes the tick thread that called it, exactly as a blocking plugin freezes the Bukkit main thread. No guard in this crate can interrupt a running handler, and a frozen tick thread stops the whole server rather than one plugin. Keep per-tick work bounded, and move blocking work to the async Folia callbacks (`AsyncOnceTask`/`AsyncRepeatingTask`) instead of doing it inside an event handler or lifecycle hook.

**Toolchain bar.** The crate pins `rust-version = "1.88"` and `edition = "2024"` in `Cargo.toml`, so a host or plugin building against it needs Rust 1.88 or newer. Panic containment additionally needs a `panic = "unwind"` profile: under `panic = "abort"` no guard can run, so the crate refuses to compile rather than silently drop the guarantee.

### Per-plugin backpressure

`MAX_PENDING_TASKS = 128` bounds the pending work a single plugin may hold: queued `FoliaSchedulerHandle` submissions, scheduled tick tasks, and retired-entity tasks. Exceeding the limit returns an `InvalidArgument`-class error (`"plugin '<name>' reached the 128 pending task limit"`) instead of growing an unbounded queue. This prevents one plugin from exhausting memory or starving the scheduler with submissions.

### Load plan: topology, cycle isolation, rollback

`PluginManager` builds a `LoadPlan` before enabling anything:

- Hard dependencies (`depends`) participate in a topological sort; `soft_depends` influence ordering preference without blocking.
- Missing dependencies fail the dependent plugin only; the failure propagates transitively to its dependents while independent plugins still enable.
- Cycles are detected and reported as `SdkError::CycleDetected` with the offending names, isolated from acyclic plugins.
- A plugin that fails `on_load`/`on_enable` is rolled back (`cleanup_plugin`) and marked `Failed`; `enable_all` returns the list of plugins that actually enabled. `enable_plugin` applies the same rollback to a single plugin.
- `disable_all` disables in reverse enable order and reports the first error without leaking registrations.

### Command primary-over-alias anti-squatting

Command registration is owner-checked across both primary names and aliases:

- `ensure_available` rejects a new command whose primary name or alias is already owned by a different plugin, so a plugin cannot shadow another plugin's command by claiming its alias.
- If a primary name is registered while another plugin holds it only as an alias, `reclaim_alias` gives the primary precedence and removes the stale alias from the other command.
- Re-registering your own command replaces it cleanly, including old aliases; `unregister_plugin` removes only the calling plugin's primaries and the aliases that resolve to them.

### Host integration seam

`PluginHost: ServerContext + CommandHost + FoliaHost` is what `PluginManager` drives:

- `ServerContext` — object-safe, scoped server view handed to plugins, events, and tasks: `with_world`, `with_container_world`, `with_player`, `player_by_name`, `player_by_entity`, `is_primary_thread`, `tick_phase`, feedback, permissions, config, logger, scoreboard, recipes, admin lists, scheduler access, and and the required capability accessors `batch_host`, `chunk_world_host`, `custom_entity_host`, `display_host`, `effect_host`, `hologram_host`, `inventory_tx_host`, and `network_host`. The 8.1 optional accessors `advancement_host`, `loot_host`, and `enchantment_host` default to `None`.
- `CommandHost` — host-only `commands_mut()` for shutdown cleanup; deliberately not reachable from `ServerContext`.
- `FoliaHost` — host-only `cancel_plugin(name)` used by rollback and disable.

`with_container_world` is how a plugin reaches containers: `with_world` yields `&mut dyn World`, which cannot be upcast to a capability trait, so the `ContainerWorld` view is handed out on its own. Hosts that cannot reach containers keep the default and report `false`.

`Server` is the host-side superset used by backends. `LiveServerHost` (in `src/live_host.rs`) wires a `MockServer`, `PluginRuntime`, Folia test scheduler, commands, services, lifecycle, and recording feedback into a complete `PluginHost`, and is the template for embedding this crate in a host or bridge such as `sunrise-sdk-bridge`. `MockServer` intentionally does **not** implement `PluginHost`, so mocks cannot be used to bypass the host boundary.

**Logging is a host obligation.** `ServerContext::logger` returns `&dyn PluginLogger`, a trait with a single `log(level, plugin, message)` method, so a host routes plugin output wherever it wants (tracing, a file, the console). `LiveServerHost` answers with the in-memory `RecordingLogger` that `MockServer` owns: that default exists for tests and is not a production log sink, so an embedder that wants durable logs implements `PluginLogger` and returns it from its own `ServerContext`. A host that returns a logger which drops records silently gives plugins no feedback path.

### Player lookup: online and offline

`player_by_name` resolves a name to a `PlayerId`; `offline_player(id)` and `offline_player_by_name(name)` return a read-only `OfflinePlayer` view for the same players even when they are not online:

- **Resolution order.** `offline_player_by_name` checks players the host registered as offline first, then online players. Both answers are an `OfflinePlayer` view and `is_online()` distinguishes them, so callers do not need two lookup paths.
- **Matching.** Names compare ASCII case-insensitively (`"aLiCe"`, `"alice"`, and `"ALICE"` all match). An unknown name or id returns `None`, never an error or panic.
- **Known players only.** Lookup covers what the host currently knows: its online players plus offline entries registered with it (for example `MockServer::add_offline_player`, or an index a host loaded at boot). A name the host never registered returns `None`.
- **What the SDK provides, and what a host implements.** The SDK owns the lookup contract, not the storage. `offline_player` and `offline_player_by_name` search the offline players the host has registered (for example `MockServer::add_offline_player`) and then its online players, and return `None` for anything the host does not know. A **disk index that survives a restart is host work**: the host persists its own name-to-id map, reads it at boot, and registers each entry as an offline player — the two SDK methods then resolve those names for every plugin without any plugin-side cache. `LiveServerHost` keeps no such index, so under it (and in the template's tests) a name resolves only when the test registered it. The Sunrise host implements the disk side in its own data directory and loads it at boot, which is why `offline_player_by_name` there reaches players from earlier runs. The SDK ships no disk index, no file format, and no background writer.

### Thread safety

`EventBus` is `Send + Sync` and clones as a cheap handle over one shared subscription table (`Arc<Mutex<..>>`, atomic subscription ids). Dispatch snapshots the handler `Arc`s and releases the registry lock before invoking anything, so a handler may subscribe, unsubscribe, or dispatch re-entrantly. Dispatch depth is tracked per call chain in a thread-local, so two threads sharing one bus each get the full `MAX_DISPATCH_DEPTH` budget of 16; depth resets correctly after a contained panic on either dispatch path. `MockServer` is also `Send + Sync`, with its test scheduler queue mutex-guarded internally.

`LiveServerHost` is `Send + Sync` as of 4.0.0. `Plugin`, `PluginBootstrap`, `LifecycleHandler` and every scheduler callback (`Scheduler`, `DynScheduler`, the Folia `OnceTask`/`RepeatingTask`/`AsyncOnceTask`/`AsyncRepeatingTask` aliases, and `LevelTask`) now require `Sync` as well as `Send`, so the host composes out of thread-safe parts. A compile-time assertion in `src/live_host.rs` pins `LiveServerHost`, `PluginRuntime`, `MockServer` and `EventBus` to `Send + Sync`, and dropping `Sync` from any stored callback fails the build.

The host still mutates through `&mut` — the tick thread is the single writer — so `Sync` lets other threads share a `&LiveServerHost` (read host state, or clone the interior-mutability handles it exposes), not run the tick loop concurrently. Plugins that captured `Rc`, `RefCell` or `Cell` need `Arc`/`Mutex` instead; see [MIGRATING-3.x-TO-4.0.md](MIGRATING-3.x-TO-4.0.md).

## 8.1 capabilities

- **Optional advancement, loot, and enchantment.** `ServerContext` gains optional accessors
  `advancement_host()`, `loot_host()`, and `enchantment_host()`, each defaulting to `None` so
  existing 8.0 hosts and plugins stay source- and binary-compatible. `PluginContext` mints the
  matching `AdvancementOwner`, `LootOwner`, and `EnchantmentOwner` tokens. The reference
  `AdvancementEngine`, `LootEngine`, and `EnchantmentEngine` support registration, quotas, and
  teardown cleanup. `CURRENT_API_VERSION` remains `ApiVersion::new(8, 0)`; 8.1 is additive.
- **Hardening (8.1.1).** `LootEngine` DoS caps and `InvalidArgument` on unknown tables,
  `DisplayEngine::pending_removals` cap with per-plugin token buckets, unwind-safe
  `PluginManager::cleanup_plugin`, and the 8.0 starter template now declares
  `ApiVersion::new(8, 0)`.

## 8.0 capabilities

- **Holograms / TextDisplay.** `ServerContext::hologram_host()` returns the owner-bound `HologramHost`;
  `PluginContext::hologram_owner()` mints `HologramOwner`. `HologramHost` and the reference
  `HologramEngine` spawn, update, and remove TextDisplay holograms with transform, billboard,
  background, line-width, per-player visibility, `PacketBudget` throttling, and plugin/player/chunk
  cleanup.
- **Typed effects.** `ServerContext::effect_host()` exposes `EffectHost`; `PluginContext::effect_owner()`
  mints `EffectOwner`. `EffectHost` and `EffectEngine` emit budgeted particles and sounds per plugin
  and player, with tick-window throttling and plugin cleanup. `EffectPacket` is the host-facing output.
- **Custom entities.** `ServerContext::custom_entity_host()` exposes `CustomEntityHost`;
  `PluginContext::custom_entity_owner()` mints `CustomEntityOwner`. `CustomEntityHost` and
  `CustomEntityEngine` spawn, update, count, and remove NBT-backed custom entities within per-plugin
  and global quotas and `MAX_NBT_ENTITY_BYTES`, with `CustomEntityHandle` and plugin cleanup.
- **Capabilities and surface.** The three accessors are required on `ServerContext`, so hosts answer
  explicitly; `capabilities(&mut dyn ServerContext)` reports `hologram`, `effect`, and
  `custom_entity` when present. The prelude exports the host traits, engines, packet/snapshot types,
  and limits; the `HologramOwner`, `EffectOwner`, and `CustomEntityOwner` tokens stay module-scoped
  with `pub(crate)` constructors, minted only by `PluginContext`.

## 7.0 capabilities

- **Chunk world lifecycle, tickets, and pre-generation.** `ServerContext::chunk_world_host()`
  returns the owner-bound `ChunkWorldHost`; `PluginContext::chunk_ticket_owner()` mints its
  token. `create_world`/`load_world`/`unload_world`/`delete_world` return or address `WorldUuid`,
  chunk tickets are quota-bounded and owner-released, and `start_pregen` runs bounded,
  preemptible pre-generation steps through `ChunkWorldEngine`. `ChunkLoadEvent`,
  `ChunkUnloadEvent`, and `ChunkPopulateEvent` expose chunk lifecycle notifications.
- **Display.** `ServerContext::display_host()` exposes `DisplayHost` with `PacketBudget`,
  owner-bound sidebars, teams, and boss bars, `DisplayPacket` output, and the reference
  `DisplayEngine` for dirty-diff coalescing and per-plugin/player cleanup.
- **Inventory transactions.** `ServerContext::inventory_tx_host()` exposes `InventoryTxHost`:
  `InventoryTx::reserve`/`transfer`/`commit`/`abort` operate on `InventoryRef`/`InventorySlot`
  with total-order locking, double-chest canonicalization, stale-detection hooks, and panic-safe
  rollback in `InventoryTxEngine`; failures surface as `TxError`. `InventoryDragEvent` and
  `InventoryInteractEvent` join the cancellable inventory event surface.
- **Network.** `ServerContext::network_host()` exposes owner-bound plugin channel registration,
  raw plugin messages, and cross-server player transfers through `NetworkHost` and the
  `NetworkEngine` reference implementation.
- **Owned, generation-checked scheduling.** `SchedulerOwner`, `FoliaOwner`, and the new capability
  owners are owned, `Clone + Send + Sync + 'static` tokens; scheduling and Folia APIs take them by
  reference. Revocation on disable/reload rejects stale tokens with `ScheduleError::OwnerRevoked`.
  `TickBudget`/`TickBudgetTelemetry` bound per-plugin tick work, and schedule failures use
  `SdkError::Schedule(ScheduleError)`.
- **Typed configuration and entity/player helpers.** `ConfigStore` adds typed scalar getters,
  `set`, `add_default`, and `get_keys` over `ConfigValue` (implemented by `MemoryConfigStore`,
  `FileConfigStore`, and `ScopedConfigStore`). `Projectile::shooter`, `Attribute::from_key`,
  `Entity` metadata flags, `LivingEntity` attributes/potion effects, and `Player` hand/armor
  helpers round out the surface.
- **Bulk block mutation, NBT, and 6.0 surface.** The 6.0 `BatchHost`/`BatchOwner` batch engine,
  NBT/PDC conversion, `MaterialTable`, geometry, equipment traits, ray tracing, message
  delivery, damage payloads, and case-preserving `WorldId` remain available; `capabilities(&mut
  dyn ServerContext)` now also reports `chunk_world`, `display`, `inventory_tx`, and `network`.

## Feature flags

| Feature | Default | Effect |
| --- | --- | --- |
| `serde` | no | Derives `serde::Serialize`/`Deserialize` on event payloads, `PluginMeta`, `CommandSpec`/`ArgSpec`, Folia ids, and other wire-adjacent types. |

The core crate builds with no network-facing dependencies; enable `serde` only when a host or plugin needs to move these types across a boundary.

## Testing

```bash
cargo test
cargo test --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
cargo doc --no-deps
python3 tools/parity_check.py . --strict   # host-emission ledger drift gate
```

The suite covers unit tests in every module plus integration tests in `tests/`:

- `layer2_oracles.rs` — event priority, cancellation, dispatch depth, and Folia scheduling oracles.
- `live_runtime_e2e.rs` — full `LiveServerHost` lifecycle with real plugin structs.
- `sdk_v3_real_plugins_e2e.rs` — welcome, shop GUI, and protection plugins exercising items, inventories, and cancellable events.
- `sdk_v31_*.rs`, `sdk_v32_scoped_access_e2e.rs` — regression coverage for owner-bound commands, player scoping, async-to-region hops, and the v3.2 scoped world/entity API.
- `sdk_v35_world_lifecycle_e2e.rs` — create/unload/delete world guards on `LiveServerHost` and `MockServer`.
- `sdk_v36_coreprotect_seams_e2e.rs` — container access, entity persistent data, and block-entity data round-trips through `LiveServerHost`.
- `sdk_v37_listener_parity_e2e.rs` — CoreProtect listener-parity payloads and the plugin-message sink.
- `sdk_v38_foreign_host_e2e.rs` — the public host traits implemented from scratch, outside `LiveServerHost` and `MockServer`.
- `sdk_v6_public_surface_smoke.rs` — prelude and public-surface checks for the 6.0/7.0 contracts.
- `sdk_v7_public_surface_smoke.rs` — every new 7.0 public symbol: chunk world, display, inventory transactions, network, owned tokens, typed config, events, and `WorldUuid`.
- `sdk_v8_public_surface_smoke.rs` — the 8.0 public surface: hologram, effect, and custom-entity hosts, engines, owners, accessors, and capability probes.
- `paper_v2_e2e.rs` — Paper-parity behavior for the v2 surface.

Two opt-in suites sit outside the root package so they never enter the published dependency graph:

- `tests/loom` — an excluded package with an OS-thread stress suite and a `loom-test` model suite for `EventBus` subscription churn, snapshot integrity, and per-thread depth.
- `fuzz/` — `cargo fuzz` targets for command tokenization, Brigadier parsing, and namespaced keys, plus a dependency-free seeded property runner that malformed input never panics.

The 3.9 dispatch, fault, and host work is covered by unit tests in `src/command.rs`, `src/entity.rs`, `src/event.rs`, `src/level.rs`, `src/panic.rs`, `src/server.rs`, and `src/live_host.rs`: typed parsed arguments with the raw args preserved, shared bus clones across threads, thread-local depth budgets, per-thread reset after contained panics, allocation-free zero-listener dispatch, the 64-record fault ring and its overflow policy, level listener counts, notification-versus-deny fault semantics, entity-data provenance and the fail-closed default, and the `Send + Sync` contract of `LiveServerHost`.

The offline player lookup contract is covered by unit tests in `src/server.rs`: an offline registration resolved by name case-insensitively, the online fallback through the same handle, and `None` for unknown names and ids.

There are no `#[ignore]`d tests.

## Integrating with Sunrise

This repository is the standalone home of the SDK. Plugins are compiled and registered into the host at build time; there is no runtime loader.

For vanilla upstream Sunrise, `sunrise-sdk-bridge` is a `side = "server"` native mod on `sunrise-mod-api` that implements the host seam. It is the compile-time registration bridge for running SDK 8.0 plugins on vanilla upstream Sunrise — plugins are compiled and registered through the bridge at build time, **not** loaded dynamically as drop-in artifacts.

The intended integration path is:

1. Vendor or depend on this crate at the `v8.1.2` tag.
2. Implement `PluginHost` (and its `ServerContext`, `CommandHost`, `FoliaHost` supertraits) over the live server: world/player views, real schedulers, feedback, config, logger, and the required capability accessors. On vanilla Sunrise, `sunrise-sdk-bridge` provides this implementation.
3. Create `PluginContext` values through `LiveServerHost::plugin_context` or an equivalent host method, never for a plugin name the host did not register.
4. Drive ticks from the server loop (`tick_scheduler`); a host that never ticks leaves scheduled work silent.
5. Call `PluginManager::enable_all` at startup and `disable_all` at shutdown, and treat `PluginState::Failed` as quarantined — the manager has already rolled back its registrations.

The SDK and its hosts are developed in lockstep: changes land here first, are tagged, and then hosts and bridges bump their dependency. The `live_host` module is the reference adapter and the first place to look when the host seam changes. Because vanilla Sunrise ticks one thread per level, `FoliaScheduler` is optional there and resolves to `None`; plugins must not assume Folia region or entity scheduling is available.

## License

MIT — Copyright 2026 darkliro / Sunrise contributors. See [LICENSE](LICENSE).
