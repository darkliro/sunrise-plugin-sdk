#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use sunrise_plugin_sdk::brigadier;
use sunrise_plugin_sdk::events::player::LoginResult;
use sunrise_plugin_sdk::folia::{
    AsyncScheduler, EntityScheduler, GlobalRegionScheduler, RegionScheduler,
};
use sunrise_plugin_sdk::inventory::{ClickType, InventoryAction};
use sunrise_plugin_sdk::prelude::*;

#[test]
fn concrete_paper_events_dispatch_cancel_ignore_and_uncancel() -> SdkResult<()> {
    let mut host = LiveServerHost::new();

    host.event_bus_mut().subscribe::<AsyncPlayerPreLoginEvent>(
        "auth",
        EventPriority::Normal,
        |ev, _ctx| {
            assert!(ev.is_async());
            if ev.name == "banned_user" {
                ev.result = LoginResult::KickBanned;
                ev.kick_message = Component::text("You are banned");
            }
        },
    );

    let mut login = AsyncPlayerPreLoginEvent {
        player: PlayerId(1),
        name: "banned_user".to_string(),
        result: LoginResult::Allowed,
        kick_message: Component::empty(),
    };
    dispatch_event(&mut host, &mut login)?;
    assert_eq!(login.result, LoginResult::KickBanned);
    assert_eq!(login.kick_message.to_plain_text(), "You are banned");

    // BlockBreak: Low cancels, Normal with ignore_cancelled skips, High uncancels, Monitor sees uncancelled.
    let normal_called = Arc::new(AtomicBool::new(false));
    let monitor_saw_cancelled = Arc::new(AtomicBool::new(true));

    host.event_bus_mut()
        .subscribe_cancellable::<BlockBreakEvent>(
            "protect",
            EventPriority::Low,
            false,
            |ev, _ctx| {
                ev.set_cancelled(true);
            },
        );
    let normal_flag = Arc::clone(&normal_called);
    host.event_bus_mut()
        .subscribe_cancellable::<BlockBreakEvent>(
            "rewards",
            EventPriority::Normal,
            true,
            move |_ev, _ctx| {
                normal_flag.store(true, Ordering::SeqCst);
            },
        );
    host.event_bus_mut()
        .subscribe_cancellable::<BlockBreakEvent>(
            "override",
            EventPriority::High,
            false,
            |ev, _ctx| {
                ev.set_cancelled(false);
                ev.exp_to_drop = 42;
            },
        );
    let monitor_flag = Arc::clone(&monitor_saw_cancelled);
    host.event_bus_mut()
        .subscribe_cancellable::<BlockBreakEvent>(
            "audit",
            EventPriority::Monitor,
            false,
            move |ev, _ctx| {
                monitor_flag.store(ev.is_cancelled(), Ordering::SeqCst);
            },
        );

    let mut block_break = BlockBreakEvent {
        pos: BlockPos::new(10, 64, -5),
        world: WorldId::new("world")?,
        block: BlockState::new(MaterialId::minecraft("diamond_ore")?),
        player: PlayerId(2),
        drop_items: true,
        exp_to_drop: 0,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut block_break)?;
    assert!(!normal_called.load(Ordering::SeqCst));
    assert!(!monitor_saw_cancelled.load(Ordering::SeqCst));
    assert!(!block_break.is_cancelled());
    assert_eq!(block_break.exp_to_drop, 42);

    host.event_bus_mut()
        .subscribe::<AsyncChatEvent>("chat", EventPriority::Normal, |ev, _ctx| {
            assert!(ev.is_async());
            ev.message = Component::text("[VIP] ").append(ev.original_message.clone());
        });
    let mut chat = AsyncChatEvent {
        player: PlayerId(2),
        message: Component::text("hello"),
        original_message: Component::text("hello"),
        viewers: vec![PlayerId(2), PlayerId(3)],
        renderer: None,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut chat)?;
    assert_eq!(chat.message.to_plain_text(), "[VIP] hello");

    host.event_bus_mut().subscribe::<EntityDamageEvent>(
        "combat",
        EventPriority::Normal,
        |ev, _ctx| {
            ev.final_damage = ev.damage * 0.5;
        },
    );
    let mut dmg = EntityDamageEvent {
        entity_id: EntityId(77),
        damage: 10.0,
        final_damage: 10.0,
        cause: DamageCause::EntityAttack,
        source: DamageSource::new(NamespacedKey::minecraft("player_attack")?, None, None, None)?,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut dmg)?;
    assert!((dmg.final_damage - 5.0).abs() < 1e-9);

    host.event_bus_mut().subscribe::<InventoryClickEvent>(
        "gui",
        EventPriority::Normal,
        |ev, _ctx| {
            ev.set_cancelled(true);
        },
    );
    let mut click = InventoryClickEvent {
        player: PlayerId(2),
        inventory_id: InventoryId(1),
        inventory_kind: InventoryKind::Chest(3),
        holder: None,
        title: None,
        clicked_section: Some(InventorySection::Top),
        slot: 0,
        raw_slot: 0,
        click: ClickType::Left,
        action: InventoryAction::PickupAll,
        current_item: Some(ItemStack::new(MaterialId::minecraft("diamond")?, 4)?),
        cursor: None,
        hotbar_button: None,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut click)?;
    assert!(click.is_cancelled());

    Ok(())
}

