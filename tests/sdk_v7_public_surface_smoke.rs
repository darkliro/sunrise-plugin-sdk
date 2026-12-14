use std::collections::BTreeMap;
use std::time::Duration;

use sunrise_plugin_sdk::capabilities::{BatchOwner, capabilities};
use sunrise_plugin_sdk::chunk_world::{
    ChunkTicketOwner, DEFAULT_CHUNK_GEN_TICK_BUDGET, DEFAULT_GLOBAL_TICKET_CAP,
    DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD, DEFAULT_MAX_QUEUED_PREGEN_JOBS,
    DEFAULT_MAX_TICKETS_PER_PLUGIN,
};
use sunrise_plugin_sdk::display::{DisplayOwner, TICKS_PER_SECOND};
use sunrise_plugin_sdk::folia::FoliaOwner;
use sunrise_plugin_sdk::inventory::InventoryAction;
use sunrise_plugin_sdk::inventory_tx::InventoryTxOwner;
use sunrise_plugin_sdk::network::NetworkOwner;
use sunrise_plugin_sdk::prelude::*;
use sunrise_plugin_sdk::scheduler::SchedulerOwner;

#[test]
fn prelude_exposes_the_v7_public_surface() -> SdkResult<()> {
    assert_eq!(CURRENT_API_VERSION, ApiVersion::new(7, 0));
    assert_eq!(
        PluginMeta::new("smoke", "1.0.0")
            .with_api_version(ApiVersion::new(7, 0))
            .api_version,
        Some(ApiVersion::new(7, 0))
    );
    assert_eq!(DEFAULT_MAX_TICKETS_PER_PLUGIN, 256);
    assert_eq!(DEFAULT_GLOBAL_TICKET_CAP, 4096);
    assert_eq!(DEFAULT_CHUNK_GEN_TICK_BUDGET, 8);
    assert_eq!(DEFAULT_MAX_QUEUED_PREGEN_JOBS, 8);
    assert_eq!(DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD, 1024);
    assert_eq!(TICKS_PER_SECOND, 20);

    let budget = TickBudget::new(Duration::from_millis(2), Duration::from_millis(5));
    assert_eq!(budget.soft(), TickBudget::DEFAULT_SOFT);
    assert_eq!(budget.hard(), TickBudget::DEFAULT_HARD);
    let mut scheduler = TestScheduler::new();
    scheduler.set_tick_budget(budget);
    assert_eq!(scheduler.tick_budget(), budget);
    let telemetry: TickBudgetTelemetry = scheduler.tick_budget_telemetry("smoke");
    assert_eq!(telemetry.skipped_tasks, 0);
    assert!(!scheduler.is_over_budget("smoke"));

    let schedule_error = ScheduleError::OwnerRevoked;
    assert_eq!(
        SdkError::from(schedule_error.clone()),
        SdkError::Schedule(schedule_error)
    );
    assert!(matches!(
        SdkError::Schedule(ScheduleError::QueueFull { pending: 1, cap: 1 }),
        SdkError::Schedule(_)
    ));
    assert_eq!(TickPhase::default(), TickPhase::Idle);
    assert_ne!(TickPhase::Tick, TickPhase::PostTick);

    let _ = ConfigValue::from("text");
    assert_eq!(ConfigValue::from(true), ConfigValue::Bool(true));
    assert_eq!(ConfigValue::from(7_i64), ConfigValue::I64(7));
    assert_eq!(ConfigValue::from(1.5_f64), ConfigValue::F64(1.5));
    let store = MemoryConfigStore::new();
    assert!(store.add_default("typed/bool", ConfigValue::Bool(true))?);
    assert!(!store.add_default("typed/bool", ConfigValue::Bool(false))?);
    store.set("typed/name", ConfigValue::from("sunrise"))?;
    assert_eq!(store.get_string("typed/name")?, Some("sunrise".to_owned()));
    assert_eq!(store.get_bool("typed/bool")?, Some(true));
    assert_eq!(
        store.get_keys("typed")?,
        vec!["bool".to_owned(), "name".to_owned()]
    );
    assert!(matches!(
        store.get_i64("typed/name"),
        Err(SdkError::ConfigError(_))
    ));
    let scoped = ScopedConfigStore::new(&store, "plugin");
    scoped.set("typed/count", ConfigValue::I64(3))?;
    assert_eq!(scoped.get_i64("typed/count")?, Some(3));
    assert_eq!(scoped.get_keys("typed")?, vec!["count".to_owned()]);

    let root = std::env::temp_dir().join(format!("sunrise-sdk-v7-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let file_store = FileConfigStore::new(&root);
    file_store.set("typed/ratio", ConfigValue::F64(0.5))?;
    assert_eq!(file_store.get_f64("typed/ratio")?, Some(0.5));
    assert_eq!(file_store.get_keys("typed")?, vec!["ratio".to_owned()]);
    let _ = std::fs::remove_dir_all(&root);

    Ok(())
}

#[test]
fn owned_tokens_are_stage_seven_and_not_in_prelude() -> SdkResult<()> {
    fn assert_owned<T: Clone + Send + Sync + 'static>() {}
    assert_owned::<BatchOwner>();
    assert_owned::<ChunkTicketOwner>();
    assert_owned::<DisplayOwner>();
    assert_owned::<FoliaOwner>();
    assert_owned::<InventoryTxOwner>();
    assert_owned::<NetworkOwner>();
    assert_owned::<SchedulerOwner>();

    let mut host = LiveServerHost::new();
    let (
        scheduler_owner,
        folia_owner,
        batch_owner,
        chunk_owner,
        display_owner,
        tx_owner,
        network_owner,
    ) = {
        let ctx = host.plugin_context("smoke");
        (
            ctx.scheduler_owner(),
            ctx.folia_owner(),
            ctx.batch_owner(),
            ctx.chunk_ticket_owner(),
            ctx.display_owner(),
            ctx.inventory_tx_owner(),
            ctx.network_owner(),
        )
    };
    let generation = scheduler_owner.generation();
    assert_eq!(scheduler_owner.plugin_name(), "smoke");
    assert_eq!(folia_owner.generation(), generation);
    assert_eq!(batch_owner.plugin_name(), "smoke");
    assert_eq!(chunk_owner.generation(), generation);
    assert_eq!(display_owner.plugin_name(), "smoke");
    assert_eq!(tx_owner.generation(), generation);
    assert_eq!(network_owner.plugin_name(), "smoke");
    assert!(owner_generation_ceiling() >= generation);

    assert!(ServerContext::chunk_world_host(&mut host).is_some());
    assert!(ServerContext::display_host(&mut host).is_none());
    assert!(ServerContext::inventory_tx_host(&mut host).is_none());
    assert!(ServerContext::network_host(&mut host).is_none());
    assert!(ServerContext::is_primary_thread(&host));
    assert_eq!(ServerContext::tick_phase(&host), TickPhase::Idle);
    assert!(capabilities(&mut host).contains(&"chunk_world"));

    Ok(())
}

#[test]
fn chunk_world_and_chunk_event_surface() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let owner = {
        let ctx = host.plugin_context("chunky");
        ctx.chunk_ticket_owner()
    };
    let world = WorldId::new("mining")?;
    let uuid = WorldUuid::new(0x1234);
    let mut options = WorldCreateOptions::new();
    options.generator = Some("flat".to_owned());
    options.seed = Some(42);
    options.uuid = Some(uuid);

    let mut engine = ChunkWorldEngine::new();
    engine.insert_world(MockWorld::new(WorldId::new("overworld")?))?;
    assert_eq!(
        engine.config().max_tickets_per_plugin,
        DEFAULT_MAX_TICKETS_PER_PLUGIN
    );
    assert_eq!(
        ChunkWorldConfig::new().global_ticket_cap,
        DEFAULT_GLOBAL_TICKET_CAP
    );
    assert_eq!(
        ChunkWorldHost::create_world(&mut engine, &owner, &world, options)?,
        uuid
    );
    assert!(engine.is_world_loaded(&world));
    assert_eq!(ChunkWorldHost::world_uuid(&engine, &world), Some(uuid));
    assert_eq!(
        ChunkWorldHost::world_id_by_uuid(&engine, &uuid),
        Some(world.clone())
    );
    assert_eq!(
        (engine.world_generator(&world), engine.world_seed(&world)),
        (Some("flat"), Some(42))
    );
    assert!(ChunkWorldHost::with_world_by_uuid(
        &mut engine,
        &uuid,
        &mut |w| {
            assert_eq!(
                w.id(),
                &WorldId::new("mining").unwrap_or_else(|_| unreachable!())
            );
        }
    ));

    let chunk = ChunkPos::new(1, -2);
    let ticket = ChunkWorldHost::add_chunk_ticket(&mut engine, &owner, &world, chunk)?;
    assert_eq!(ChunkWorldHost::ticket_count(&engine, &owner), 1);
    assert!(ChunkWorldHost::is_chunk_generated(&engine, &world, chunk));
    assert_eq!(ChunkWorldHost::loaded_chunks(&engine, &world), vec![chunk]);
    ChunkWorldHost::remove_chunk_ticket(&mut engine, &owner, ticket)?;

    let request = PregenRequest::new(world.clone(), chunk, chunk)?;
    let job: PregenJobId = ChunkWorldHost::start_pregen(&mut engine, &owner, request)?;
    assert!(ChunkWorldHost::pregen_status(&engine, job).is_some());
    let report: PregenTickReport = engine.tick_pregen();
    assert_eq!(report.budget, DEFAULT_CHUNK_GEN_TICK_BUDGET);
    assert!(report.completed_jobs.contains(&job));
    assert!(matches!(
        ChunkWorldHost::pregen_status(&engine, job),
        Some(PregenStatus::Completed)
    ));
    assert_eq!(engine.stored_world_ids(), Vec::<WorldId>::new());
    assert!(engine.world_ids().contains(&world));
    assert!(engine.world_ids().contains(&WorldId::new("overworld")?));

    let player = PlayerId::new(5);
    engine.add_player(player, Location::at(world.clone(), 0.0, 64.0, 0.0));
    assert_eq!(engine.players_in_world(&world), vec![player]);
    assert!(engine.player_location(player).is_some());
    assert!(ChunkWorldHost::unload_world(&mut engine, &owner, &world)?);
    assert_eq!(engine.evacuated_player_count(), 1);
    assert!(engine.stored_world_ids().contains(&world));
    assert_eq!(
        ChunkWorldHost::load_world(&mut engine, &owner, &world)?,
        uuid
    );
    assert!(ChunkWorldHost::delete_world(&mut engine, &owner, &world)?);
    assert_eq!(engine.revoke_tickets("chunky"), 0);
    let _ = ChunkWorldHost::cleanup_plugin(&mut engine, "chunky");

    let load = ChunkLoadEvent::new(world.clone(), chunk, true);
    let unload = ChunkUnloadEvent::new(world.clone(), chunk, true);
    let populate = ChunkPopulateEvent::new(world, chunk);
    assert!(load.is_new_chunk && unload.save_chunk && populate.chunk == chunk);

    Ok(())
}

#[test]
fn display_surface() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let owner = {
        let ctx = host.plugin_context("hud");
        ctx.display_owner()
    };
    let player = PlayerId::new(9);
    let mut engine = DisplayEngine::with_budget(PacketBudget::new());
    assert_eq!(engine.budget().max_sidebar_lines, 15);
    assert_eq!(engine.pending_updates(), 0);
    assert_eq!(engine.bytes_used_in_window(), 0);

    let sidebar: SidebarHandle = engine.set_sidebar(
        &owner,
        player,
        &Component::text("Board"),
        &[Component::text("Line")],
    )?;
    assert_eq!(engine.active_sidebar(player), Some(sidebar));
    assert!(engine.sidebar_title(sidebar).is_some());
    assert_eq!(
        engine.sidebar_lines(sidebar).map(<[Component]>::len),
        Some(1)
    );
    engine.update_sidebar(
        &owner,
        sidebar,
        &Component::text("Board 2"),
        &[Component::text("A")],
    )?;
    assert!(matches!(
        engine.packets().first(),
        Some(DisplayPacket::Sidebar { .. })
    ));
    let _ = engine.take_packets();

    let team = TeamSpec::new("blue");
    assert_eq!(team.sort_order, TeamSortOrder::Ascending);
    engine.set_team(&owner, team)?;
    assert_eq!(engine.team_owner("blue"), Some("hud"));
    assert!(engine.team("blue").is_some());
    engine.remove_team(&owner, "blue")?;

    let bar = BossBar::new(
        Component::text("Boss"),
        BossBarColor::Red,
        BossBarStyle::Progress,
        0.5,
    )?;
    let handle: BossBarHandle = engine.create_boss_bar(&owner, &bar)?;
    assert!(engine.boss_bar(handle).is_some());
    assert_eq!(engine.boss_bar_owner(handle), Some("hud"));
    engine.update_boss_bar(&owner, handle, &bar)?;
    engine.show_boss_bar(player, &bar)?;
    assert!(engine.player_boss_bar(player).is_some());
    engine.remove_boss_bar(&owner, handle)?;
    engine.remove_sidebar(&owner, sidebar)?;

    engine.tick();
    engine.advance_ticks(2);
    engine.flush();
    assert!(engine.cleanup_player(player) >= 1);
    let _ = engine.cleanup_plugin("hud");

    Ok(())
}

