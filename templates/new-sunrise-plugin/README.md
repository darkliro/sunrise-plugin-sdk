# __PLUGIN_NAME__

A Sunrise plugin scaffolded from the `sunrise-plugin-sdk` template. The SDK this crate
depends on lives at `__SDK_PATH__`.

It is a complete, working plugin on purpose: read it as the map of what a plugin is expected
to do, then replace the example behaviour.

A Sunrise plugin is a Rust crate compiled into the server binary: there is no plugin folder
to drop a library into and no binary hot-swap. The tests below run this crate on its own;
running it on a server means building it into that server (see [Install](#install)).

## What it shows

| SDK surface | Where |
| --- | --- |
| `PluginMeta` with a negotiated `ApiVersion` | `plugin_meta()` |
| Owner-bound command with a required argument | `on_enable` → `register_command` |
| Owner-bound event subscription | `on_enable` → `subscribe::<PlayerJoinEvent>` |
| Plugin-scoped config store | `load_or_default_raw(&ctx.config(), ...)` |
| Per-plugin logger | `ctx.logger()` |
| Per-plugin data directory | `ctx.data_dir()` and the `state.txt` marker |
| Teardown of plugin-owned state | `on_disable` |

`ctx.config()` is the plugin-scoped config store: a relative path such as `config.txt`
resolves under `plugins/__PLUGIN_NAME__/`, next to `data_dir()`, so two plugins that both
use `config.txt` never collide. A host-wide store is still available through the
`ctx.host_config()` escape hatch; this template deliberately uses the scoped store.

The command and subscription are registered through `PluginContext`, so the host ties them
to `__PLUGIN_NAME__` and removes them on disable; `on_disable` only removes the files this
plugin wrote.

## Build and test

The crate depends on the SDK by path (`__SDK_PATH__`), so it is a standalone crate outside
the SDK workspace and builds wherever it is scaffolded:

```sh
cargo build
cargo test
```

`cargo test` runs the enable/disable cycle against `LiveServerHost`, the SDK's reference host,
so a broken lifecycle hook fails here rather than on a live server. Those tests exercise the
crate in isolation; they do not put the plugin on a running server.

## Install

Plugins are compiled into the host. The server does not load a plugin library from a plugins
folder and cannot add or replace plugin code at runtime, so installing `__PLUGIN_NAME__` means
building it into the server:

1. Add this crate to the server's build as a `path` or `git` dependency of the crate that owns
   the server's plugin list.
2. Register it where that crate assembles its plugins, before the host boots:

   ```rust
   plugins.register(Box::new(TemplatePlugin::new()))?;
   ```

3. Rebuild the server and restart it.

On first enable the host calls `on_enable` with a fresh `PluginContext`, which gives the plugin
its own config store and its own directory under `plugins/__PLUGIN_NAME__/` (relative to the
server's data directory).

Change the greeting by editing `plugins/__PLUGIN_NAME__/config.txt`, where the scoped config
store resolves `config.txt`:

```text
Welcome to Sunrise!
```

## Ship it

Sharing the plugin means sharing this crate: every server that uses it adds the crate to its
build and rebuilds, and there is no plugin bundle or library artifact to publish. A path
dependency is only good while the SDK checkout is present. Before publishing or
sharing the plugin, point the dependency at the 8.1.1 release tag:

```toml
[dependencies]
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v8.1.2" }
```

Keep `ApiVersion::new(8, 0)` in `plugin_meta()` in sync with the SDK you depend on. A host
accepts a plugin whose API major matches and whose minor is not newer than its own — an 8.1
host still accepts an 8.0 plugin — and refuses one that requires a newer minor. Since 4.1 an
unversioned plugin (`api_version: None`) is refused at load, so always declare the version.
