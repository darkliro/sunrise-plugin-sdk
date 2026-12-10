//! v3.2.0 scoped world/entity access. A nested `with_world` cannot compile: the outer call keeps
//! the server mutably borrowed for its callback, as pinned by the compile_fail doctest on
//! `ServerContext::with_world`.

use sunrise_plugin_sdk::prelude::*;

fn overworld() -> SdkResult<WorldId> {
    WorldId::new("overworld")
}

#[test]
fn with_world_runs_for_known_ids_only() -> SdkResult<()> {
    let mut server = MockServer::new();
    let world = overworld()?;
    server.add_world(MockWorld::new(world.clone()));

    let mut calls = 0;
    assert!(server.with_world(&world, &mut |view| {
        calls += 1;
        assert_eq!(view.id(), &world);
    }));
    assert_eq!(calls, 1);

    let missing = WorldId::new("missing")?;
    assert!(!server.with_world(&missing, &mut |_view| {
        panic!("unknown world callback must not run");
    }));
    Ok(())
}

#[test]
fn world_view_mutations_persist() -> SdkResult<()> {
    let mut server = MockServer::new();
    let world = overworld()?;
    server.add_world(MockWorld::new(world.clone()));
    let pos = BlockPos::new(1, 64, 2);
    let stone = BlockState::new(MaterialId::minecraft("stone")?);

    let mut result: SdkResult<()> = Ok(());
    assert!(server.with_world(&world, &mut |view| {
        result = view.set_block(pos, stone.clone());
    }));
    result?;

    let mut read = None;
    assert!(server.with_world(&world, &mut |view| {
        read = Some(view.get_block(pos));
    }));
    assert_eq!(read, Some(stone.clone()));
    assert!(
        server
            .mock_world(&world)
            .is_some_and(|mock| mock.get_block(pos) == stone)
    );
    Ok(())
}

#[test]
fn entity_mutation_is_visible_through_the_living_view() -> SdkResult<()> {
    let world = overworld()?;
    let mut mock = MockWorld::new(world.clone());
    let id = World::spawn_entity(
        &mut mock,
        NamespacedKey::minecraft("zombie")?,
        Location::at(world.clone(), 0.5, 64.0, 0.5),
    )?;

    let mut result: SdkResult<()> = Ok(());
    assert!(mock.with_living_entity(id, &mut |living| {
        result = living.damage(7.0);
        assert_eq!(living.health(), 13.0);
    }));
    result?;

    let mut health = None;
    assert!(mock.with_living_entity(id, &mut |living| {
        health = Some(living.health());
    }));
    assert_eq!(health, Some(13.0));

    let dest = Location::at(world, 1.0, 2.0, 3.0);
    let mut result: SdkResult<()> = Ok(());
    assert!(mock.with_entity(id, &mut |entity| {
        result = entity.teleport(dest.clone());
    }));
    result?;

    let mut moved = None;
    assert!(mock.with_entity(id, &mut |entity| {
        moved = Some(entity.location());
    }));
    assert_eq!(
        moved.map(|location| (location.x, location.y, location.z)),
        Some((1.0, 2.0, 3.0))
    );

    assert!(!mock.with_entity(EntityId::new(999), &mut |_entity| {
        panic!("unknown entity callback must not run");
    }));
    assert!(
        !mock.with_living_entity(EntityId::new(999), &mut |_entity| {
            panic!("unknown entity callback must not run");
        })
    );
    Ok(())
}

#[test]
fn block_entity_reads_and_writes_through_the_scoped_view() -> SdkResult<()> {
    let mut mock = MockWorld::new(overworld()?);
    let pos = BlockPos::new(0, 64, 0);
    let key = NamespacedKey::new("demo", "owner")?;

    assert!(!mock.with_block_entity(pos, &mut |_container| {
        panic!("missing block entity callback must not run");
    }));

    let mut pdc = PersistentDataContainer::new();
    pdc.set(key.clone(), PdcValue::String("alice".to_owned()));
    mock.set_block_entity(pos, pdc);

    let mut owner = None;
    assert!(mock.with_block_entity(pos, &mut |container| {
        owner = container.get(&key).cloned();
    }));
    assert_eq!(owner, Some(PdcValue::String("alice".to_owned())));

    assert!(mock.with_block_entity(pos, &mut |container| {
        container.set(key.clone(), PdcValue::String("bob".to_owned()));
    }));
    let mut owner = None;
    assert!(mock.with_block_entity(pos, &mut |container| {
        owner = container.get(&key).cloned();
    }));
    assert_eq!(owner, Some(PdcValue::String("bob".to_owned())));
    Ok(())
}