#[test]
fn network_surface() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let owner = {
        let ctx = host.plugin_context("proxy");
        ctx.network_owner()
    };
    let player = PlayerId::new(11);
    let mut network = NetworkEngine::new();
    network.register_channel(&owner, "proxy:main")?;
    assert_eq!(network.channel_owner("proxy:main"), Some("proxy"));
    assert!(network.is_channel_registered("proxy:main"));
    assert_eq!(network.registered_channels(), vec!["proxy:main".to_owned()]);
    assert_eq!(network.channels_for("proxy"), vec!["proxy:main".to_owned()]);

    network.send_plugin_message(&owner, player, "proxy:main", b"payload")?;
    let message: PluginMessage = network
        .take_sent_messages()
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(message.channel, "proxy:main");
    assert_eq!(message.player, player);
    assert_eq!(message.plugin, "proxy");

    network.transfer_player(&owner, player, "lobby")?;
    let transfer: PlayerTransfer = network
        .take_transfers()
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(transfer.host, "lobby");
    assert_eq!(transfer.plugin, "proxy");
    assert!(network.transfers().is_empty());
    network.unregister_channel(&owner, "proxy:main")?;
    network.register_channel(&owner, "proxy:main")?;
    assert_eq!(network.unregister_plugin_channels("proxy"), 1);

    Ok(())
}