#[test]
fn attribute_value_order_equipment_slot_group_and_potion_effect() -> SdkResult<()> {
    // Paper 1.21 formula: ((base + sum(AddNumber)) * (1 + sum(AddScalar))) * prod(1 + MultiplyScalar1)
    let mut inst = AttributeInstance::new(Attribute::MaxHealth);
    inst.set_base_value(20.0)?;
    inst.add_modifier(AttributeModifier::new(
        NamespacedKey::new("test", "flat_bonus")?,
        4.0,
        AttributeOperation::AddNumber,
        EquipmentSlotGroup::Armor,
    )?);
    inst.add_modifier(AttributeModifier::new(
        NamespacedKey::new("test", "scalar_bonus")?,
        0.5,
        AttributeOperation::AddScalar,
        EquipmentSlotGroup::MainHand,
    )?);
    inst.add_modifier(AttributeModifier::new(
        NamespacedKey::new("test", "mult_bonus")?,
        0.25,
        AttributeOperation::MultiplyScalar1,
        EquipmentSlotGroup::Any,
    )?);
    assert!((inst.value() - 45.0).abs() < 1e-9);

    let speed = PotionEffect::new(
        PotionEffectType::speed(),
        PotionEffect::INFINITE_DURATION,
        1,
        false,
        true,
        true,
    )?;
    assert_eq!(speed.duration_ticks(), PotionEffect::INFINITE_DURATION);
    assert_eq!(speed.amplifier(), 1);
    assert!(PotionEffect::new(PotionEffectType::speed(), -2, 0, false, true, true).is_err());

    Ok(())
}

#[test]
fn item_flags_armor_trim_and_recipe_registry() -> SdkResult<()> {
    let chestplate = ItemStack::new(MaterialId::minecraft("diamond_chestplate")?, 1)?
        .with_flag(ItemFlag::HideAttributes)
        .with_flag(ItemFlag::HideArmorTrim)
        .with_meta(ItemMetaData::Armor {
            trim: Some(ArmorTrim {
                material: NamespacedKey::minecraft("gold")?,
                pattern: NamespacedKey::minecraft("silence")?,
            }),
        });

    assert!(
        chestplate
            .components
            .flags
            .contains(&ItemFlag::HideAttributes)
    );
    assert!(chestplate.components.trim.is_some());

    let mut ingredients = BTreeMap::new();
    ingredients.insert(
        'D',
        RecipeChoice::material(MaterialId::minecraft("diamond")?),
    );
    let key = NamespacedKey::new("sunrise", "trimmed_chestplate")?;
    let shaped = ShapedRecipe::new(
        key.clone(),
        chestplate.clone(),
        vec!["D D".to_string(), "DDD".to_string(), "DDD".to_string()],
        ingredients,
    )?;

    let mut registry = RecipeRegistry::new();
    assert!(registry.register(Recipe::Shaped(shaped)).is_none());
    assert_eq!(registry.len(), 1);
    assert!(registry.get(&key).is_some());

    Ok(())
}

