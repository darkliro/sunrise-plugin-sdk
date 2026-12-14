use std::sync::{Arc, Mutex};

use sunrise_plugin_sdk::batch::{
    DEFAULT_MAX_ENTRIES, MAX_REGION_AXIS_SPAN, MAX_REGION_VOLUME, ReferenceBatchHost,
};
use sunrise_plugin_sdk::capabilities::capabilities;
use sunrise_plugin_sdk::entity::{EquipmentHolder, MountEquipmentHolder};
use sunrise_plugin_sdk::event::{
    BatchChange, BatchChanges, BatchDiff, BatchEvent, BlockChangeEvent, MAX_VETO_EVENTS,
    MAX_VETO_REPORT, dispatch_batch,
};
use sunrise_plugin_sdk::geometry::{Aabb, AabbHit};
use sunrise_plugin_sdk::material::{Durability, MaterialEntry, MaterialProperties, MaterialTable};
use sunrise_plugin_sdk::nbt::{
    DEBUG_DEPTH, MAX_DEPTH, MAX_STRING_BYTES, NbtCompound, NbtError, NbtValue,
};
use sunrise_plugin_sdk::prelude::*;
use sunrise_plugin_sdk::scheduler::SchedulerOwner;
use sunrise_plugin_sdk::server::DynScheduler;

#[test]
fn prelude_exposes_legacy_and_6_0_surface() -> SdkResult<()> {
    assert_eq!(CURRENT_API_VERSION, ApiVersion::new(7, 0));
    assert_eq!(
        PluginMeta::new("smoke", "1.0.0")
            .with_api_version(ApiVersion::new(7, 0))
            .api_version,
        Some(ApiVersion::new(7, 0))
    );

    let mut sink = VecMessageSink::new();
    sink.send_message("hello");
    assert_eq!(sink.messages(), &["hello".to_owned()]);
    sink.clear();
    assert!(sink.messages().is_empty());

    let world = WorldId::new("MyWorld")?;
    assert_eq!(world.as_str(), "MyWorld");
    assert_eq!(world.key(), "myworld");
    assert_eq!(world, WorldId::new("myworld")?);

    let mut interact = PlayerInteractEvent {
        player: PlayerId::new(1),
        world: world.clone(),
        action: InteractAction::RightClickBlock,
        hand: EquipmentSlot::Hand,
        clicked_block: Some(BlockPos::new(1, 64, 2)),
        block_face: Some(BlockFace::North),
        item: None,
        use_interacted_block: EventResult::Default,
        use_item_in_hand: EventResult::Default,
    };
    assert!(!interact.is_cancelled());
    interact.set_cancelled(true);
    assert!(interact.is_cancelled());

    let mut sign = SignChangeEvent {
        pos: BlockPos::new(1, 64, 2),
        world: world.clone(),
        player: PlayerId::new(1),
        lines: std::array::from_fn(|_| Component::text("line")),
        cancelled: false,
    };
    sign.set_cancelled(true);
    assert!(sign.is_cancelled());

    let source = DamageSource::new(NamespacedKey::minecraft("contact")?, None, None, None)?;
    let damage = EntityDamageEvent {
        entity_id: EntityId::new(7),
        world: world.clone(),
        pos: BlockPos::new(3, 64, 4),
        damage: 2.0,
        final_damage: 2.0,
        cause: DamageCause::Contact,
        source,
        cancelled: false,
    };
    assert_eq!(damage.world, world);
    assert_eq!(damage.pos, BlockPos::new(3, 64, 4));

    let mut player = MockPlayer::new(
        PlayerId::new(2),
        "Alex",
        Location::at(world.clone(), 0.0, 64.0, 0.0),
    );
    player.set_health(20.0_f64 + 1.0 / 3.0)?;
    assert_eq!(player.health(), 20.0_f64 + 1.0 / 3.0);

    let mut server = MockServer::new();
    let mixed = WorldId::new("OverWorld")?;
    server.create_world(&mixed)?;
    assert!(!server.unload_world(&mixed)?);
    assert!(matches!(
        server.delete_world(&mixed),
        Err(SdkError::InvalidArgument(_))
    ));

    let mut inventory = Inventory::new(InventoryKind::Chest(1));
    inventory.set(
        0,
        Some(ItemStack::new(MaterialId::minecraft("diamond")?, 2)?),
    )?;
    let contents = inventory.get_contents();
    let mut copy = Inventory::new(InventoryKind::Chest(1));
    copy.set_contents(contents)?;
    assert_eq!(copy.get_contents(), inventory.get_contents());
    let mut view = InventoryView {
        viewer: PlayerId::new(2),
        top: inventory,
        bottom_kind: InventoryKind::Player,
        title: Component::text("Old"),
    };
    view.set_title(Component::text("New"));
    assert_eq!(view.title, Component::text("New"));

    let mut delivery = RecordingMessageDelivery::new();
    delivery.send_component(PlayerId::new(2), &Component::text("direct"));
    delivery.broadcast(&Component::text("all"));
    assert_eq!(delivery.len(), 2);
    assert_eq!(delivery.direct().len(), 1);
    assert_eq!(delivery.broadcasts().len(), 1);
    delivery.clear();
    assert!(delivery.is_empty());

    let mut host = LiveServerHost::new();
    let mut ctx = host.plugin_context("smoke");
    let owner = ctx.scheduler_owner();
    let scheduler_id = ctx.server().scheduler_mut().schedule_without_server(
        &owner,
        TaskSchedule::Immediate,
        Box::new(|_handle| {}),
    )?;
    let _ = scheduler_id;
    assert_eq!(ctx.capabilities(), vec!["chunk_world"]);
    let batch_owner = ctx.batch_owner();
    assert_eq!(batch_owner.plugin_name(), "smoke");
    #[allow(clippy::drop_non_drop)]
    drop(ctx);

    Ok(())
}