#[test]
fn inventory_transaction_surface() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let owner = {
        let ctx = host.plugin_context("shop");
        ctx.inventory_tx_owner()
    };
    let world = WorldUuid::new(77);
    let pos = BlockPos::new(1, 64, 2);
    let mut engine = InventoryTxEngine::new();
    let container = InventoryRef::Container(world, pos);
    let secondary = InventoryRef::Container(world, BlockPos::new(2, 64, 2));
    engine.register_double_chest(world, pos, BlockPos::new(2, 64, 2));
    assert_eq!(engine.canonical_inventory(secondary), container);

    let diamond = ItemStack::new(MaterialId::minecraft("diamond")?, 5)?;
    let from = InventorySlot::new(InventoryRef::Player(PlayerId::new(1)), 0);
    let to = InventorySlot::new(InventoryRef::Player(PlayerId::new(2)), 0);
    engine.set_item(from, Some(diamond.clone()));
    assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(5));

    assert!(engine.enter_dispatch().is_ok());
    assert_eq!(engine.dispatch_depth(), 1);
    engine.exit_dispatch();
    engine.set_dispatch_depth(2);
    assert_eq!(engine.dispatch_depth(), 2);
    engine.set_dispatch_depth(0);
    engine.begin_drag_event(PlayerId::new(1), &[from, to]);
    let _ = engine.end_drag_event();
    engine.begin_click_event(PlayerId::new(1), &[from]);
    let _ = engine.end_click_event();
    assert!(!engine.take_click_suppressed());
    assert!(engine.locked_inventories().is_empty());

    engine.invalidate(container);
    assert!(engine.is_stale(container));
    engine.restore(container);
    assert!(!engine.is_stale(container));
    let _ = engine.on_block_change(world, pos);
    let _ = engine.on_container_unload(world, pos);
    let _ = engine.on_world_unload(world);
    let _ = engine.on_entity_death(EntityId::new(4));
    let _ = engine.on_player_death(PlayerId::new(3));
    engine.on_player_join(PlayerId::new(3));
    let _ = engine.on_player_quit(PlayerId::new(3));
    engine.on_player_join(PlayerId::new(3));
    engine.set_panic_on_commit(false);

    let mut tx: Box<dyn InventoryTx> = engine
        .begin_transaction(&owner)
        .map_err(|error| SdkError::PluginError(error.to_string()))?;
    tx.reserve(&[from, to])
        .map_err(|error| SdkError::PluginError(error.to_string()))?;
    assert_eq!(engine.transaction_count(&owner), 1);
    tx.transfer(from, to, 2)
        .map_err(|error| SdkError::PluginError(error.to_string()))?;
    tx.commit()
        .map_err(|error| SdkError::PluginError(error.to_string()))?;
    assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(3));
    assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(2));
    assert_eq!(engine.open_transaction_count(), 0);
    assert_eq!(engine.abort_plugin_transactions("shop"), 0);
    let _ = engine.on_player_disconnect(PlayerId::new(1));
    for error in [
        TxError::TxConflict,
        TxError::OwnerRevoked,
        TxError::StaleInventory,
        TxError::InsufficientItems,
        TxError::CapacityExceeded,
    ] {
        assert!(!error.to_string().is_empty());
    }

    Ok(())
}

