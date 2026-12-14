# Capability proposals routed to DE1

Two capabilities the DE5 lane could not implement: their mechanism is DE1's
(`ServerContext` accessors in `src/server.rs`, plugin context in
`src/manager.rs`). Each is a trait plus a **required** accessor with no default,
per Rev. 4. The mapping counts are from `mapping.toml`; the rule names are the
ones DE7 must re-anchor.

---

## 1. `ServerIdentity` — server identity and configuration

### Shape

```rust
// src/server.rs (or a small src/identity_info.rs re-exported from it)

/// A snapshot of the host's identity and configuration.
///
/// Owned, not borrowed: `motd` and the distances can change at runtime, and a
/// live host must not pin a borrow across a tick.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ServerIdentity {
    /// Human name of the server (`Bukkit.getName`).
    pub name: String,
    /// Implementation/build string (`Bukkit.getVersion`), e.g.
    /// `"Sunrise 0.1.0 (Minecraft 1.21.4)"`.
    pub version: String,
    /// Platform version plugins branch on (`Bukkit.getBukkitVersion`), e.g.
    /// `"1.21.4-R0.1-SNAPSHOT"`.
    pub platform_version: String,
    /// Current MOTD (`Bukkit.getMotd`).
    pub motd: Component,
    /// Whether authentication is online-mode (`Bukkit.getOnlineMode`).
    pub online_mode: bool,
    /// `Bukkit.getMaxPlayers`.
    pub max_players: usize,
    /// Bind address/port (`Bukkit.getIp` + port) as `host:port`; `None` when the
    /// host does not bind a socket or does not expose it.
    pub bind: Option<String>,
    /// View distance in chunks (`Bukkit.getViewDistance`).
    pub view_distance: u32,
    /// Simulation distance in chunks (Paper `getSimulationDistance`).
    pub simulation_distance: u32,
}

impl ServerContext {
    /// Returns the host's identity, or `None` when this host has no answer.
    ///
    /// Required accessor, no default: a host that cannot answer returns `None`
    /// explicitly instead of inheriting a plausible-looking default.
    fn server_identity(&self) -> Option<ServerIdentity>;
}
```

### Semantics on a host with no answer

The whole object is `Option`. A host that does not expose identity returns
`None`; it must **not** synthesize `online_mode: false`, `max_players: 0` or a
zero MOTD. A plugin that gates on authentication writes
`match server.server_identity() { Some(id) => id.online_mode, None => /* cannot
know: refuse or degrade explicitly */ }`. This is the same rule as
`MaterialProperties`: "unknown" is not "no".

Fields that can legitimately be unknown on a host that does answer are
`Option` (`bind`). Everything else is total once `Some(ServerIdentity)` is
returned.

### Mapping rules this flips (`missing` → `adapted`)

| Rule | Old cost | New symbol |
|---|---|---|
| `org/bukkit/Bukkit#getVersion` | 1 | `ServerIdentity::version` |
| `org/bukkit/Bukkit#getName` | 1 | `ServerIdentity::name` |
| `org/bukkit/Bukkit#getBukkitVersion` | 1 | `ServerIdentity::platform_version` |
| `org/bukkit/Bukkit#getOnlineMode` | 1 | `ServerIdentity::online_mode` |
| `org/bukkit/Bukkit#getViewDistance` | 1 | `ServerIdentity::view_distance` |
| `org/bukkit/Bukkit#getMotd` | 2 | `ServerIdentity::motd` |
| `org/bukkit/Bukkit#getIp` | 1 | `ServerIdentity::bind` |
| `org/bukkit/Bukkit#getMaxPlayers` | 1 | `ServerIdentity::max_players` |

`Bukkit#getServer` stays `adapted` but now has a direct symbol:
`ServerContext` itself is the handle a hook receives. Add
`src/server.rs#ServerContext` to the existing `plugin-lifecycle` citation so the
taxonomy names it.

DE1 owns the accessor; DE7 can flip the rules above only after the accessor
lands.

---

## 2. `PluginAssets` — `getResource` / `saveResource` for a compiled-in plugin

