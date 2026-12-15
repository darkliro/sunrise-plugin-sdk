# Migrating a plugin from 7.x to 8.0

This guide covers the source and load-time breaks in `sunrise-plugin-sdk` **8.0.0**. The target is
package version `8.0.0`, `CURRENT_API_VERSION = { major: 8, minor: 0 }`, and
`ApiVersion::new(8, 0)` in every plugin's `PluginMeta`. An 8.0 host accepts only the `8.x` major: it
**rejects every 7.x plugin**, so the pin and the declaration must move together.

## 1. Flag day: `ApiVersion::new(8, 0)`

Re-declare the plugin version and re-pin the dependency:

```rust
fn new() -> Self {
    Self {
        meta: PluginMeta::new("shop", env!("CARGO_PKG_VERSION"))
            .with_api_version(ApiVersion::new(8, 0)),
    }
}
```

```toml
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v8.0.0" }
```

A plugin that still declares `ApiVersion::new(7, 0)` is quarantined as `PluginState::Failed` at
enable time.

## 2. `ServerContext` gains three required accessors

8.0 adds the hologram, effect, and custom-entity capabilities. Their `ServerContext` accessors have
no default body, so every external host implementation stops compiling until it answers explicitly:

```rust
fn custom_entity_host(&mut self) -> Option<&mut dyn CustomEntityHost>;
fn effect_host(&mut self) -> Option<&mut dyn EffectHost>;
fn hologram_host(&mut self) -> Option<&mut dyn HologramHost>;
```

Return `Some(&mut engine)` when the host provides the capability and `None` when it does not. `None`
is an explicit declaration, not a silent fallback. The in-crate `LiveServerHost` declares `None`
for all three. `capabilities(&mut dyn ServerContext)` derives `custom_entity`, `effect`, and
`hologram` from these probes, so diagnostics cannot drift from the accessors.

Plugins reach the capabilities through `ctx.server().hologram_host()`, `effect_host()`, and
`custom_entity_host()` (or `PluginContext::capabilities()` for diagnostics).

## 3. New owner tokens and host/engine surface

Three new owned, generation-tagged tokens join the 7.0 set:

- `hologram::HologramOwner` — minted by `PluginContext::hologram_owner()`.
- `effect::EffectOwner` — minted by `PluginContext::effect_owner()`.
- `custom_entity::CustomEntityOwner` — minted by `PluginContext::custom_entity_owner()`.

They are `Clone + Send + Sync + 'static`, have `pub(crate)` constructors, and are **not exported
from the prelude** (use the module paths above), matching the 7.0 owner-token policy. Capability
methods take tokens by shared reference (`&Owner`); revoked generations fail with
`ScheduleError::OwnerRevoked` (or the capability's equivalent error).

The new public surface:

- **Holograms:** `HologramHost`, `HologramEngine`, `HologramPacket`, `TextDisplayHandle`,
  `TextDisplayTransform`, `TextDisplaySnapshot`, `Billboard`/`BillboardMode`,
  `DEFAULT_TEXT_DISPLAY_LINE_WIDTH`. Spawn, update, and remove TextDisplays through
  `HologramHost::spawn_text_display` / `update_text_display` / `remove_text_display`; the reference
  `HologramEngine` handles per-player visibility, dirty-diff coalescing, and `PacketBudget`
  throttling.
- **Effects:** `EffectHost`, `EffectEngine`, `EffectPacket`, `MAX_EFFECT_PACKETS_PER_SECOND`,
  `MAX_PENDING_EFFECT_PACKETS`. Emit particles with `EffectHost::spawn_particle` and sounds with
  `EffectHost::play_sound`; packets are owner-tagged, budgeted per tick window, and throttled.
- **Custom entities:** `CustomEntityHost`, `CustomEntityEngine`, `CustomEntityHandle`,
  `MAX_CUSTOM_ENTITIES_PER_PLUGIN`, `MAX_CUSTOM_ENTITIES_GLOBAL`, `MAX_NBT_ENTITY_BYTES`. Spawn,
  update, count, and remove NBT-backed entities within per-plugin/global quotas and NBT depth/size
  limits.

The prelude now exports the three host traits, engines, packet/snapshot types, handles, and limits.
Teardown methods (`cleanup_plugin`, `cleanup_player`, `cleanup_chunk`) still take the host-only
`HostTeardownToken`, so plugins cannot invoke them through `ServerContext`.

## 4. Unchanged from 7.0

Scheduler/Folia/display/chunk-world/inventory-transaction/network seams, generation revocation,
`SdkError::Schedule(ScheduleError)`, `TickBudget`, and typed `ConfigStore` behave as in 7.0 except
for the version pin above.
