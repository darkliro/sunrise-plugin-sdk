//! v3.6.0 CoreProtect seams: containers, entity persistent data, and block-entity data.

use sunrise_plugin_sdk::prelude::*;

fn add_world(host: &mut LiveServerHost, world: MockWorld) -> WorldId {
    let id = world.id().clone();
    host.server_mut().add_world(world);
    id
}

fn require<T>(value: Option<T>, what: &str) -> SdkResult<T> {
    value.ok_or_else(|| SdkError::PluginError(format!("missing {what}")))
}

// The legacy World seam stays supported through v3.9; ContainerWorld has its own coverage.
#[test]
#[allow(deprecated)]
fn containers_entity_data_and_block_entities_round_trip_on_live_host() -> SdkResult<()> {
    let overworld = WorldId::new("overworld")?;
    let container_pos = BlockPos::new(4, 64, 4);
    let entity_location = Location::at(overworld.clone(), 8.5, 64.0, 8.5);

    let mut world = MockWorld::new(overworld.clone());
    let mut chest = Inventory::new(InventoryKind::Chest(3)).with_holder(InventoryHolder::Block {
        world: overworld.clone(),
        pos: container_pos,
    });
    chest.set(
        0,
        Some(ItemStack::new(MaterialId::minecraft("diamond")?, 5)?),
    )?;
    world.set_container(container_pos, chest);
    world.set_block_entity(container_pos, PersistentDataContainer::new());

    let mut host = LiveServerHost::new();
    let world_id = add_world(&mut host, world);
    assert_eq!(world_id, overworld);

    let gold = ItemStack::new(MaterialId::minecraft("gold_ingot")?, 2)?;
    let mut container_written = false;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        container_written = world.with_container(container_pos, &mut |inventory| {
            assert_eq!(inventory.kind(), InventoryKind::Chest(3));
            assert!(inventory.set(1, Some(gold.clone())).is_ok());
        });
    });
    assert!(container_written);

    let mut container_snapshot = None;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        world.with_container(container_pos, &mut |inventory| {
            container_snapshot = Some((
                inventory.get(0).ok().flatten().cloned(),
                inventory.get(1).ok().flatten().cloned(),
            ));
        });
    });
    let (slot_zero, slot_one) = require(container_snapshot, "container")?;
    assert_eq!(slot_zero.map(|stack| stack.amount), Some(5));
    assert_eq!(slot_one.map(|stack| stack.amount), Some(2));
    let mut absent = true;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        absent = world.with_container(BlockPos::new(0, 0, 0), &mut |_inventory| {});
    });
    assert!(!absent);

    let payload = vec![7_u8, 8, 9];
    let mut spawn_kind = None;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        spawn_kind = world
            .spawn_entity_with_data(
                "minecraft:zombie",
                entity_location.clone(),
                Some(payload.clone()),
            )
            .ok();
    });
    let zombie = require(spawn_kind, "spawned entity")?;

    let mut observed = None;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        assert!(world.with_entity(zombie, &mut |entity| {
            assert_eq!(entity.kind(), &NamespacedKey::minecraft_static("zombie"));
            observed = entity.persistent_data().map(<[u8]>::to_vec);
        }));
    });
    assert_eq!(observed, Some(payload));

    let mut replaced = false;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        world.with_entity(zombie, &mut |entity| {
            replaced = entity.set_persistent_data(Some(vec![1, 2]));
        });
    });
    assert!(replaced);
    let mut reloaded = None;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        world.with_entity(zombie, &mut |entity| {
            reloaded = entity.persistent_data().map(<[u8]>::to_vec);
        });
    });
    assert_eq!(reloaded, Some(vec![1, 2]));

    let snapshot = BlockEntityData::Chest {
        custom_name: Some(Component::text("Loot")),
        items: vec![(0, ItemStack::new(MaterialId::minecraft("diamond")?, 3)?)],
    };
    let mut encoded = false;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        encoded = world.with_block_entity(container_pos, &mut |pdc| {
            snapshot.encode_into(pdc);
        });
    });
    assert!(encoded);

    let mut decoded = None;
    ServerContext::with_world(&mut host, &world_id, &mut |world| {
        world.with_block_entity(container_pos, &mut |pdc| {
            decoded = BlockEntityData::decode_from(pdc);
        });
    });
    assert_eq!(decoded, Some(snapshot));
    Ok(())
}
