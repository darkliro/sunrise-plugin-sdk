# Migrating a plugin from 5.x to 6.0

This guide covers every source or load-time break in `sunrise-plugin-sdk` **6.0.0**. The target is
package version `6.0.0`, `CURRENT_API_VERSION = { major: 6, minor: 0 }`, and
`ApiVersion::new(6, 0)` in every plugin's `PluginMeta`. A 6.0 host accepts only the `6.x` major: it
**rejects every 5.x plugin**, so the pin and the declaration must move together.

> Release claim: "bulk mutation is usable from any slot (open/stage/flush from a command handler or a task callback); command-initiated scheduling is deferred (no owner is mintable outside a lifecycle hook)."

## 1. Flag day: `ApiVersion::new(6, 0)`

Negotiation compares the major and requires a minor no newer than the host's. A plugin that still
declares `ApiVersion::new(5, 0)` is quarantined as `PluginState::Failed` at enable time. Every
plugin that loads on a 6.0 host must re-declare:

```rust
fn new() -> Self {
    Self {
        meta: PluginMeta::new("shop", env!("CARGO_PKG_VERSION"))
            .with_api_version(ApiVersion::new(6, 0)),
    }
}
```

Re-pin the dependency to `v6.0.0` in the same change:

```toml
sunrise-plugin-sdk = { git = "https://github.com/darkliro/sunrise-plugin-sdk", tag = "v6.0.0" }
```

## 2. `BatchHost`: a required `ServerContext` method

The block-batch capability adds a **required** accessor to `ServerContext` with no default body:

```rust
fn batch_host(&mut self) -> Option<&mut dyn BatchHost>;
```

Every host implementation outside this crate stops compiling until it answers explicitly.
`None` means "this host has no batch engine"; `Some(host)` exposes the engine. A default `-> None`
would let a host inherit the capability without considering it, so omission is a compile error
(pinned by a `compile_fail,E0046` doctest). The in-crate `ReferenceBatchHost` wires
`LiveServerHost` plus the reference batch engine.

Plugins reach the capability through `ctx.server().batch_host()` and get a `BatchOwner` from
`PluginContext::batch_owner()`. `PluginContext::capabilities()` and the free function
`capabilities(&mut dyn ServerContext)` are diagnostics only: call the accessor to decide whether a
capability exists.

```rust
let owner = ctx.batch_owner(); // owned, Clone, 'static: store it at enable
// ... later, from a command handler or task callback:
let Some(batches) = server.batch_host() else {
    return Err(SdkError::Unsupported("host has no batch engine".to_owned()));
};
let mut batch = batches.open_batch(&owner, region, BatchOptions::default())?;
batch.set_block(pos, state)?;
let report = batches.flush_batch(&owner, batch)?;
```

`BatchOwner` is **owned** (`Clone + Send + Sync + 'static`), with a crate-private constructor, and
the seam takes it by reference (`open_batch(&BatchOwner, ..)`, `flush_batch(&BatchOwner, ..)`,
`revoke_batches(&BatchOwner)`). A plugin can store it at enable and use it after the
`PluginContext` is gone, which is what makes bulk mutation usable from any slot. This closes the
ergonomics gap; unforgeability was already the 5.0 token rule. `FoliaOwner`/`SchedulerOwner` stay
borrowed and lifecycle-bound, so command-initiated scheduling remains deferred.

> Release claim: "bulk mutation is usable from any slot (open/stage/flush from a command handler or a task callback); command-initiated scheduling is deferred (no owner is mintable outside a lifecycle hook)."

The batch contract, in one place: staging never touches the world; flush is atomic and panic-safe;
one pre-commit `BatchEvent` is dispatched per non-empty flush (with a capped per-block
`BlockChangeEvent` stream only when `BatchOptions::per_block_veto` is set); a veto aborts the whole
batch with zero writes; overlapping batches in one world are refused; and `revoke_batches(owner)`
releases every live batch owned by that plugin.

## 3. `EntityDamageEvent` carries `{ world, pos }`

The damage payloads now locate the victim so a protection plugin can answer a region query without
scanning worlds:

- `EntityDamageEvent` adds `world: WorldId` and `pos: BlockPos`.
- `EntityDamageByEntityEvent` and `EntityDamageByBlockEvent` add the same two fields, and
  `SubEvent::to_parent`/`apply_parent` copy them between parent and child.

Every struct literal must add the two fields:

```rust
let event = EntityDamageEvent {
    entity_id,
    world: world.clone(),
    pos,
    damage,
    final_damage,
    cause,
    source,
    cancelled: false,
};
```

## 4. Player health is `f64`

`Player::health` and `Player::set_health` changed from `f32` to `f64`, matching
`LivingEntity::health` and Bukkit's `double`. The old `f32` edge rounded attribute-modified max
health and damage fractions. Update bindings, literals and casts:

```rust
// Before (5.x)
let health: f32 = player.health();
player.set_health(15.5_f32)?;

// After (6.0)
let health: f64 = player.health();
player.set_health(20.0_f64 + 1.0 / 3.0)?;
```

A host implementing `Player` must change both method signatures and its stored health field to
`f64`; non-finite and negative values are still rejected with `SdkError::InvalidArgument`.

