# Structural limits the SDK accepts

These are not bugs and not planned changes. They are consequences of keeping the
host surface object-safe (`&mut dyn World`, `&mut dyn Entity`, ...). A plugin
author should know the cost before designing around it.

## Scoped callbacks are `&mut dyn FnMut`, so owned values need a clone or `take`

Every scoped access on the plugin surface uses the same shape:

```rust
fn with_entity(&mut self, id: EntityId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool;
fn with_block_entity(&mut self, pos: BlockPos, f: &mut dyn FnMut(&mut PersistentDataContainer)) -> bool;
fn with_container(&mut self, pos: BlockPos, f: &mut dyn FnMut(&mut Inventory)) -> bool;
fn with_equipment(&mut self, slot: EquipmentSlot, f: &mut dyn FnMut(Option<&ItemStack>)) -> bool;
fn with_mount_equipment(&mut self, slot: MountSlot, f: &mut dyn FnMut(Option<&ItemStack>)) -> bool;
fn with_pdc(&mut self, f: &mut dyn FnMut(&mut PersistentDataContainer));
```

A closure that captures an owned value and tries to move it into the callback
fails with `E0507` ("cannot move out of a captured variable in an `FnMut`
closure"), even though the host calls the closure exactly once. `FnMut` is what
keeps the method object-safe and lets a live adapter keep calling it per slot
without a boxed `FnOnce` allocation; the "runs once" fact is in the host
contract, not in the type.

Workarounds at the call site:

```rust
// Move an owned payload through a slot instead of out of the capture.
let mut payload: Option<i32> = Some(7);
entity.with_pdc(&mut |pdc| {
    if let Some(value) = payload.take() {
        pdc.set(key.clone(), PdcValue::Int(value));
    }
});

// Or clone once; most values here (ItemStack, Component, PDC values) are cheap
// relative to a host round-trip.
let payload = "hello".to_owned();
entity.with_pdc(&mut |pdc| pdc.set(key.clone(), PdcValue::String(payload.clone())));
```

Changing the shape to `FnOnce` would require either a different trait object per
call (`Box<dyn FnOnce(..)>`, allocation per access) or a generic method, which
would make `World`/`Entity` no longer usable as `dyn` trait objects - the two
things the whole host boundary depends on. That trade is refused for this
milestone.

## Nested scoped access is refused, not queued

`with_world`/`with_entity`/`with_container` borrow the host mutably for the
call, so they cannot be nested. A plugin that needs two views must do two
sequential calls and carry the data it needs across them. This is deliberate:
a nested call would either alias a live adapter or need a re-entrant handle
whose lifetime the SDK cannot prove.

## `&mut dyn FnMut` callbacks are not `Send`

The scheduler and Folia callbacks are separate: they take
`Box<dyn FnMut(..) + Send + Sync>` because they run later on the host tick.
Scoped world/entity/inventory callbacks run synchronously inside the current
call and stay non-`Send`; moving them to another thread is a compile error
rather than a data race.
