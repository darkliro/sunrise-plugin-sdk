# __PLUGIN_NAME__

A Sunrise plugin scaffolded from the `sunrise-plugin-sdk` template. The SDK this crate
depends on lives at `__SDK_PATH__`.

It is a complete, working plugin on purpose: read it as the map of what a plugin is expected
to do, then replace the example behaviour.

## What it shows

| SDK surface | Where |
| --- | --- |
| `PluginMeta` with a negotiated `ApiVersion` | `plugin_meta()` |
| Owner-bound command with a required argument | `on_enable` → `register_command` |
| Owner-bound event subscription | `on_enable` → `subscribe::<PlayerJoinEvent>` |
| Per-plugin config store | `load_or_default_raw(ctx.config(), ...)` |
| Per-plugin logger | `ctx.logger()` |
| Per-plugin data directory | `ctx.data_dir()` and the `state.txt` marker |
| Teardown of plugin-owned state | `on_disable` |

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
so a broken lifecycle hook fails here rather than on a live server.

## Install

Copy the built library into the server's plugin directory and enable `__PLUGIN_NAME__` in the
server plugin list. The host calls `on_enable` with a fresh `PluginContext`, which creates
`plugins/__PLUGIN_NAME__/` for the data directory and `config.txt` on first run.

Change the greeting by editing the plugin's `config.txt`:

```text
Welcome to Sunrise!
```

## Ship it

A path dependency is only good while the SDK checkout is present. Before publishing or
sharing the plugin, point the dependency at a released tag:

```toml
[dependencies]
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v3.8.0" }
```

Keep `ApiVersion::new(3, 8)` in `plugin_meta()` in sync with the SDK you depend on; the host
rejects a plugin that requires a newer API minor than it implements.
