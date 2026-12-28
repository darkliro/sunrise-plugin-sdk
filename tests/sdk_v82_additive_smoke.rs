use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::plugin::{ApiVersion, CURRENT_API_VERSION};
use sunrise_plugin_sdk::prelude::*;
use sunrise_plugin_sdk::server::ServerContext;

fn assert_owned<T: Clone + Send + Sync + 'static>() {}
fn assert_object_safe<T: ?Sized>() {}

#[test]
fn v82_surface_defaults_none_and_keeps_v80_api() -> SdkResult<()> {
    assert_eq!(CURRENT_API_VERSION, ApiVersion::new(8, 0));
    assert_eq!(
        PluginMeta::new("smoke", "1.0.0")
            .with_api_version(ApiVersion::new(8, 0))
            .api_version,
        Some(ApiVersion::new(8, 0))
    );

    let mut host = LiveServerHost::new();
    assert!(host.server_metrics_host().is_none());
    assert!(host.world_snapshot_host().is_none());
    assert!(host.world_lifecycle_host().is_none());
    assert!(host.registry_lookup().is_none());
    assert!(host.chat_delivery_host().is_none());
    assert!(host.escrow_host().is_none());
    assert!(host.player_profile_host().is_none());
    assert!(host.actor_provenance_host().is_none());
    assert!(host.fault_governor().is_none());
    assert!(host.audit_sink().is_none());
    assert!(host.admin_console_host().is_none());
    assert!(capabilities(&mut host).contains(&"chunk_world"));

    assert_owned::<SnapshotOwner>();
    let ctx = host.plugin_context("smoke");
    let owner = ctx.snapshot_owner();
    assert_eq!(owner.plugin_name(), "smoke");

    assert_object_safe::<dyn ServerMetricsHost>();
    assert_object_safe::<dyn WorldSnapshotHost>();
    assert_object_safe::<dyn WorldLifecycleHost>();
    assert_object_safe::<dyn RegistryLookup>();
    assert_object_safe::<dyn ChatDeliveryHost>();
    assert_object_safe::<dyn EscrowHost>();
    assert_object_safe::<dyn PlayerProfileHost>();
    assert_object_safe::<dyn ActorProvenanceHost>();
    assert_object_safe::<dyn FaultGovernor>();
    assert_object_safe::<dyn AuditSink>();
    assert_object_safe::<dyn AdminConsoleHost>();
    Ok(())
}

#[test]
fn v82_metrics_world_and_catalog_contracts() -> SdkResult<()> {
    let world = WorldId::new("overworld")?;
    let phase = TickPhaseSample::new(TickPhaseKind::from_phase(TickPhase::Tick), 1_000);
    let sample = ServerTickSample::new(7, 2_000, vec![phase]);
    assert_eq!(sample.duration_nanos, 2_000);
    let stats = TickStats::new(10, 1_500, 900, 2_500, 1_400, 2_100, 2_400);
    assert_eq!(stats.total_nanos, 15_000);
    let memory = MemoryStats::new(1024, 2048, 4096, 512, 3, 15);
    assert_eq!(memory.heap_used_bytes, 1024);
    let census = ChunkCensus::new(25, 4, 50, 9);
    let world_census = WorldCensus::new(vec![WorldCensusEntry::new(world.clone(), census)]);
    assert_eq!(world_census.total_loaded_chunks(), 25);
    assert_eq!(world_census.total_entities(), 50);
    assert_eq!(
        world_census.get(&world).map(|c| c.block_entity_count),
        Some(9)
    );

    let request = SnapshotRequest::new(
        world.clone(),
        "snapshots/overworld.tar.gz",
        SnapshotFormat::TarGz,
    )?;
    assert_eq!(request.format.extension(), "tar.gz");
    assert!(
        SnapshotRequest::new(world.clone(), "../escape.tar.gz", SnapshotFormat::TarGz).is_err()
    );
    let job = SnapshotJobId::new(3);
    let artifact = SnapshotArtifact::new(
        job,
        world.clone(),
        "snapshots/overworld.tar.gz",
        SnapshotFormat::TarGz,
        4096,
    );
    let result = SnapshotResult::new(job, SnapshotOutcome::Completed(artifact));
    assert!(result.is_completed());
    assert_eq!(result.artifact().map(|a| a.size_bytes), Some(4096));
    assert!(!SnapshotError::new("boom").to_string().is_empty());
    let spec = WorldSpec::new(world.clone())
        .with_seed(42)
        .with_generator("flat");
    assert_eq!(spec.seed, Some(42));
    let reset = ResetPlan::new(world).with_regenerate(false);
    assert!(!reset.regenerate);

    assert!(MobCategory::Hostile.is_mob());
    assert!(!MobCategory::Other.is_mob());
    Ok(())
}