#[allow(dead_code)]
fn _scheduler_rename_compiles<S: Scheduler>(
    scheduler: &mut S,
    owner: SchedulerOwner,
) -> SdkResult<TaskId> {
    scheduler.schedule_without_server(&owner, TaskSchedule::Immediate, Box::new(|_| {}))
}

#[allow(dead_code)]
fn _dyn_scheduler_rename_compiles(
    scheduler: &mut dyn DynScheduler,
    owner: SchedulerOwner,
) -> SdkResult<TaskId> {
    scheduler.schedule_without_server(&owner, TaskSchedule::Immediate, Box::new(|_| {}))
}

#[allow(dead_code)]
fn _equipment_traits_compile<T: EquipmentHolder + MountEquipmentHolder>(
    holder: &mut T,
) -> SdkResult<()> {
    let _ = holder.with_equipment(EquipmentSlot::Hand, &mut |_item| {});
    holder.set_equipment(EquipmentSlot::Head, None)?;
    let _ = holder.with_mount_equipment(MountSlot::Saddle, &mut |_item| {});
    holder.set_mount_equipment(MountSlot::Armor, None)?;
    Ok(())
}

#[test]
fn geometry_material_and_world_6_0_surface() -> SdkResult<()> {
    assert_eq!(MAX_RAY_TRACE_DISTANCE, 512.0);
    assert_eq!(MAX_DEPTH, 512);
    assert_eq!(DEBUG_DEPTH, 4);
    assert_eq!(MAX_STRING_BYTES, 65_535);
    assert_eq!(MAX_VETO_EVENTS, 16_384);
    assert_eq!(MAX_VETO_REPORT, 64);
    assert_eq!(DEFAULT_MAX_ENTRIES, 2_097_152);
    assert_eq!(MAX_REGION_AXIS_SPAN, 1 << 21);
    assert_eq!(MAX_REGION_VOLUME, 1 << 28);

    let a = Vec3::new(3.0, 4.0, 0.0);
    let b = Vec3::new(0.0, 7.0, 0.0);
    assert_eq!(a.length(), 5.0);
    assert_eq!(a.dot(Vec3::new(1.0, 2.0, 3.0)), 11.0);
    assert_eq!(
        Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0)),
        Vec3::new(0.0, 0.0, 1.0)
    );
    assert!(a.normalized().is_some());
    assert_eq!(a.horizontal_distance(b), 3.0);
    assert_eq!(BlockPos::new(1, -2, 3).to_string(), "(1, -2, 3)");

    let world_id = WorldId::new("overworld")?;
    let loc = Location::new(world_id.clone(), 1.0, 64.0, -2.0, 90.0, -15.0);
    assert_eq!(loc.clone().offset(0.5, 1.0, -0.5).y, 65.0);
    assert_eq!(loc.clone().add_vector(Vec3::new(2.0, 3.0, 4.0)).x, 3.0);
    assert_eq!(
        loc.clone().subtract_vector(Vec3::new(2.0, 3.0, 4.0)).x,
        -1.0
    );
    assert_eq!(loc.clone().with_rotation(0.0, 45.0).pitch, 45.0);
    let _ = loc.clone() + Vec3::new(1.0, 0.0, 0.0);
    let _ = loc - Vec3::new(1.0, 0.0, 0.0);

    let box_a = Aabb::new(Vec3::new(2.0, 2.0, 2.0), Vec3::new(0.0, 0.0, 0.0));
    let Some(box_a) = box_a else {
        return Err(SdkError::InvalidArgument("expected finite box".to_owned()));
    };
    let box_b = Aabb::from_half_extents(Vec3::new(1.0, 1.0, 1.0), 1.0, 1.0, 1.0);
    let Some(box_b) = box_b else {
        return Err(SdkError::InvalidArgument("expected finite box".to_owned()));
    };
    assert!(box_a.contains(Vec3::new(1.0, 1.0, 1.0)));
    assert!(box_a.intersects(&box_b));
    let hit: Option<AabbHit> =
        box_b.ray_intersection(Vec3::new(-5.0, 1.0, 1.0), Vec3::new(1.0, 0.0, 0.0), 10.0);
    let Some(hit) = hit else {
        return Err(SdkError::InvalidArgument("expected ray hit".to_owned()));
    };
    assert_eq!(hit.face, BlockFace::West);
    assert!(hit.distance > 0.0);

    let mut table = MaterialTable::new();
    let stone = MaterialId::minecraft("stone")?;
    table.insert(stone.clone(), MaterialEntry::block());
    let table = table.with(
        MaterialId::minecraft("sword")?,
        MaterialEntry::damageable(100),
    );
    let table = table.with(MaterialId::minecraft("stick")?, MaterialEntry::item());
    assert!(table.get(&stone).is_some());
    assert_eq!(table.is_block(&stone), Some(true));
    assert_eq!(table.is_item(&stone), Some(true));
    assert_eq!(table.is_solid(&stone), Some(true));
    assert_eq!(table.is_air(&stone), Some(false));
    assert_eq!(
        table.max_durability(&MaterialId::minecraft("sword")?),
        Some(Durability::Max(100))
    );
    let vanilla = MaterialTable::vanilla_subset();
    assert_eq!(
        vanilla.max_durability(&stone),
        Some(Durability::NotDamageable)
    );
    assert_eq!(vanilla.is_block(&MaterialId::vanilla("unknown")), None);

    let mut world = MockWorld::new(world_id.clone());
    let player = PlayerId::new(9);
    let entity_id = world.spawn_player_entity(
        player,
        NamespacedKey::minecraft("zombie")?,
        Location::at(world_id.clone(), 4.0, 64.0, 0.5),
    )?;
    assert!(world.with_player_entity(player, &mut |entity| {
        assert_eq!(entity.entity_id(), entity_id);
    }));
    assert!(world.with_entity_ref(EntityRef::player(player), &mut |_| {}));
    assert!(world.with_entity_ref(EntityRef::entity(entity_id), &mut |_| {}));
    let owned_key = NamespacedKey::minecraft("owned")?;
    assert!(world.with_entity(entity_id, &mut |entity| {
        entity.pdc_mut().set(owned_key.clone(), PdcValue::Int(3));
        entity.with_pdc(&mut |pdc| {
            assert_eq!(pdc.get_i32(&owned_key), Some(3));
        });
    }));
    let target = EntityRef::from(EntityId::new(5));
    assert_eq!(target.entity_id(), Some(EntityId::new(5)));
    assert_eq!(target.player_id(), None);
    assert_eq!(target.uuid(), None);
    let player_ref = EntityRef::from(player);
    assert_eq!(player_ref.player_id(), Some(player));
    assert_eq!(player_ref.uuid(), Some(EntityUuid::new(player.as_u128())));

    let mut equipment = Equipment::new();
    assert!(equipment.is_empty());
    equipment.set(
        EquipmentSlot::Hand,
        Some(ItemStack::new(MaterialId::minecraft("stick")?, 1)?),
    );
    assert_eq!(equipment.len(), 1);
    assert!(equipment.get(EquipmentSlot::Hand).is_some());
    assert_eq!(equipment.iter().count(), 1);
    equipment.set(EquipmentSlot::Hand, None);
    assert!(equipment.get(EquipmentSlot::Hand).is_none());
    let _ = MountSlot::Saddle;
    let _ = MountSlot::Armor;

    let spawn = Location::at(world_id.clone(), 0.5, 64.9, 0.5);
    let entity_hit = world.ray_trace(spawn.clone(), Vec3::new(1.0, 0.0, 0.0), 10.0);
    assert!(entity_hit.is_some());
    assert!(
        world
            .ray_trace_blocks(spawn.clone(), Vec3::new(1.0, 0.0, 0.0), 10.0)
            .is_none()
    );
    assert!(world.remove_entity(entity_id));
    world.set_block(
        BlockPos::new(5, 64, 0),
        BlockState::new(MaterialId::minecraft("stone")?),
    )?;
    let hit = world.ray_trace(spawn.clone(), Vec3::new(1.0, 0.0, 0.0), 10.0);
    let Some(hit) = hit else {
        return Err(SdkError::InvalidArgument("expected a hit".to_owned()));
    };
    assert!(hit.block.is_some());
    assert!(hit.entity.is_none());
    let block_hit = RayTraceHit::block(
        BlockPos::new(5, 64, 0),
        Location::at(world_id.clone(), 5.0, 64.5, 0.5),
        BlockFace::West,
        BlockState::new(MaterialId::minecraft("stone")?),
    );
    assert_eq!(block_hit.block_pos, BlockPos::new(5, 64, 0));
    assert_eq!(block_hit.hit_location.world, world_id);
    assert_eq!(block_hit.face, BlockFace::West);
    let entity_hit = RayTraceHit::entity(
        entity_id,
        BlockPos::new(4, 64, 0),
        block_hit.hit_location.clone(),
        BlockFace::West,
    );
    assert_eq!(entity_hit.entity, Some(entity_id));
    assert!(entity_hit.block.is_none());

    Ok(())
}