A Sunrise plugin is compiled into the host (no jar, no classloader), so
`getResource` cannot read a classpath stream. Assets are embedded with
`include_bytes!` / `include_str!` at build time and handed to the plugin context
as `&'static [u8]`. `saveResource` keeps Bukkit's meaning: write the embedded
default into the plugin's data directory, once unless `replace` is true.

### Shape

```rust
// src/plugin_assets.rs, accessed through PluginContext

/// One embedded asset: a logical path and its bytes.
#[derive(Copy, Clone, Debug)]
pub struct Asset {
    pub path: &'static str,
    pub bytes: &'static [u8],
}

/// The plugin's shipped assets.
pub trait PluginAssets {
    /// Reads an embedded asset by its logical path (`"config.toml"`,
    /// `"messages/en_us.toml"`). Never touches the filesystem.
    fn get_resource(&self, path: &str) -> Option<&[u8]>;

    /// Writes an embedded asset into this plugin's data directory.
    ///
    /// `replace = false` is a no-op when the target exists (returns the existing
    /// path, like Bukkit). `replace = true` overwrites. Creates parent
    /// directories. Rejects absolute paths, `..`, NUL and empty paths itself.
    /// Returns `SdkError::NotFound` when the plugin shipped no such asset.
    fn save_resource(&self, path: &str, replace: bool) -> SdkResult<PathBuf>;
}

/// A registry built at compile time:
/// `EmbeddedAssets::new(&[Asset { path: "config.toml", bytes: include_bytes!("../config.toml") }])`
#[derive(Clone, Debug, Default)]
pub struct EmbeddedAssets { /* &'static [Asset] */ }

impl PluginContext<'_> {
    /// The assets this plugin declared in its metadata.
    fn assets(&self) -> &dyn PluginAssets;
}
```

### Registration

Preferred (no new trait method for every plugin):
`PluginMeta::with_assets(&'static [Asset])` in `src/plugin.rs`. The manager keeps
the slice and builds `EmbeddedAssets` for the context. `Plugin::assets()` with a
default `&[]` is the fallback if DE1 prefers not to grow `PluginMeta`.

### Semantics

* `get_resource` is pure and allocation-free: it returns a borrowed slice of the
  embedded bytes. Unknown path → `None`. It never falls back to the data
  directory; a plugin that wants the on-disk file reads it through
  `ConfigStore::load_raw`.
* `save_resource` is the only write path. It resolves inside
  `PluginContext::data_dir()` and applies the `ScopedConfigStore` path rules
  (absolute, `..`, NUL, empty → `SdkError::InvalidArgument`) so an asset name
  cannot escape the plugin directory.
* `save_resource(path, false)` on an existing file returns the path without
  rewriting it. That is the `saveDefaultConfig` case.
* A compiled-in plugin can add or change an asset only by rebuilding the host;
  there is no runtime resource stream and no classloader. State this in the
  capability note: the plugin's own test can call `get_resource` with the
  embedded bytes, but a consumer cannot supply a replacement file at runtime.

### Mapping rules this flips (`missing` → `adapted`)

| Rule | Old cost | New symbol |
|---|---|---|
| `org/bukkit/plugin/Plugin#getResource` | 2 | `PluginAssets::get_resource` |
| `org/bukkit/plugin/java/JavaPlugin#getResource` | 2 | `PluginAssets::get_resource` |
| `org/bukkit/plugin/java/JavaPlugin#saveResource` | 2 | `PluginAssets::save_resource` |
| `org/bukkit/plugin/Plugin#saveDefaultConfig` | 1 | `PluginAssets::save_resource(path, false)` |

Cost after adaptation: one build-time embed (`include_bytes!`) instead of a jar
entry; no runtime replacement. That is a bound cost, not a per-block one.

---

## 3. `CommandDispatch` — console commands from a plugin

DeluxeMenus' `console:` action has no expression today. `CommandHost::commands_mut`
is host-only; `ServerContext` has no dispatch; `Player::perform_command` runs as
the player, not the console. `Bukkit#dispatchCommand` is marked `adapted` in
`mapping.toml` but its note cites `CommandDispatcher::dispatch`, which plugins
cannot reach: the rule is false today and must stay `missing` until this lands.