#[test]
fn v82_item_entity_inventory_event_contracts() -> SdkResult<()> {
    let world = WorldId::new("overworld")?;
    let mut raw = NbtCompound::new();
    raw.insert("sunrise:data", NbtValue::Int(7));
    let stack = ItemStack::new(MaterialId::STONE, 4)?.with_raw_components(raw.clone());
    assert_eq!(stack.raw_components(), &raw);
    assert!(!stack.can_stack_with(&ItemStack::new(MaterialId::STONE, 1)?));

    let custom = Inventory::new(InventoryKind::Custom { size: 12 });
    assert_eq!(custom.size(), 12);

    let mut spawn = EntitySpawnEvent {
        entity_id: EntityId::new(1),
        entity_type: NamespacedKey::minecraft("zombie")?,
        location: Location::at(world.clone(), 0.0, 64.0, 0.0),
        loaded_from_disk: true,
        cancelled: false,
    };
    assert!(spawn.loaded_from_disk);
    spawn.set_cancelled(true);
    assert!(spawn.is_cancelled());

    let leave = EntityLeaveLevelEvent {
        entity_id: EntityId::new(1),
        world: world.clone(),
        cancelled: false,
    };
    assert_eq!(leave.world, world);

    let mut crafted = PrepareItemCraftEvent {
        player: PlayerId::new(1),
        recipe_key: None,
        result: None,
        is_repair: false,
        cancelled: false,
    };
    crafted.set_cancelled(true);
    assert!(crafted.is_cancelled());
    let mut smelt = FurnaceSmeltEvent {
        world: world.clone(),
        block: BlockPos::new(0, 64, 0),
        source: ItemStack::new(MaterialId::minecraft("raw_iron")?, 1)?,
        result: ItemStack::new(MaterialId::IRON_INGOT, 1)?,
        cancelled: false,
    };
    smelt.set_cancelled(true);
    let mut move_item = InventoryMoveItemEvent {
        world,
        source_kind: InventoryKind::Hopper,
        destination_kind: InventoryKind::Custom { size: 3 },
        item: ItemStack::new(MaterialId::IRON_INGOT, 1)?,
        source_holder: None,
        destination_holder: None,
        source_slot: Some(0),
        destination_slot: Some(0),
        cancelled: false,
    };
    move_item.set_cancelled(true);

    let mut knockback = KnockbackEvent::new(EntityId::new(2), Vec3::new(0.0, 0.4, 0.0))
        .with_attacker(EntityId::new(1))
        .with_source(ActionSource::player(PlayerId::new(1)));
    knockback.set_cancelled(true);
    let explosion = ExplosionKnockbackEvent::new(EntityId::new(2), Vec3::new(0.1, 0.2, 0.3));
    assert!(!explosion.is_cancelled());
    let velocity = PlayerVelocityEvent::new(PlayerId::new(1), Vec3::new(0.0, 1.0, 0.0));
    assert_eq!(velocity.player, PlayerId::new(1));
    let mut critical = CriticalHitEvent::new(EntityId::new(1), 5.0).with_target(EntityId::new(2));
    critical.set_cancelled(true);
    let sweep = SweepAttackEvent::new(PlayerId::new(1), 2.0).with_targets(vec![EntityId::new(2)]);
    assert_eq!(sweep.targets.len(), 1);
    Ok(())
}

