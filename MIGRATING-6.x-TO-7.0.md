# Migrating a plugin from 6.x to 7.0

This guide covers every source or load-time break in `sunrise-plugin-sdk` **7.0.0**. The target is
package version `7.0.0`, `CURRENT_API_VERSION = { major: 7, minor: 0 }`, and
`ApiVersion::new(7, 0)` in every plugin's `PluginMeta`. A 7.0 host accepts only the `7.x` major: it
**rejects every 6.x plugin**, so the pin and the declaration must move together.

> Release claim: "every capability seam is real in 7.0: world lifecycle and chunk tickets, display,
> inventory transactions, and network channels are owner-bound and generation-checked, and owned
> tokens stay valid across lifecycle hooks until the plugin is disabled or reloaded."

## 1. Flag day: `ApiVersion::new(7, 0)`

Negotiation compares the major and requires a minor no newer than the host's. A plugin that still
declares `ApiVersion::new(6, 0)` is quarantined as `PluginState::Failed` at enable time. Every
plugin that loads on a 7.0 host must re-declare:

```rust
fn new() -> Self {
    Self {
        meta: PluginMeta::new("shop", env!("CARGO_PKG_VERSION"))
            .with_api_version(ApiVersion::new(7, 0)),
    }
}
```

Re-pin the dependency to `v7.0.0` in the same change:

```toml
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v7.0.0" }
```

## 2. Owned `&Owner` tokens everywhere

All capability owner tokens are now **owned**, `Clone + Send + Sync + 'static`, with a
generation number in addition to the plugin name. Constructors stay `pub(crate)`, and none of the
token types are in the prelude; only `PluginContext` mints them.

- `SchedulerOwner<'_>` and `FoliaOwner<'_>` become `SchedulerOwner` and `FoliaOwner` (no lifetime).
- `BatchOwner` was already owned in 6.0 and now carries a generation too.
- New tokens: `ChunkTicketOwner`, `DisplayOwner`, `InventoryTxOwner`, and `NetworkOwner`.
- Every mutating capability method takes the token by shared reference (`&Owner`) instead of by
  value: `Scheduler::schedule_without_server(&owner, ..)`, `Scheduler::cancel(&owner, ..)`,
  `DynScheduler::schedule_without_server`/`cancel`, the Folia `GlobalRegionScheduler`,
  `RegionScheduler`, `EntityScheduler`, and `AsyncScheduler` methods, and the new capability
  traits. Update call sites to pass `&owner`; store the token instead of borrowing the context.

New `PluginContext` accessors mint the tokens: `scheduler_owner()`, `folia_owner()`,
`batch_owner()`, `chunk_ticket_owner()`, `display_owner()`, `inventory_tx_owner()`, and
`network_owner()`.

Tokens are revoked on disable, reload, or enable failure. `PluginHost` gains the required method
`revoke_plugin_generations(name)`, and `PluginManager::cleanup_plugin` is now public. A token
minted in an earlier generation is rejected with `SdkError::Schedule(ScheduleError::OwnerRevoked)`
(or `TxError::OwnerRevoked` for inventory transactions), and queued work from that generation is
drained without running. Hosts that record a revocation cutoff can call
`owner_generation_ceiling()`.

## 3. `ServerContext` gains required accessors

Four capability accessors and three host-introspection methods have no default body, so every
host implementation outside this crate stops compiling until it answers explicitly:

```rust
fn chunk_world_host(&mut self) -> Option<&mut dyn ChunkWorldHost>;
fn display_host(&mut self) -> Option<&mut dyn DisplayHost>;
fn inventory_tx_host(&mut self) -> Option<&mut dyn InventoryTxHost>;
fn network_host(&mut self) -> Option<&mut dyn NetworkHost>;
fn player_by_entity(&self, id: EntityId) -> Option<PlayerId>;
fn is_primary_thread(&self) -> bool;
fn tick_phase(&self) -> TickPhase;
```

`None` is an explicit declaration that the host lacks a capability, not a silent skip. `LiveServerHost`
answers `Some` for `chunk_world_host` and `None` for the other three reference capabilities; it
resolves `player_by_entity` through its worlds, reports itself as the primary thread, and returns
`TickPhase::Idle`. `TickPhase` is new and non-exhaustive (`Idle`, `PreTick`, `Tick`, `PostTick`).

## 4. `ChunkWorldHost` consolidation

The world lifecycle methods `create_world`, `unload_world`, and `delete_world` are no longer
defaulted methods on `ServerContext`; they moved under the owner-bound `ChunkWorldHost` capability,
together with the new chunk-ticket and pre-generation surface. Plugins reach it via
`ctx.server().chunk_world_host()` and `PluginContext::chunk_ticket_owner()`; hosts implement
`ChunkWorldHost` and answer `ServerContext::chunk_world_host`. `ChunkWorldEngine` is the in-crate
reference engine.