### Shape

```rust
// src/command.rs
pub trait CommandDispatch {
    /// Parses and runs `command` as the console sender, attributed to `owner`.
    ///
    /// Parsing goes through the same dispatcher as a host-typed command, so
    /// aliases and each command's own permission node apply. Recursion is
    /// bounded by `MAX_DISPATCH_DEPTH`.
    fn dispatch_console(
        &mut self,
        owner: CommandOwner<'_>,
        command: &str,
    ) -> SdkResult<CommandResult>;
}

impl ServerContext {
    /// `None` when the host forbids plugins dispatching console commands.
    ///
    /// Required accessor, no default. `None` is a policy declaration, not an
    /// inherited "off": a host that wants the capability implements
    /// `CommandDispatch` and returns it.
    fn command_dispatch_mut(&mut self) -> Option<&mut dyn CommandDispatch>;
}
```

### Security semantics

* `owner` is minted by `PluginContext`, so the call is attributed to one plugin;
  the dispatcher records the name. A plugin cannot dispatch "as" another plugin.
* The actor is `CommandActor::Console`, which is implicitly permitted every
  node. That is the privilege escalation: this capability is **opt-in at the
  host**, never on by default. A host that returns `Some` accepts that plugins
  can run its console commands.
* Recommended host policy, stated in the capability note: a host config
  allowlist (`[console] plugins = ["deluxemenus"]` or a per-command list) or a
  permission node checked against the plugin name. The SDK must not invent a
  `sunrise.console` node itself; permission storage is the host's.
* A host that returns `None` refuses the call; a plugin must handle `None`
  explicitly, not assume success.
* Recursion uses the existing dispatch-depth budget (`enter_dispatch`); a
  dispatch at the limit is an error, not a queued call.

### Mapping rules this flips

`org/bukkit/Bukkit#dispatchCommand` (`command-actors`, currently falsely
`adapted`) becomes genuinely `adapted` with the symbol
`src/command.rs#CommandDispatch::dispatch_console`. `Player#performCommand`
stays `adapted` on `Player::perform_command`.

---

## 4. Typed block-entity access (`Sign` etc.)

The only path today is `World::with_block_entity` + `BlockEntityData::decode_from`.
`decode_from` returns `Option` and `None` conflates three states: no block
entity, a block entity the host did not populate, and a payload that does not
decode. A host that never writes `sunrise:block_entity_data` makes every sign
read silently empty - the silent-no-op class v3.9 removed elsewhere.

### Shape

```rust
// src/world.rs
#[non_exhaustive]
pub enum BlockEntityView {
    /// No block entity exists at this position.
    Absent,
    /// A block entity exists and decodes to a typed snapshot.
    Typed(BlockEntityData),
    /// A block entity exists, but this SDK has no typed variant for it (banner,
    /// bed, skull, ...). The raw PDC is still reachable through
    /// `with_block_entity`.
    Unrepresentable,
}

impl World {
    /// Reads the typed block entity at `pos`.
    ///
    /// Required: a host must distinguish the three states. It must not answer
    /// `Absent` for a block entity it cannot decode, and it must not answer
    /// `Typed` from an empty PDC.
    fn block_entity(&self, pos: BlockPos) -> BlockEntityView;
}
```

* `Absent` is the false-without-calling analogue for a read: there is nothing
  there.
* `Unrepresentable` is the honest third state; the plugin can fall back to
  `with_block_entity` for raw data or skip. No silent empty sign.
* `with_block_entity` stays for raw writes; `encode_into`/`decode_from` stay as
  the codec, not as the plugin-facing read path.
* Hosts must populate the typed view for the variants they support (Sign,
  Chest, Spawner, Beacon today). A host that only stores raw PDC returns
  `Unrepresentable`.
* Cost: one required `World` method (a 6.0 break); no per-block event or
  allocation beyond the typed value.

### Mapping rules this flips