#[test]
fn scoreboard_banlist_bossbar_flag_and_player_extensions() -> SdkResult<()> {
    let mut sb = Scoreboard::new();
    let obj = sb.register_objective("kills", "playerKillCount", Component::text("Kills"));
    obj.display_slot = Some(DisplaySlot::Sidebar);
    obj.render_type = ObjectiveRenderType::Integer;
    obj.set_score("Steve", 7);
    assert_eq!(obj.get_score("Steve"), Some(7));

    let team = sb.register_team("admins");
    team.set_option(TeamOption::NameTagVisibility, TeamOptionStatus::Always);
    assert!(team.add_entry("Steve"));
    assert_eq!(
        sb.entry_team("Steve").map(|t| t.name.as_str()),
        Some("admins")
    );

    let mut bans = BanList::new(BanType::Name);
    bans.add_ban(BanEntry {
        target: "Griefer".to_string(),
        reason: Some("TNT".to_string()),
        source: "Console".to_string(),
        created_epoch_secs: 1_000,
        expires_epoch_secs: Some(2_000),
    });
    assert!(bans.is_banned("Griefer", 1_500));
    assert!(!bans.is_banned("Griefer", 2_500));

    let mut bar = BossBar::new(
        Component::text("Dragon"),
        BossBarColor::Purple,
        BossBarStyle::Progress,
        0.75,
    )?;
    bar.add_flag(BossBarFlag::DarkenScreen);
    bar.add_flag(BossBarFlag::CreateWorldFog);
    assert!(bar.has_flag(BossBarFlag::DarkenScreen));

    let mut player = MockPlayer::new(
        PlayerId(9),
        "Alex",
        Location::new(WorldId::new("world")?, 0.0, 64.0, 0.0, 0.0, 0.0),
    );
    player.set_exp_level(30);
    player.set_exp_progress(0.5)?;
    player.set_total_experience(1395);
    assert_eq!(player.exp_level(), 30);
    assert!((player.exp_progress() - 0.5).abs() < 1e-6);
    assert_eq!(player.total_experience(), 1395);

    let pearl = MaterialId::minecraft("ender_pearl")?;
    player.set_cooldown(pearl.clone(), 20);
    assert!(player.has_cooldown(&pearl));
    assert_eq!(player.get_cooldown(&pearl), 20);

    player.set_allow_flight(true);
    player.set_flying(true);
    player.set_fly_speed(0.2)?;
    assert!(player.allow_flight());
    assert!(player.is_flying());

    player.set_tab_list_header_footer(
        Some(Component::text("Welcome")),
        Some(Component::text("sunrise.gg")),
    );
    assert_eq!(
        player
            .tab_list_header()
            .map(Component::to_plain_text)
            .as_deref(),
        Some("Welcome")
    );
    assert_eq!(
        player
            .tab_list_footer()
            .map(Component::to_plain_text)
            .as_deref(),
        Some("sunrise.gg")
    );

    Ok(())
}

#[test]
fn folia_scheduler_global_region_entity_retired_and_async() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let global_ran = Arc::new(AtomicUsize::new(0));
    let region_ran = Arc::new(AtomicUsize::new(0));
    let entity_ran = Arc::new(AtomicUsize::new(0));
    let entity_retired = Arc::new(AtomicBool::new(false));
    let async_ran = Arc::new(AtomicUsize::new(0));

    let g = Arc::clone(&global_ran);
    GlobalRegionScheduler::run(
        host.folia_mut(),
        "core",
        Box::new(move |_ctx| {
            g.fetch_add(1, Ordering::SeqCst);
        }),
    )?;

    let r = Arc::clone(&region_ran);
    RegionScheduler::run_delayed(
        host.folia_mut(),
        "core",
        WorldId::new("world")?,
        ChunkPos::new(0, 0),
        3,
        Box::new(move |_ctx| {
            r.fetch_add(1, Ordering::SeqCst);
        }),
    )?;

    let e_run = Arc::clone(&entity_ran);
    let e_ret = Arc::clone(&entity_retired);
    EntityScheduler::run_delayed(
        host.folia_mut(),
        "core",
        EntityId(42),
        5,
        Box::new(move |_ctx| {
            e_run.fetch_add(1, Ordering::SeqCst);
        }),
        Some(Box::new(move |_ctx| {
            e_ret.store(true, Ordering::SeqCst);
        })),
    )?;

    let a = Arc::clone(&async_ran);
    AsyncScheduler::run_delayed(
        host.folia_mut(),
        "core",
        Duration::from_millis(50),
        Box::new(move |_scheduler| {
            a.fetch_add(1, Ordering::SeqCst);
        }),
    )?;

    // Retire entity before its tick arrives -> retired callback runs instead of task.
    assert_eq!(host.folia_mut().retire_entity(EntityId(42)), 1);
    host.advance_folia(6);
    host.folia_mut().advance_async(Duration::from_millis(60));

    assert_eq!(global_ran.load(Ordering::SeqCst), 1);
    assert_eq!(region_ran.load(Ordering::SeqCst), 1);
    assert_eq!(entity_ran.load(Ordering::SeqCst), 0);
    assert!(entity_retired.load(Ordering::SeqCst));
    assert_eq!(async_ran.load(Ordering::SeqCst), 1);

    Ok(())
}