#[test]
fn nbt_and_pdc_6_0_surface() -> Result<(), Box<dyn std::error::Error>> {
    let mut compound = NbtCompound::new();
    assert!(compound.is_empty());
    assert_eq!(compound.len(), 0);
    assert!(compound.insert("byte", NbtValue::Byte(7)).is_none());
    compound.insert("short", NbtValue::Short(300));
    compound.insert("int", NbtValue::Int(-4));
    compound.insert("long", NbtValue::Long(9_000_000_000));
    compound.insert("float", NbtValue::Float(1.5));
    compound.insert("double", NbtValue::Double(2.25));
    compound.insert("string", NbtValue::String("hi".to_owned()));
    compound.insert("bytes", NbtValue::ByteArray(vec![1, -2]));
    compound.insert("ints", NbtValue::IntArray(vec![3, 4]));
    compound.insert("longs", NbtValue::LongArray(vec![5, 6]));
    compound.insert("list", NbtValue::List(vec![NbtValue::Int(1)]));
    let mut nested = NbtCompound::new();
    nested.insert("flag", NbtValue::Byte(1));
    compound.insert("compound", NbtValue::Compound(nested.clone()));

    assert_eq!(compound.get_byte("byte"), Some(7));
    assert_eq!(compound.get_short("short"), Some(300));
    assert_eq!(compound.get_int("int"), Some(-4));
    assert_eq!(compound.get_long("long"), Some(9_000_000_000));
    assert_eq!(compound.get_float("float"), Some(1.5));
    assert_eq!(compound.get_double("double"), Some(2.25));
    assert_eq!(compound.get_string("string"), Some("hi"));
    assert_eq!(compound.get_byte_array("bytes"), Some(&[1, -2][..]));
    assert_eq!(compound.get_int_array("ints"), Some(&[3, 4][..]));
    assert_eq!(compound.get_long_array("longs"), Some(&[5, 6][..]));
    assert!(compound.get_list("list").is_some());
    assert_eq!(compound.get_compound("compound"), Some(&nested));
    assert!(compound.contains_key("byte"));
    assert_eq!(compound.get("int"), Some(&NbtValue::Int(-4)));
    if let Some(value) = compound.get_mut("int") {
        *value = NbtValue::Int(-5);
    }
    assert_eq!(compound.get_int("int"), Some(-5));
    assert_eq!(compound.iter().count(), compound.keys().count());
    assert_eq!(compound.values().count(), compound.len());
    assert_eq!(compound.remove("short"), Some(NbtValue::Short(300)));
    assert_eq!(
        NbtValue::Compound(nested).as_compound().map(|_| 10),
        Some(10)
    );
    assert_eq!(NbtValue::Int(1).tag_id(), 3);
    assert!(NbtValue::Int(1).as_compound().is_none());

    let bytes = compound.to_bytes()?;
    assert_eq!(NbtCompound::from_bytes(&bytes)?, compound);
    let value_bytes = NbtValue::String("x".to_owned()).to_bytes()?;
    assert_eq!(
        NbtValue::from_bytes(&value_bytes)?,
        NbtValue::String("x".to_owned())
    );
    assert!(matches!(
        NbtValue::from_bytes(&[]),
        Err(NbtError::Truncated { .. })
    ));
    compound.clear();
    assert!(compound.is_empty());

    let key = NamespacedKey::new("sunrise", "smoke")?;
    let mut pdc = PersistentDataContainer::new();
    pdc.set(key.clone(), PdcValue::String("value".to_owned()));
    let mut nested_pdc = PersistentDataContainer::new();
    nested_pdc.set(key.clone(), PdcValue::Int(3));
    pdc.set(
        NamespacedKey::new("sunrise", "nested")?,
        PdcValue::Container(nested_pdc),
    );
    let nbt = pdc.to_nbt();
    assert_eq!(PersistentDataContainer::from_nbt(&nbt), pdc);
    let pdc_bytes = pdc.to_bytes()?;
    assert_eq!(PersistentDataContainer::from_bytes(&pdc_bytes)?, pdc);
    assert_eq!(PdcValue::Int(1).to_nbt(), NbtValue::Int(1));
    assert_eq!(
        PdcValue::from_nbt(&NbtValue::Int(1)),
        Some(PdcValue::Int(1))
    );
    assert_eq!(PdcValue::from_nbt(&NbtValue::List(Vec::new())), None);
    assert!(pdc.has(&key));
    Ok(())
}