The `org/bukkit/block/Sign` rules (`block-entity-data`, 128 call sites) keep
`adapted` but gain the real symbol `src/world.rs#World::block_entity` +
`BlockEntityView::Typed`; the note must say that a host which returns
`Unrepresentable` is a visible limitation, not an empty sign. `Block#getState`
and `getBlockData` can cite the same symbol instead of "with_block_entity +
BlockEntityData".

---

## 5. Typed config access (the 188-line cost)

DeluxeMenus needed 188 lines of tree walking and scalar coercion that Bukkit
gives free, and `#[serde(untagged)]` turns a wrong scalar into `None` instead of
a typed error with a path. The zero-dependency policy makes a TOML/YAML parser a
scope trap, but it does not require the SDK to have no typed accessor at all.

### Shape (additive; does not parse a format)

```rust
// src/config.rs
#[non_exhaustive]
pub enum ConfigValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    List(Vec<ConfigValue>),
    Table(BTreeMap<String, ConfigValue>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    /// Dot-separated path, e.g. `"shops.default.buy-price"`.
    pub path: String,
    pub expected: &'static str,
    /// `None` when the path is absent; `Some("string")` when the type is wrong.
    pub found: Option<&'static str>,
}

pub trait TypedConfig {
    /// `Ok(None)` when the path is absent; `Err` when it is present with the wrong kind.
    fn get(&self, path: &str) -> Result<Option<ConfigValue>, ConfigError>;
    fn get_bool(&self, path: &str) -> Result<Option<bool>, ConfigError>;
    fn get_i64(&self, path: &str) -> Result<Option<i64>, ConfigError>;
    fn get_f64(&self, path: &str) -> Result<Option<f64>, ConfigError>;
    fn get_string(&self, path: &str) -> Result<Option<String>, ConfigError>;
    fn get_list(&self, path: &str) -> Result<Option<Vec<ConfigValue>>, ConfigError>;
    fn get_table(&self, path: &str) -> Result<Option<BTreeMap<String, ConfigValue>>, ConfigError>;
    fn keys(&self, path: &str) -> Result<Option<Vec<String>>, ConfigError>;
}
```

The plugin still parses its own format once (serde, or a tiny parser) into
`ConfigValue`; the SDK owns typed navigation and the error, not the format. That
removes the 188 lines of coercion and makes a wrong scalar a
`ConfigError { path, expected, found }` instead of a silent `None`.

Semantics:
* missing path → `Ok(None)`;
* present wrong kind → `Err(ConfigError { found: Some(..) })`;
* `Int` is accepted where `Float` is requested (lossless widening) and `Float`
  is not accepted where `Int` is requested;
* no `untagged` fallback: an explicit `get::<T>` is a claim, and a mismatch is
  an error;
* `keys` is the `getKeys` path; without it a plugin cannot enumerate a section.

### Mapping rules this flips (`missing` → `adapted`)

`Configuration#getInt`, `getString`, `getBoolean`, `getDouble`,
`getConfigurationSection`, `getStringList` and `getKeys` (`config-scoped-and-host`,
all cost 2) cite `TypedConfig::get_*` / `keys`. `getKeys` needs the `keys` method;
the rest map one-to-one.

If DE1/DE7 reject the additive value tree, record the 188 lines and the silent
`None` as the accepted price, and keep every configuration rule `missing`; do
not mark it `adapted` on `ConfigStore::load_raw`.

---

## 6. `ServiceRegistry` and trait-object services (probe item 5)

Probe finding (not classified as a wart in the follow-up, so it is routed as
design input, not code): the registry keys on `TypeId` of a **sized** `T`, so
registering a trait object means `T = Arc<dyn Trait>` and a lookup returns
`Arc<Arc<dyn Trait>>`. Discovery also requires every consumer to know the exact
registered type.

### Preferred shape: relax `T: ?Sized` and store the `Arc` in a box

```rust
pub struct ServiceRegistry { /* key: TypeId, value: Box<dyn Any + Send + Sync> */ }

impl ServiceRegistry {
    pub fn register<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        owner: ServiceOwner<'_>,
        service: Arc<T>,
    ) -> SdkResult<()>;

    pub fn get<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>>;

    /// Registered service type names, for diagnostics/discovery.
    pub fn keys(&self) -> Vec<&'static str>;
}
```