`ChunkWorldHost` covers:

- `create_world(&owner, world_id, WorldCreateOptions) -> SdkResult<WorldUuid>`,
  `load_world`, `unload_world`, `delete_world`, plus `world_uuid`, `world_id_by_uuid`, and
  `with_world_by_uuid`.
- Chunk tickets: `add_chunk_ticket`, `remove_chunk_ticket`, `ticket_count`,
  `is_chunk_generated`, `loaded_chunks`, with per-plugin and global quotas.
- Pre-generation: `start_pregen`, `cancel_pregen`, `pregen_status`, and `cleanup_plugin`.
  `PregenRequest` validates ordered bounds; `PregenStatus` reports `Queued`, `Running`, `Completed`,
  `Cancelled`, or `Failed`; `PregenTickReport` reports the per-tick budget, processed count,
  preemption, memory-cap stall, and completed jobs. `ChunkWorldConfig` tunes the engine, with
  public defaults `DEFAULT_MAX_TICKETS_PER_PLUGIN`, `DEFAULT_GLOBAL_TICKET_CAP`,
  `DEFAULT_CHUNK_GEN_TICK_BUDGET`, `DEFAULT_MAX_QUEUED_PREGEN_JOBS`, and
  `DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD`.

`MockServer`'s inherent world helpers remain available to tests; the removed surface was the
`ServerContext` trait methods.

## 5. `WorldUuid`

Worlds now have a `WorldUuid` (`pub u128` payload) in addition to their case-insensitive `WorldId`.
`World::uuid()` has a deterministic default (`WorldUuid::for_world_id`), `MockWorld::with_uuid`
pins an explicit one, and `WorldUuid` implements `new`, `as_u128`, `from_bytes`/`to_bytes`,
`parse_str`, `Display`/`FromStr`, `From<u128>`/`Into<u128>`, and serde. `ChunkWorldHost` and
container-scoped `InventoryRef::Container(WorldUuid, BlockPos)` address worlds by UUID so a world
can be unloaded and reloaded without losing identity.

## 6. `SdkError::Schedule` and `ScheduleError`

Scheduling refusals now use a typed error surface instead of strings or generic errors:

```rust
pub enum ScheduleError {
    QueueFull { pending: usize, cap: usize },
    TickBudgetExceeded,
    OwnerRevoked,
    Unsupported,
}
```

`SdkError` gains the variant `Schedule(ScheduleError)` and `From<ScheduleError>`. The pending-task
cap (`MAX_PENDING_TASKS = 128`) now returns `SdkError::Schedule(ScheduleError::QueueFull { .. })`
instead of `PluginError`/`InvalidArgument`; scheduling or cancelling with a revoked generation
returns `ScheduleError::OwnerRevoked`, and work refused by a plugin's tick budget returns
`ScheduleError::TickBudgetExceeded`. Update `match` arms and error assertions.

Tick budgets are new on `TestScheduler` and `TestFoliaScheduler`: `TickBudget` (soft and hard
`Duration`, default 2 ms / 5 ms), `TickBudgetTelemetry` (`soft_overruns`, `hard_overruns`,
`skipped_tasks`, `max_tick_nanos`), and the methods `set_tick_budget`, `tick_budget`,
`tick_budget_telemetry`, and `is_over_budget`. Once a plugin exceeds its budget in a tick, its
remaining due tasks are skipped and counted as skipped rather than running unbounded.

## 7. `player_by_entity`, `is_primary_thread`, and `tick_phase`

`ServerContext` now exposes player lookup from a runtime entity id, thread affinity, and the
current tick phase (see section 3). Hosts must implement all three; plugins can use
`ctx.server().player_by_entity(entity_id)`, `is_primary_thread()`, and `tick_phase()` instead of
maintaining their own entity-to-player table or guessing the tick stage. `EntityRef` and
`World::with_player_entity` remain the scoped access path; `player_by_entity` is the O(1) reverse
lookup.

## 8. Typed `ConfigStore`

`ConfigStore` gains typed scalar access with defaults on the trait so custom stores keep compiling
until they opt in:

```rust
fn get_string(&self, path: &str) -> SdkResult<Option<String>>;
fn get_bool(&self, path: &str) -> SdkResult<Option<bool>>;
fn get_i64(&self, path: &str) -> SdkResult<Option<i64>>;
fn get_f64(&self, path: &str) -> SdkResult<Option<f64>>;
fn set(&self, path: &str, value: ConfigValue) -> SdkResult<()>;
fn add_default(&self, path: &str, value: ConfigValue) -> SdkResult<bool>;
fn get_keys(&self, path: &str) -> SdkResult<Vec<String>>;
```