## 5. `WorldId` preserves case; guards are case-insensitive

`WorldId::new` still trims and rejects empty names, and still compares, hashes and orders
case-insensitively. What changed is what it stores and reports:

- `as_str()`, `AsRef<str>()` and `Display` now preserve the host-supplied case
  (`WorldId::new("MyWorld")?.as_str() == "MyWorld"`); 5.x lowercased them.
- `key()` returns the lowercase comparison key.
- `Eq`, `Ord`, `Hash` and serde round-trips keep the original case while comparing on the lower
  key; `"Overworld"` and `"overworld"` are equal but print differently.
- The default-world guard in the host is case-insensitive: `unload_world("OverWorld")` returns
  `false` and `delete_world("OverWorld")` is refused, matching the `DEFAULT_WORLD_ID` contract.

Migration: do not use `as_str()` as a lowercase dictionary key or compare it with a hardcoded
lowercase string when you need identity; use `WorldId` itself or `key()` for the lowercase form.
Code that matched `WorldId::new("world_nether")?.as_str() == "world_nether"` should compare the
`WorldId` value or compare with `eq_ignore_ascii_case`.

## 6. Scheduler rename: `schedule` → `schedule_without_server`

This is a **naming/ergonomics break, not a security hardening change.** The signature and
behaviour are unchanged. The old name `schedule` implied the callback could reach the server, but
the callback only receives `&mut TaskHandle`; the new name says what the signature already did.
Update call sites on both `Scheduler` and `DynScheduler`:

```rust
// Before (5.x)
ctx.server()
    .scheduler_mut()
    .schedule(ctx.scheduler_owner(), TaskSchedule::Immediate, Box::new(|_| {}))?;

// After (6.0)
ctx.server()
    .scheduler_mut()
    .schedule_without_server(ctx.scheduler_owner(), TaskSchedule::Immediate, Box::new(|_| {}))?;
```

If a callback needs `&mut dyn ServerContext`, it already had to use the Folia entity/region
schedulers; that is unchanged.

## 7. Other 6.0 surface and required-method additions

These landed in the same major and also affect downstream host or entity implementors:

- `World` gains required methods `ray_trace(start, direction, max_distance) -> Option<RayTraceHit>`
  (blocks and entities) and `with_player_entity(player, f)`. `ray_trace_blocks` remains for callers
  that explicitly ignore entities, and `with_entity_ref(EntityRef, f)` routes runtime ids and
  player ids without truncating a 128-bit player UUID into a 64-bit runtime id.
- `RayTraceHit` now has `face: BlockFace`, `block: Option<BlockState>`, and `entity: Option<EntityId>`
  (at most one is `Some`), plus `RayTraceHit::block(..)` / `RayTraceHit::entity(..)` constructors.
- `Entity` gains the required `pdc_mut(&mut self) -> &mut PersistentDataContainer` (with a
  defaulted `with_pdc` helper), mirroring `Player::pdc_mut`.
- Prelude and `events` now export `VecMessageSink`, `PlayerInteractEvent`, `SignChangeEvent`, and
  `InteractAction`; the 6.0 capability surface (`BatchHost`, `BatchOwner`, `BatchRegion`,
  `BatchOptions`, `BatchHandle`, `BatchReport`, `ReferenceBatchHost`, `BatchEvent`,
  `BlockChangeEvent`, `BatchDiff`, `BatchChanges`, `dispatch_batch`, `capabilities`, NBT types,
  material/geometry/equipment/feedback helpers) is exported from the prelude as appropriate.
- `Inventory::get_contents` / `set_contents` snapshot and replace slots (a length mismatch is
  `InvalidArgument` and changes nothing); `InventoryView::set_title` refreshes an open view in
  place. `Player::open_inventory` now prefers the inventory's own `with_title` over the fallback
  argument.
- `CommandDispatcher::tab_complete` filters completer suggestions by the current prefix in 6.0.
- The NBT module (`NbtValue`, `NbtCompound`, `NbtError`) and PDC NBT/byte conversions
  (`to_nbt`, `from_nbt`, `to_bytes`, `from_bytes`) are additive; NBT list values are skipped by
  `PersistentDataContainer::from_nbt` because the container cannot hold them.
- Async Folia callbacks receive an owner-bound `FoliaSchedulerHandle`, so submissions made inside
  `AsyncOnceTask`/`AsyncRepeatingTask` are charged to the scheduling plugin's `MAX_PENDING_TASKS`
  budget and withdrawn by `cancel_plugin(plugin)`.

## Check you are done

- The dependency pins `v6.0.0` and every `PluginMeta` declares `ApiVersion::new(6, 0)`.
- Every host `ServerContext` implements `batch_host` (returning `None` or `Some`), and any custom
  `World`/`Entity` implements the new required methods.
- Damage event literals include `world` and `pos`; health code uses `f64`.
- `WorldId` comparisons rely on case-insensitive equality or `key()`, not lowercased `as_str()`.
- Scheduler call sites use `schedule_without_server`.
- Batch `BatchOwner` tokens are stored at enable and passed by reference; no plugin calls
  `open_batch`/`flush_batch` inside an event dispatch.
