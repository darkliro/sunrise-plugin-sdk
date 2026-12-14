# Migrating a plugin from 3.x to 4.1

For a plugin that already depends on `sunrise-plugin-sdk` and must build against **4.1.0**. Only
the changes that stop it compiling or loading are here; the four 4.0.0 breaks have no shims, and
4.1.0 adds two behaviour changes on top. Target: package version `4.1.0`,
`CURRENT_API_VERSION = { major: 4, minor: 1 }`.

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

A plugin that declares `ApiVersion::new(4, 0)` is still accepted on a 4.1 host: negotiation
requires the same major and a minor no newer than the host's. Declare `4, 0` if you need nothing
new, `4, 1` when you depend on 4.1 behaviour.

### `PluginContext::config()` is namespaced per plugin

The config store used to be one shared map for every plugin, so two plugins that both opened
`config.txt` overwrote each other. `ctx.config()` now resolves under the plugin's own
`plugins/<name>/` root, the same root as `ctx.data_dir()`.

```rust
// 4.1: reads plugins/<name>/config.txt, not the host-wide file
let raw = ctx.config().load_raw("config.txt")?;
```

The call did not change; its target did. If you relied on the shared location, move the file under
`plugins/<name>/`, or use the host-wide escape hatch below.

For a legitimately shared read, use `ctx.server()`: it is the host-wide view, and its config
accessor stays shared across plugins. Restrict that to files several plugins are meant to co-own;
a plugin's own state belongs in `ctx.config()` or `ctx.data_dir()`.

```rust
// Deliberately host-wide: this view is not namespaced to your plugin.
let host_view = ctx.server();
```

The store is still raw text (`load_raw`/`save_raw`); the SDK ships no typed config helper. Parse
it with your own serde type, for example `toml::from_str::<MyConfig>(&raw)`.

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

- `CURRENT_API_VERSION` is `{ major: 4, minor: 1 }` in the SDK you build against.
- Your `PluginMeta` declares `ApiVersion::new(4, 1)` (or `4, 0` if you need nothing new); no
  plugin is left with `api_version: None`.
- No `RefCell`, `Cell`, or `Rc` in plugin state; shared mutable state is `Arc<Mutex<_>>` or a
  thread-local.
- Every `match` on a public enum has a wildcard arm.
- Mutation events implement `Cancellable` and use `dispatch_event`/`dispatch_sub_event`;
  notification events use the `_observe` variants.
- Containers are reached through `with_container_world`, and the returned `bool` is checked.
- Every config path is relative to `plugins/<name>/`, or deliberately read through `ctx.server()`.