#[test]
fn v82_smp_ops_admin_and_display_contracts() -> SdkResult<()> {
    let player = PlayerId::new(7);
    let delivery = ChatDelivery::new(vec![player], Component::text("hi"))
        .with_channel(ChatChannel::System)
        .with_sender(player);
    assert_eq!(delivery.recipients.len(), 1);
    assert!(EscrowState::Committed.is_final());
    let tx = EscrowTx::new(
        player,
        PlayerId::new(8),
        100,
        NamespacedKey::minecraft("diamond")?,
    )
    .with_memo("trade");
    assert_eq!(tx.amount, 100);
    let profile = PlayerProfile::new(player)
        .with_name("Alex")
        .with_property(ProfileProperty::new("textures", "abc").with_signature("sig"));
    assert_eq!(profile.textures(), Some("abc"));
    let provenance = ActorProvenance::new(ActionSource::Entity(EntityId::new(1)))
        .with_plugin("smoke")
        .with_detail("spawn");
    assert_eq!(provenance.plugin.as_deref(), Some("smoke"));

    assert_eq!(FaultKind::default(), FaultKind::Other);
    assert!(PluginHealth::new().is_healthy());
    let metrics = MetricSnapshot::new(10)
        .with_timestamp_millis(99)
        .with_metric("tps", 20.0);
    assert_eq!(metrics.get("tps"), Some(20.0));
    let audit = AuditRecord::new("smoke", "console", "reload").with_target("world");
    assert!(audit.success);
    assert!(!DrainPhase::Draining.is_terminal());
    let contract =
        ServiceContract::new("economy", "sunrise-economy").with_api_version(ApiVersion::new(8, 0));
    let plan = LoadPlan::new()
        .with_order(vec!["economy".to_owned()])
        .with_contracts(vec![contract]);
    assert!(plan.is_clean());

    let action = PanelAction::new("ops", "apply", 4).with_payload("key", "value");
    assert_eq!(action.revision, 4);
    let evidence = EvidenceRef::new("log", "42").with_label("audit");
    let panel = PanelDescriptor::new("ops", Component::text("Ops"))
        .with_revision(4)
        .with_widget(PanelWidget::inventory_grid(InventoryId(1)))
        .with_widget(PanelWidget::chunk_heatmap(
            WorldId::new("overworld")?,
            vec![(0, 0, 1.0)],
        ))
        .with_widget(PanelWidget::timeline_diff(vec![(1, "before".to_owned())]))
        .with_widget(PanelWidget::time_series(vec![(1, 20.0)]))
        .with_widget(PanelWidget::new(Component::text("hello")))
        .with_widget(PanelWidget::metric("tps", 20.0))
        .with_widget(PanelWidget::log(vec!["line".to_owned()]))
        .with_widget(PanelWidget::link_list(vec![PanelLink::new(
            "world",
            Component::text("World"),
        )]))
        .with_widget(PanelWidget::Table {
            columns: vec!["name".to_owned()],
            rows: vec![vec!["ops".to_owned()]],
        })
        .with_evidence(evidence);
    assert_eq!(panel.widgets.len(), 9);

    let mut display = DisplayEngine::new();
    let mut host = LiveServerHost::new();
    let owner = host.plugin_context("smoke").display_owner();
    let bar = BossBar::new(
        Component::text("boss"),
        BossBarColor::Red,
        BossBarStyle::Progress,
        1.0,
    )?;
    let handle = display.create_boss_bar(&owner, &bar)?;
    display.add_viewer(&owner, handle, player)?;
    display.set_viewers(&owner, handle, &[player, PlayerId::new(8)])?;
    display.remove_viewer(&owner, handle, PlayerId::new(8))?;
    assert_eq!(
        display.boss_bar_viewers(handle).map(|set| set.len()),
        Some(1)
    );

    let mut team = TeamSpec::new("red");
    assert!(team.friendly_fire);
    assert!(!team.see_friendly_invisibles);
    team.name_tag_visibility = TeamOptionStatus::ForOtherTeams;
    team.collision_rule = TeamOptionStatus::Never;
    team.death_message_visibility = TeamOptionStatus::ForOwnTeam;
    display.set_team(&owner, team)?;
    Ok(())
}