#[test]
fn world_uuid_player_lookup_and_entity_surface() -> SdkResult<()> {
    let raw = 0x550e_8400_e29b_41d4_a716_4466_5544_0000_u128;
    let uuid = WorldUuid::new(raw);
    assert_eq!(uuid.as_u128(), raw);
    assert_eq!(uuid.to_bytes().len(), 16);
    assert_eq!(WorldUuid::from_bytes(uuid.to_bytes()), uuid);
    assert_eq!(WorldUuid::from(raw), uuid);
    assert_eq!(uuid.to_string(), "550e8400-e29b-41d4-a716-446655440000");
    assert_eq!(
        "550e8400e29b41d4a716446655440000".parse::<WorldUuid>()?,
        uuid
    );
    let world_id = WorldId::new("overworld")?;
    assert_eq!(
        WorldUuid::for_world_id(&world_id),
        WorldUuid::for_world_id(&world_id)
    );

    let player = PlayerId::new(42);
    let mut world = MockWorld::new(world_id.clone()).with_uuid(uuid);
    let entity = world.spawn_player_entity(
        player,
        NamespacedKey::minecraft("player")?,
        Location::at(world_id, 0.0, 64.0, 0.0),
    )?;
    assert_eq!(World::uuid(&world), uuid);
    let mut host = LiveServerHost::new();
    host.server_mut().add_world(world);
    assert_eq!(ServerContext::player_by_entity(&host, entity), Some(player));
    assert_eq!(
        ServerContext::player_by_entity(&host, EntityId::new(999)),
        None
    );

    let mut mock_player = MockPlayer::new(
        PlayerId::new(43),
        "Alex",
        Location::at(WorldId::new("overworld")?, 0.0, 64.0, 0.0),
    );
    let sword = ItemStack::new(MaterialId::minecraft("diamond_sword")?, 1)?;
    mock_player.set_held_item_slot(4)?;
    mock_player.set_main_hand(Some(sword.clone()))?;
    assert_eq!(mock_player.held_item_slot(), 4);
    assert_eq!(mock_player.main_hand(), Some(&sword));
    mock_player.set_helmet(Some(sword.clone()))?;
    assert_eq!(mock_player.helmet(), Some(&sword));
    assert_eq!(mock_player.armor_contents().len(), 4);
    mock_player.set_armor_contents(vec![None, None, None, Some(sword)])?;
    mock_player.set_off_hand(None)?;
    mock_player.set_chestplate(None)?;
    mock_player.set_leggings(None)?;
    mock_player.set_boots(None)?;

    let mut mock_world = MockWorld::new(WorldId::new("flags")?);
    let id = World::spawn_entity(
        &mut mock_world,
        NamespacedKey::minecraft("zombie")?,
        Location::at(WorldId::new("flags")?, 0.0, 64.0, 0.0),
    )?;
    assert!(mock_world.with_entity(id, &mut |entity| {
        entity.set_glowing(true);
        entity.set_invulnerable(true);
        entity.set_silent(true);
        entity.set_gravity(false);
        entity.set_custom_name_visible(false);
        entity.set_persistent(false);
        assert!(entity.is_glowing());
        assert!(entity.is_invulnerable());
        assert!(entity.is_silent());
        assert!(!entity.has_gravity());
        assert!(!entity.is_custom_name_visible());
        assert!(!entity.is_persistent());
    }));

    fn projectile_shooter<P: Projectile>(projectile: &P) -> Option<EntityId> {
        projectile.shooter()
    }
    let _ = projectile_shooter::<DummyProjectile>;

    Ok(())
}