`Arc<T>` is `Sized` even when `T` is not, so `Box::new(service)` erases to
`Box<dyn Any + Send + Sync>` and `downcast_ref::<Arc<T>>()` returns the single
`Arc` with no extra layer. `TypeId::of::<T>()` accepts `?Sized`. `keys()` uses
`type_name::<T>()` recorded at registration; it is diagnostic, not a lookup
mechanism (a string key is not stable across builds).

Call site after the change:

```rust
registry.register(owner, economy_impl.clone())?;          // Arc<dyn EconomyProvider>
let economy: Arc<dyn EconomyProvider> = registry.require()?;
```

### Alternative: an explicit `ServiceKey<T>` for same-trait multiplicity

If two `EconomyProvider` implementations must coexist, add a typed key:

```rust
pub struct ServiceKey<T: ?Sized + Send + Sync + 'static> {
    name: &'static str,
    _marker: PhantomData<fn() -> T>,
}
impl<T: ?Sized + Send + Sync + 'static> ServiceKey<T> {
    pub const fn of(name: &'static str) -> Self;
    pub const fn name(&self) -> &'static str;
}
// register_keyed/get_keyed/require_keyed key on (TypeId, name)
```

Cost: one new public type and four methods; the unkeyed path stays for the
common one-implementation case.

Neither shape changes ownership semantics: a foreign owner still cannot replace
an existing service (the `PluginError` on a different owner stays).

Files: `src/plugin.rs` (DE8 owns the surface) and any registry re-export.
DE1/DE8 should choose; this page records the shape rather than editing their
file.

---

## 7. `player_by_entity` — runtime entity id to player id

Probe finding: an event or scheduler callback carries an `EntityId`, and there
is no way to ask whether that entity is a player, so a plugin does
`PlayerId::new(uuid.as_u128())` from some other source or cannot bridge at all.
`PlayerId` is a 128-bit uuid bit-cast (now documented); `EntityId` is a 64-bit
runtime id; the mapping is host state, not arithmetic.

### Shape

```rust
impl ServerContext {
    /// The player whose current runtime entity is `entity`, or `None` when the
    /// entity is not a player.
    fn player_by_entity(&self, entity: EntityId) -> Option<PlayerId>;
}
```

* Required accessor, no default. A default `-> None` would silently report every
  entity as "not a player" on a host that forgot to implement it, which is
  indistinguishable from a real mob; that is the default-`false` trap this
  milestone removed. A host that cannot map runtime ids must say so by not
  implementing the capability (or by failing the required method), not by
  answering `None`.
* `None` means "not a player" for a host that does implement it. An unknown
  entity id is also `None`; the host cannot distinguish a stale id from a mob,
  and neither can Bukkit.
* No reverse `entity_of_player` here; that is the async-handle/scheduler item in
  `docs/OWNERSHIP_AND_HANDLES.md`.

### Impls it forces (capabilities are major-only)

`LiveServerHost`, the out-of-crate `ForeignHost` test fixture
(`tests/support/foreign_host.rs`), and every downstream host (the fork and any
embedder) gain one method. That is a 6.0 change; if it is not in the 6.0 cut it
is a 7.0 item, never a minor.

### Mapping rules

`org/bukkit/entity/Entity#getUniqueId` and `HumanEntity#getUniqueId` stay
`adapted` but the note gains the real symbol: an `EntityId` becomes a
`PlayerId` through `ServerContext::player_by_entity`, then a live handle through
`with_player`. `Player#getUniqueId` stays `direct` on `PlayerId`.

---

## Not proposed here

* `Bukkit#getTPS` / `ServerStatus` accessor: exists as a value
  (`ServerStatus.tps`) but has no seam. It is a third capability; it belongs
  with the observability work (S4's fault ring), not this batch.
* `getSpawnLimit`: a `World` property, not server identity; needs its own
  mapping review.