#[test]
fn brigadier_parse_arg_selectors_coords_time_and_color() -> SdkResult<()> {
    let (sel, _) = brigadier::parse_arg(&ArgumentType::EntitySelector, "@e[type=zombie]", 0)
        .map_err(|e| SdkError::InvalidArgument(e.message))?;
    match sel {
        ParsedArg::EntitySelector(s) => {
            assert_eq!(s.kind, EntitySelectorKind::AllEntities);
            assert_eq!(s.filters.get("type").map(String::as_str), Some("zombie"));
        }
        other => panic!("expected EntitySelector, got {other:?}"),
    }

    let (pos, _) = brigadier::parse_arg(&ArgumentType::BlockPosition, "~10 ~-2 ~", 0)
        .map_err(|e| SdkError::InvalidArgument(e.message))?;
    assert_eq!(
        pos,
        ParsedArg::BlockPosition(BlockPositionArg {
            x: CoordAxis::Relative(10.0),
            y: CoordAxis::Relative(-2.0),
            z: CoordAxis::Relative(0.0),
        })
    );

    let (time, _) = brigadier::parse_arg(&ArgumentType::TimeTicks, "5s", 0)
        .map_err(|e| SdkError::InvalidArgument(e.message))?;
    assert_eq!(time, ParsedArg::TimeTicks(100));

    let (color, _) = brigadier::parse_arg(&ArgumentType::Color, "#ff00aa", 0)
        .map_err(|e| SdkError::InvalidArgument(e.message))?;
    assert_eq!(color, ParsedArg::Color(TextColor::Rgb(0xff, 0x00, 0xaa)));

    Ok(())
}

#[test]
fn component_json_roundtrip_and_depth_limit_anti_dos() -> SdkResult<()> {
    let original = Component::text("Hello ")
        .color(TextColor::Named(NamedColor::Gold))
        .bold(true)
        .append(Component::text("World").color(TextColor::Rgb(0x12, 0x34, 0x56)));

    let json = to_mc_json(&original);
    let parsed = from_mc_json(&json)?;
    assert_eq!(parsed.to_plain_text(), "Hello World");

    // Deeply nested JSON must be rejected to prevent stack overflow DoS.
    let mut deep = String::from(r#"{"text":"leaf"}"#);
    for _ in 0..100 {
        deep = format!(r#"{{"text":"","extra":[{deep}]}}"#);
    }
    assert!(from_mc_json(&deep).is_err());

    Ok(())
}

struct DemoBootstrap {
    bootstrapped: Arc<AtomicBool>,
}

impl PluginBootstrap for DemoBootstrap {
    fn bootstrap(&mut self, ctx: &mut BootstrapContext) -> SdkResult<()> {
        ctx.log(LogLevel::Info, "bootstrapping demo plugin");
        self.bootstrapped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn live_server_host_lifecycle_and_plugin_bootstrap() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let logger = Arc::new(RecordingLogger::new());
    let logger_dyn: Arc<dyn PluginLogger> = logger.clone();

    let bootstrapped = Arc::new(AtomicBool::new(false));
    let mut bootstrap = DemoBootstrap {
        bootstrapped: Arc::clone(&bootstrapped),
    };
    let mut ctx = BootstrapContext::new(
        "demo",
        PathBuf::from("/tmp/demo"),
        logger_dyn,
        ServiceRegistry::new(),
    );
    bootstrap.bootstrap(&mut ctx)?;
    assert!(bootstrapped.load(Ordering::SeqCst));
    assert_eq!(logger.len(), 1);

    let fired = Arc::new(AtomicUsize::new(0));
    let f = Arc::clone(&fired);
    host.lifecycle_mut().register_handler(
        LifecyclePhase::CommandsRegister,
        "demo",
        Box::new(move || {
            f.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
    );

    let count = host
        .lifecycle_mut()
        .fire(LifecyclePhase::CommandsRegister)?;
    assert_eq!(count, 1);
    assert_eq!(fired.load(Ordering::SeqCst), 1);

    Ok(())
}