struct DummyProjectile;

impl Entity for DummyProjectile {
    fn entity_id(&self) -> EntityId {
        EntityId::new(0)
    }

    fn entity_uuid(&self) -> EntityUuid {
        EntityUuid::new(0)
    }

    fn kind(&self) -> &NamespacedKey {
        unreachable!("only the trait bound is exercised")
    }

    fn location(&self) -> Location {
        unreachable!("only the trait bound is exercised")
    }

    fn velocity(&self) -> Vec3 {
        Vec3::default()
    }

    fn set_velocity(&mut self, _velocity: Vec3) -> SdkResult<()> {
        Ok(())
    }

    fn teleport(&mut self, _dest: Location) -> SdkResult<()> {
        Ok(())
    }

    fn is_dead(&self) -> bool {
        true
    }

    fn remove(&mut self) {}

    fn is_on_ground(&self) -> bool {
        false
    }

    fn fire_ticks(&self) -> i32 {
        0
    }

    fn freeze_ticks(&self) -> i32 {
        0
    }

    fn custom_name(&self) -> Option<&Component> {
        None
    }

    fn pdc(&self) -> &PersistentDataContainer {
        unreachable!("only the trait bound is exercised")
    }

    fn pdc_mut(&mut self) -> &mut PersistentDataContainer {
        unreachable!("only the trait bound is exercised")
    }
}

impl Projectile for DummyProjectile {
    fn shooter(&self) -> Option<EntityId> {
        None
    }
}

#[test]
fn inventory_drag_and_interact_events_are_exported() -> SdkResult<()> {
    let player = PlayerId::new(1);
    let mut drag = InventoryDragEvent {
        player,
        inventory_id: InventoryId::new(1),
        inventory_kind: InventoryKind::Chest(1),
        holder: None,
        old_cursor: ItemStack::new(MaterialId::minecraft("stone")?, 1)?,
        cursor: None,
        new_items: BTreeMap::new(),
        cancelled: false,
    };
    assert!(!drag.is_cancelled());
    drag.set_cancelled(true);
    assert!(drag.is_cancelled());

    let mut interact = InventoryInteractEvent {
        player,
        inventory_id: InventoryId::new(1),
        inventory_kind: InventoryKind::Chest(1),
        holder: None,
        title: None,
        clicked_section: None,
        slot: 0,
        raw_slot: 0,
        action: InventoryAction::PickupAll,
        cancelled: false,
    };
    assert!(!interact.is_cancelled());
    interact.set_cancelled(true);
    assert!(interact.is_cancelled());
    Ok(())
}
