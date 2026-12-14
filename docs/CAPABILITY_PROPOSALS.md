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

## Not proposed here

* `Bukkit#getTPS` / `ServerStatus` accessor: exists as a value
  (`ServerStatus.tps`) but has no seam. It is a third capability; it belongs
  with the observability work (S4's fault ring), not this batch.
* `getSpawnLimit`: a `World` property, not server identity; needs its own
  mapping review.