#[test]
fn batch_surface_round_trips_through_the_reference_host() -> SdkResult<()> {
    let world_id = WorldId::new("overworld")?;
    let region = BatchRegion::new(
        world_id.clone(),
        BlockPos::new(0, 64, 0),
        BlockPos::new(2, 64, 0),
    )?;
    assert_eq!(region.world(), &world_id);
    assert!(region.contains(BlockPos::new(1, 64, 0)));
    assert!(region.overlaps(&region));
    let other_world = BatchRegion::new(
        WorldId::new("nether")?,
        BlockPos::new(0, 64, 0),
        BlockPos::new(2, 64, 0),
    )?;
    assert!(!region.overlaps(&other_world));

    let mut owner_host = LiveServerHost::new();
    let owner = owner_host.plugin_context("smoke").batch_owner();
    assert_eq!(owner.plugin_name(), "smoke");
    let owner_clone = owner.clone();

    let mut host = ReferenceBatchHost::new();
    let _ = host.host();
    let _ = host.host_mut();
    let mut mock_world = MockWorld::new(world_id.clone());
    mock_world.load_chunk(ChunkPos::new(0, 0));
    host.host_mut().server_mut().add_world(mock_world);
    assert_eq!(capabilities(&mut host), vec!["batch", "chunk_world"]);
    assert!(!host.event_bus().has_batch_listeners());

    let mut options = BatchOptions::default();
    options.replace_block_entities = false;
    options.max_entries = Some(8);
    options.per_block_veto = false;
    let mut handle = host.open_batch(&owner_clone, region.clone(), options.clone())?;
    assert_eq!(handle.region(), &region);
    assert!(handle.is_empty());
    let stone = BlockState::new(MaterialId::minecraft("stone")?);
    handle.set_block(BlockPos::new(1, 64, 0), stone.clone())?;
    assert_eq!(handle.len(), 1);
    let report = host.flush_batch(&owner_clone, handle)?;
    assert_eq!(report.applied, 1);
    assert_eq!(report.unchanged, 0);
    assert_eq!(report.block_entities_replaced, 0);
    let _ = report.elapsed;

    let mut taken = host.open_batch(&owner, region.clone(), BatchOptions::default())?;
    taken.set_block(BlockPos::new(0, 64, 0), stone.clone())?;
    let blocks = taken.take_blocks();
    assert_eq!(blocks.len(), 1);

    let mut pending = host.open_batch(&owner, region.clone(), BatchOptions::default())?;
    pending.set_block(BlockPos::new(2, 64, 0), stone.clone())?;
    assert_eq!(host.revoke_batches(&owner), 1);
    assert!(host.flush_batch(&owner, pending).is_err());

    let old = BlockState::air();
    let pos = BlockPos::new(1, 64, 0);
    let diff = BatchDiff::new(vec![(pos, 0, 1)], vec![old.clone(), stone.clone()]);
    assert_eq!(diff.len(), 1);
    assert!(!diff.is_empty());
    assert!(diff.contains(pos));
    let mut event = BatchEvent::new(world_id.clone(), region.clone(), "smoke", Arc::new(diff));
    assert_eq!(event.world(), &world_id);
    assert_eq!(event.region(), &region);
    assert_eq!(event.owner(), "smoke");
    assert_eq!(event.len(), 1);
    assert!(!event.is_empty());
    let mut changes: BatchChanges<'_> = event.iter();
    assert_eq!(changes.len(), 1);
    let change: BatchChange<'_> = match changes.next() {
        Some(change) => change,
        None => return Err(SdkError::InvalidArgument("missing change".to_owned())),
    };
    assert_eq!(change.0, pos);
    event.veto(pos)?;
    assert_eq!(event.vetoed(), 1);
    assert_eq!(event.vetoed_positions(), &[pos]);
    assert!(event.is_cancelled());
    assert_eq!(host.revoke_batches(&owner_clone), 0);

    let mut clean_event = BatchEvent::new(
        world_id.clone(),
        region.clone(),
        "smoke",
        Arc::new(BatchDiff::new(
            vec![(pos, 0, 1)],
            vec![old.clone(), stone.clone()],
        )),
    );
    dispatch_batch(&mut host, &mut clean_event, false)?;

    type Delivery = (WorldId, BlockPos, BlockState, BlockState);
    let deliveries: Arc<Mutex<Vec<Delivery>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&deliveries);
    let mut ctx = host.host_mut().plugin_context("smoke");
    let event_owner = ctx.event_owner();
    let fresh_owner = ctx.batch_owner();
    ctx.server().event_bus().subscribe_block_changes(
        event_owner,
        region.clone(),
        EventPriority::High,
        move |change: &mut BlockChangeEvent, _server| {
            assert!(!change.is_cancelled());
            if let Ok(mut guard) = seen.lock() {
                guard.push((
                    change.world().clone(),
                    change.pos(),
                    change.old().clone(),
                    change.new().clone(),
                ));
            }
        },
    );
    #[allow(clippy::drop_non_drop)]
    drop(ctx);
    assert!(host.event_bus().has_batch_listeners());

    let mut veto_options = BatchOptions::default();
    veto_options.per_block_veto = true;
    let mut handle = host.open_batch(&fresh_owner, region.clone(), veto_options)?;
    handle.set_block(BlockPos::new(2, 64, 0), stone.clone())?;
    let report = host.flush_batch(&fresh_owner, handle)?;
    assert_eq!(report.applied, 1);
    assert_eq!(deliveries.lock().map(|guard| guard.len()).unwrap_or(0), 1);

    let Some(batch_host) = host.batch_host() else {
        return Err(SdkError::Unsupported(
            "host has no batch accessor".to_owned(),
        ));
    };
    let region2 = BatchRegion::new(
        world_id,
        BlockPos::new(10, 64, 10),
        BlockPos::new(10, 64, 10),
    )?;
    let empty = batch_host.open_batch(&fresh_owner, region2.clone(), BatchOptions::default())?;
    let report = batch_host.flush_batch(&fresh_owner, empty)?;
    assert_eq!(report.applied, 0);
    assert_eq!(batch_host.revoke_batches(&fresh_owner), 0);

    Ok(())
}