`ConfigValue` is a new non-exhaustive enum (`String`, `Bool`, `I64`, `F64`) with `From`
conversions. `MemoryConfigStore`, `FileConfigStore`, and `ScopedConfigStore` implement the typed
methods; type mismatches return `SdkError::ConfigError`, and a raw-only custom store keeps the
default `SdkError::Unsupported` instead of guessing a format.

## 9. New capability surfaces required by the accessors

### `DisplayHost`

`DisplayHost` is the owner-bound per-player display surface: `packet_budget`, sidebars
(`set_sidebar`, `update_sidebar`, `remove_sidebar`), teams (`set_team`, `remove_team`), boss bars
(`create_boss_bar`, `update_boss_bar`, `remove_boss_bar`, `show_boss_bar`), and cleanup by plugin
or player. Supporting types are `PacketBudget` (line/team/entry/byte caps and coalescing ticks),
`SidebarHandle`, `BossBarHandle`, `TeamSpec`, `TeamSortOrder`, `DisplayPacket`, the constant
`TICKS_PER_SECOND`, and the reference `DisplayEngine`. `DisplayOwner` is minted by
`PluginContext::display_owner()`.

### `InventoryTxHost`

`InventoryTxHost` exposes atomic, owner-bound inventory transactions:
`begin_transaction(&InventoryTxOwner) -> Result<Box<dyn InventoryTx>, TxError>`,
`transaction_count`, `abort_plugin_transactions`, and `on_player_disconnect`. `InventoryTx` has
`reserve`, `transfer`, `commit`, and `abort`. Transactions address slots with `InventoryRef`
(`Player`, `Container(WorldUuid, BlockPos)`, `Entity`) and `InventorySlot`, and report `TxError`
(`TxConflict`, `OwnerRevoked`, `StaleInventory`, `InsufficientItems`, `CapacityExceeded`). The
reference `InventoryTxEngine` adds double-chest canonicalization, stale invalidation hooks for
block/world/player/entity events, click/drag suppression scopes, and panic-safe rollback.
`InventoryTxOwner` is minted by `PluginContext::inventory_tx_owner()`.

### `NetworkHost`

`NetworkHost` exposes owner-bound plugin channels and cross-server transfers:
`register_channel`, `unregister_channel`, `send_plugin_message`, `transfer_player`, and
`unregister_plugin_channels`. The reference `NetworkEngine` records `PluginMessage` and
`PlayerTransfer` entries. `NetworkOwner` is minted by `PluginContext::network_owner()`.

## 10. Events and prelude exports

- New chunk events exported from `events` and the prelude: `ChunkLoadEvent`, `ChunkUnloadEvent`,
  `ChunkPopulateEvent` (with `new` constructors).
- New inventory events exported from `events` and the prelude: `InventoryDragEvent` and
  `InventoryInteractEvent` (both `Cancellable`).
- The prelude now also exports the 7.0 capability engines, configs, reports, and constants:
  `ChunkWorldConfig`, `ChunkWorldEngine`, `PregenTickReport`, the `DEFAULT_*` chunk-world
  constants, `DisplayEngine`, `DisplayPacket`, `TICKS_PER_SECOND`, `InventoryTxEngine`,
  `NetworkEngine`, `PluginMessage`, `PlayerTransfer`, `TickBudget`, `TickBudgetTelemetry`, and
  `owner_generation_ceiling`. Owner token types remain deliberately absent from the prelude.

## 11. Other 7.0 additions

- `Attribute::from_key(&NamespacedKey)` resolves an attribute from a key.
- `Entity` gains defaulted metadata accessors (`is_glowing`/`set_glowing`,
  `is_invulnerable`/`set_invulnerable`, `is_silent`/`set_silent`, `has_gravity`/`set_gravity`,
  `is_custom_name_visible`/`set_custom_name_visible`, `is_persistent`/`set_persistent`) and
  `LivingEntity` gains defaulted `attribute`/`attribute_mut`, `potion_effects`,
  `add_potion_effect`, and `remove_potion_effect`. Existing implementations inherit the defaults,
  so these are additive; `MockWorld` implements the full metadata surface.
- `Player` gains defaulted item accessors (`held_item_slot`/`set_held_item_slot`,
  `main_hand`/`set_main_hand`, `off_hand`/`set_off_hand`, `helmet`/`set_helmet`,
  `chestplate`/`set_chestplate`, `leggings`/`set_leggings`, `boots`/`set_boots`,
  `armor_contents`/`set_armor_contents`).
- `Projectile` (`entity_ext`) adds the `shooter() -> Option<EntityId>` trait for projectile
  entities.
