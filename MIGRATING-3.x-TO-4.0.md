# Migrating a plugin from 3.x to 5.0

> Upgrading from 5.x to 6.0? See [MIGRATING-5.x-TO-6.0.md](MIGRATING-5.x-TO-6.0.md).

For a plugin that already depends on `sunrise-plugin-sdk` and must build against **5.0.0**. Only
the changes that stop it compiling or loading are here. The four 4.0.0 breaks have no shims, 4.1.0
adds two behaviour changes on top, and 5.0.0 makes the 4.x surface non-negotiable: a 5.0 host
rejects every 4.x plugin. Target: package version `5.0.0`,
`CURRENT_API_VERSION = { major: 5, minor: 0 }`.

If you are already on 4.x, skip to [What 5.0.0 changes](#what-500-changes). If you are on 3.x, work
sections 1-4, then the 4.1.0 and 5.0.0 sections in order.

## 1. Dispatch is fail-closed: `dispatch_event` needs `Cancellable`

`dispatch_event` and `dispatch_sub_event` now accept only events that implement `Cancellable`. A
panicking handler cancels the event at the first fault, stops the remaining handlers, and returns
`SdkError::PluginError` naming the plugin and subscription. Notification events that cannot be
cancelled use the explicitly named `dispatch_event_observe` / `dispatch_sub_event_observe`, which
contain each panic and continue with the rest.

Before (3.x) — any `E: 'static` was accepted:

```rust
struct ShopPurchase {
    item: String,
}

fn publish(ctx: &mut dyn ServerContext, purchase: &mut ShopPurchase) -> SdkResult<()> {
    dispatch_event(ctx, purchase)
}
```

After (4.x) — cancellation is part of the type:

```rust
struct ShopPurchase {
    item: String,
    cancelled: bool,
}

impl Cancellable for ShopPurchase {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

fn publish(ctx: &mut dyn ServerContext, purchase: &mut ShopPurchase) -> SdkResult<()> {
    dispatch_event(ctx, purchase) // deny path: the first fault cancels
}

struct ShopNotice {
    text: String, // notification only, no cancellation semantics
}

fn announce(ctx: &mut dyn ServerContext, notice: &mut ShopNotice) -> SdkResult<()> {
    dispatch_event_observe(ctx, notice) // observe path: panics are contained
}
```

`PluginContext` exposes the same split as `ctx.dispatch(...)` and `ctx.dispatch_observe(...)`.
Routing a mutation through the observe path compiles, but gives up cancel-on-fault for that call.

## 2. Containers are only reachable through `ContainerWorld`

`World::with_container` is gone. Container access is its own capability, handed out by
`ServerContext::with_container_world` as a `&mut dyn ContainerWorld`. A host that cannot reach
containers returns `false` without running the closure.

Before (3.x) — container access hung off the world view:

```rust
ctx.server().with_world(&world_id, &mut |world| {
    world.with_container(pos, &mut |inventory| {
        inventory.add_item(stack.clone(), 64);
    });
});
```

After (4.x) — request the container capability separately:

```rust
let had_world = ctx.server().with_container_world(&world_id, &mut |containers| {
    containers.with_container(pos, &mut |inventory| {
        inventory.add_item(stack.clone(), 64);
    })
});
if !had_world {
    ctx.logger()
        .warn(ctx.plugin_name(), "this host has no container support");
}
```

`ContainerWorld` is in the prelude. If you also write a host, implement the trait on the world
type and override `with_container_world`; the default reports no support.

## 3. Every public enum is `#[non_exhaustive]`

This includes `SdkError`, `PluginState`, event results, interaction kinds, and every other public
enum. A downstream `match` needs a wildcard arm, because a later 4.x minor may add a variant.

Before (3.x) — an exhaustive match:

```rust
match login.result {
    LoginResult::Allowed => allow(player),
    LoginResult::KickFull => kick(player, "server full"),
    LoginResult::KickBanned => kick(player, "banned"),
    LoginResult::KickWhitelist => kick(player, "not whitelisted"),
    LoginResult::KickOther => kick(player, "refused"),
}
```

After (4.x) — the wildcard covers variants added later:

```rust
match login.result {
    LoginResult::Allowed => allow(player),
    LoginResult::KickFull => kick(player, "server full"),
    LoginResult::KickBanned => kick(player, "banned"),
    LoginResult::KickWhitelist => kick(player, "not whitelisted"),
    other => kick(player, &format!("refused: {other:?}")),
}
```

`KickOther` is covered by the wildcard here; name it explicitly if you want its old text and still
keep a final `_` arm.

## 4. Plugins and callbacks are `Send + Sync`

`Plugin` was `Send`; it is now `Send + Sync`. So are `PluginBootstrap`, `LifecycleHandler`, the
`Scheduler`/`DynScheduler` task callbacks, and the Folia task aliases (`OnceTask`,
`RepeatingTask`, `AsyncOnceTask`, `AsyncRepeatingTask`) plus `LevelTask`. The host is shared across
threads, so a plugin or callback holding `!Sync` state no longer compiles.

Before (3.x) — `RefCell<T>` is `Send`, so a single-threaded mutable field was fine:

```rust
struct CounterPlugin {
    meta: PluginMeta,
    hits: RefCell<u64>,
}

impl Plugin for CounterPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }
}
```

After (4.x) — shared state must also be `Sync`:

```rust
struct CounterPlugin {
    meta: PluginMeta,
    hits: Mutex<u64>,
}

impl Plugin for CounterPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }
}
```

Keep `Cell`/`RefCell` for locals that never cross a callback boundary; move shared state to
`Mutex` or `RwLock`, or to `thread_local!` if it really is per-thread. The same rule applies to
closures handed to `subscribe`, the schedulers, or `folia_handle`. `Rc` was already rejected by
the 3.8 `Send` bound; coming from an older 3.x, port it to `Arc` at the same time.

## What 4.1.0 changes

### An unversioned plugin is refused

Before 4.1, `api_version: None` skipped negotiation and loaded. It is now refused through the same
compatibility check: enabling ends in `PluginState::Failed`, with a message naming your plugin and
the fix. Every plugin must declare what it was built against.

Before (4.0 and earlier) — `PluginMeta::new` leaves `api_version` as `None`:

```rust
fn meta(&self) -> &PluginMeta {
    &self.meta
}
```

After (4.1) — one line on the metadata builder:

```rust
fn new() -> Self {
    Self {
        meta: PluginMeta::new("shop", env!("CARGO_PKG_VERSION"))
            .with_api_version(ApiVersion::new(4, 1)),
    }
}
```

That was the 4.1 rule: a plugin declaring `ApiVersion::new(4, 0)` was still accepted on a 4.1 host,
because negotiation requires the same major and a minor no newer than the host's. **5.0 supersedes
it** — a 5.0 host accepts only the 5.x major, so the declaration you ship is
`ApiVersion::new(5, 0)` (see [What 5.0.0 changes](#what-500-changes)).

### `PluginContext::config()` is namespaced per plugin

The config store used to be one shared map for every plugin, so two plugins that both opened
`config.txt` overwrote each other. `ctx.config()` now resolves under the plugin's own
`plugins/<name>/` root, the same root as `ctx.data_dir()`.

```rust
// 4.1: reads plugins/<name>/config.txt, not the host-wide file
let raw = ctx.config().load_raw("config.txt")?;
```

The call did not change; its target did. If you relied on the shared location, move the file under
`plugins/<name>/`, or use the escape hatch below.

For a legitimately shared read, `ctx.host_config()` reaches the host-wide store that every plugin
shares. Restrict it to files several plugins are meant to co-own; a plugin's own state belongs in
`ctx.config()` or `ctx.data_dir()`.

```rust
// Deliberately host-wide: not namespaced to your plugin.
let shared = ctx.host_config();
```

The store is still raw text (`load_raw`/`save_raw`); the SDK ships no typed config helper. Parse
it with your own serde type, for example `toml::from_str::<MyConfig>(&raw)`.

## What 5.0.0 changes

### Flag day: a 5.0 host rejects 4.x

`CURRENT_API_VERSION` is `{ major: 5, minor: 0 }`. Negotiation still requires the same major and a
minor no newer than the host's, so a 5.0 host accepts a `5.x` plugin and **rejects every `4.x`
plugin**. A 4.1 plugin that loaded on a 4.x host now fails to enable until it declares the new
major. That plugin is quarantined as `PluginState::Failed`; independent 5.x plugins still enable,
but the 4.x plugin does not load.

This is a coordinated flag day, not a rolling upgrade. There is no shim and no host that accepts
both majors. In the same change:

- re-pin the dependency to `v5.0.0`; and
- re-declare `ApiVersion::new(5, 0)` in `PluginMeta`.

Every plugin in a host's set moves together, including third-party plugins. A plugin that keeps
`ApiVersion::new(4, 1)` is refused at enable time with the usual
`PluginState::Failed(reason)` path naming the plugin and the expected API.

```rust
// 5.0: the pin and the declaration move together.
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v5.0.0" }
```

```rust
fn new() -> Self {
    Self {
        meta: PluginMeta::new("shop", env!("CARGO_PKG_VERSION"))
            .with_api_version(ApiVersion::new(5, 0)),
    }
}
```

### Scheduler entry points take an ownership token

Before 5.0, `ctx.server().scheduler_mut()` handed a plugin the public scheduler surface, where the
plugin name was caller-supplied:

```rust
// Before (4.x): a plugin could name any victim.
ctx.server().scheduler_mut().cancel_plugin("victim");
```

That call withdrew every queued task the victim owned. `schedule("victim", ...)` was worse: it
booked work under the victim's name, so disabling the victim withdrew the attacker's tasks and
disabling the attacker left them running. In 5.0, `schedule` and `cancel` take a
`SchedulerOwner` minted by `PluginContext`, bound to the context's own plugin name:

```rust
// After (5.0): the owner carries your name; there is no name argument to spoof.
let owner = ctx.scheduler_owner();
ctx.server()
    .scheduler_mut()
    .schedule(owner, TaskSchedule::Immediate, Box::new(|_| {}))?;
ctx.server().scheduler_mut().cancel(owner, task_id)?;
```

`SchedulerOwner::new` is `pub(crate)`, so a plugin cannot construct one (a `compile_fail` doctest
pins it). `cancel_plugin` is gone from the plugin surface: bulk cleanup belongs to the host, through
`PluginHost::cancel_plugin_tasks`, which is the path rollback and disable already use. A callback's
`TaskHandle::cancel` only reaches tasks of its own plugin. If you only ever scheduled your own work,
the change is mechanical: pass `ctx.scheduler_owner()` where the name used to go.

### Config paths are validated by the scoped view

The 4.1 scoped `config()` default is now contractual — the major bump makes every plugin declare it.
The scoped view also enforces the boundary itself: `ScopedConfigStore` rejects parent-directory
(`..`) and absolute paths with `SdkError::ConfigError` before it prefixes `plugins/<name>/`, and the
`ConfigStore` trait documents that paths are relative to the store root. SDK isolation no longer
depends on a third-party host implementing `root.join(path)` safely.

- Use paths relative to your plugin root: `config.toml`, not `plugins/<name>/config.toml` (that is
  double-prefixed) and never `../other/config.toml` or `/etc/...`.
- `ctx.host_config()` remains the explicit host-wide escape hatch. It is not namespaced, so keep
  those reads deliberate and few; a plugin's own state belongs in `ctx.config()` or
  `ctx.data_dir()`.

### Audit every config read path into one namespace

The 4.1 namespace split was not hypothetical. CoreProtect's `on_enable` read `ctx.config()`
(`plugins/sunrise-coreprotect/config.toml`) while its `/co reload` command passed
`server.config()` (the host-root `config.toml`). The two paths looked alike and meant different
files, so a reload read a different document than enable and silently fell back to defaults. It was
fixed in `sunrise-coreprotect` commit `a5c81f7` by reading the reload through
`ScopedConfigStore::new(server.config(), PLUGIN_NAME)`, with a regression test that writes through
the scoped view and asserts the host root stays empty.

Check every config read path in your plugin lands in the same namespace:

- `ctx.config()` and `ctx.data_dir()` are plugin-scoped.
- A command handler, event handler, or helper that receives `&mut dyn ServerContext` has no `ctx`.
  If it calls `server.config()` directly it reads the host root, not your plugin; build a scoped
  view there (`ScopedConfigStore::new(server.config(), PLUGIN_NAME)`) or thread the plugin's config
  value through, rather than mixing the two stores.
- A reload, reload-from-disk, or admin command must read the same namespace enable wrote to.

If one code path reads `ctx.config()` and another reads `server.config()` for the same file name,
they are not the same file. That is the bug the CoreProtect fix closed.

### Plugin names are validated

`PluginManager::register` rejects a name that is empty, contains a NUL byte, or contains `/`, `\`,
or `..`. The plugin name is also the `plugins/<name>/` directory component, so those characters
could reach outside the namespace. Use a plain kebab-case name such as `sunrise-shop`; no known
plugin needs a change.

### The `Event` trait is gone

`Event` was an empty marker with no methods, and dispatch was already bounded by `'static`. Delete
the impl and replace any bound:

```rust
// Before (4.x)
impl Event for ShopPurchase {}

fn publish<E: Event>(event: &mut E) { /* .. */ }
```

```rust
// After (5.0)
fn publish<E: 'static>(event: &mut E) { /* .. */ }
```

Remove `Event` from any explicit import list. A plugin that never named the trait needs no change;
there is no runtime behaviour difference.

## How a plugin is installed and loaded

There is no plugin jar. A plugin is a Rust crate compiled into the server binary: the host links
it as a normal dependency, registers an instance, and a restart is the only way to change it.

Add the crate to the host crate's manifest, then register one instance during the host's
plugin-registration pass:

```toml
# host crate, e.g. crates/sunrise-gameplay/Cargo.toml
[dependencies]
sunrise-shop = { path = "../../../sunrise-shop" }
```

```rust
pub fn register_builtin_plugins(&mut self) -> SdkResult<usize> {
    self.host
        .plugins_mut()
        .register(Box::new(sunrise_shop::ShopPlugin::new()))?;
    Ok(1)
}
```

On boot, `PluginManager::enable_all` topologically orders `depends()`, calls `on_load`, then
`on_enable` with a fresh `PluginContext`. A failed hook is rolled back and leaves the plugin
`PluginState::Failed`; independent plugins still load. Create `plugins/<name>/` yourself on first
enable (`fs::create_dir_all(ctx.data_dir())`), then keep config and state there.

There is no droppable artifact, no classloader, and no hot-swap: replacing a plugin means
rebuilding the server and restarting it. `save_state`/`restore_state` feed the host's development
reload path, not a binary swap on a running process.

## Check you are done

- The dependency pins `v5.0.0` and `CURRENT_API_VERSION` is `{ major: 5, minor: 0 }` in the SDK
  you build against.
- Your `PluginMeta` declares `ApiVersion::new(5, 0)`; no plugin is left with `api_version: None`
  or a `4.x` declaration, because a 5.0 host rejects it.
- Scheduler `schedule`/`cancel` calls pass `ctx.scheduler_owner()`; no
  caller-supplied plugin name is left.
- Plugin names are kebab-case identifiers with no `/`, `\`, `..`, NUL, or empty name.
- No `RefCell`, `Cell`, or `Rc` in plugin state; shared mutable state is `Arc<Mutex<_>>` or a
  thread-local.
- Every `match` on a public enum has a wildcard arm.
- Mutation events implement `Cancellable` and use `dispatch_event`/`dispatch_sub_event`;
  notification events use the `_observe` variants.
- Containers are reached through `with_container_world`, and the returned `bool` is checked.
- Every config read path lands in the same namespace: relative to `plugins/<name>/` through
  `ctx.config()`, or deliberately read through `ctx.host_config()`. No `..` or absolute paths.
- No `impl Event` block and no `E: Event` bound; `Event` is not imported.
