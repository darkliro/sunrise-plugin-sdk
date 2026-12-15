#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sunrise_plugin_sdk::actor::VecMessageSink;
use sunrise_plugin_sdk::brigadier;
use sunrise_plugin_sdk::folia::AsyncScheduler;
use sunrise_plugin_sdk::item::{enchantment, trim};
use sunrise_plugin_sdk::material;
use sunrise_plugin_sdk::prelude::*;

fn player_actor(id: PlayerId, name: &str, world: &WorldId) -> CommandActor {
    CommandActor::player(
        PlayerRef::new(id, name),
        Some(Location::at(world.clone(), 0.0, 64.0, 0.0)),
    )
}

fn plugin_error(message: &str) -> SdkError {
    SdkError::PluginError(message.to_owned())
}

#[test]
fn commands_context_tp_give_ban_mutate_server_and_deny_permissions() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    host.server_mut()
        .add_world(MockWorld::new(world_id.clone()));

    let alex = PlayerId::new(101);
    let bob = PlayerId::new(202);
    let griefer = PlayerId::new(303);
    let innocent = PlayerId::new(404);
    host.server_mut().add_player(MockPlayer::new(
        alex,
        "Alex",
        Location::at(world_id.clone(), 0.5, 64.0, 0.5),
    ));
    host.server_mut().add_player(MockPlayer::new(
        bob,
        "Bob",
        Location::at(world_id.clone(), 40.0, 70.0, 40.0),
    ));
    host.server_mut().add_offline_player(MockOfflinePlayer::new(
        griefer,
        Some("OldGriefer".to_owned()),
    ));
    host.server_mut().add_offline_player(MockOfflinePlayer::new(
        innocent,
        Some("Innocent".to_owned()),
    ));

    let mut perms = MapPermissionProvider::new();
    perms.set(alex, "sunrise.tp", Tristate::True);
    perms.set(alex, "sunrise.give", Tristate::True);
    perms.set(alex, "sunrise.ban", Tristate::True);
    perms.set(bob, "sunrise.ban", Tristate::False);
    let provider: Box<dyn PermissionProvider> = Box::new(perms);
    host.server_mut().set_permission_provider(provider);

    let tp_spec = CommandSpec::new("teleport")
        .alias("tp")
        .permission("sunrise.tp")
        .usage("/tp <player>")
        .arg(ArgSpec::required("player").with_type(ArgumentType::EntitySelector));
    let give_spec = CommandSpec::new("give")
        .permission("sunrise.give")
        .usage("/give <player> <item> [amount]")
        .arg(ArgSpec::required("player").with_suggestions(["Alex", "Bob"]))
        .arg(ArgSpec::required("item").with_type(ArgumentType::NamespacedKey))
        .arg(ArgSpec::optional("amount").with_type(ArgumentType::Integer { min: 1, max: 64 }));
    let ban_spec = CommandSpec::new("ban")
        .permission("sunrise.ban")
        .usage("/ban <player> [reason]")
        .arg(ArgSpec::required("player"))
        .arg(ArgSpec::optional("reason").with_type(ArgumentType::GreedyString));

    assert_eq!(tp_spec.args[0].arg_type, Some(ArgumentType::EntitySelector));
    assert_eq!(
        give_spec.args[1].arg_type,
        Some(ArgumentType::NamespacedKey)
    );
    assert_eq!(ban_spec.args[1].arg_type, Some(ArgumentType::GreedyString));
    let (parsed_selector, _) = brigadier::parse_arg(&ArgumentType::EntitySelector, "@p", 0)
        .map_err(|err| plugin_error(&err.to_string()))?;
    assert!(matches!(parsed_selector, ParsedArg::EntitySelector(_)));
    let (parsed_amount, _) =
        brigadier::parse_arg(&ArgumentType::Integer { min: 1, max: 64 }, "2", 0)
            .map_err(|err| plugin_error(&err.to_string()))?;
    assert_eq!(parsed_amount, ParsedArg::Integer(2));

    host.plugin_context("admin-tools")
        .register_command_with_completer(
            tp_spec,
            Box::new(|ctx, server, sink| {
                let Some(actor_id) = ctx.actor.player_id() else {
                    return CommandResult::Error("players only".to_owned());
                };
                let Some(target_name) = ctx.args.first() else {
                    return CommandResult::Usage("/tp <player>".to_owned());
                };
                let Some(target_id) = server.player_by_name(target_name) else {
                    sink.send_message(&format!("Unknown player: {target_name}"));
                    return CommandResult::Error("unknown player".to_owned());
                };
                let mut dest = None;
                server.with_player(target_id, &mut |player| {
                    dest = Some(player.location());
                });
                let Some(dest) = dest else {
                    sink.send_message(&format!("{target_name} is offline"));
                    return CommandResult::Error("offline target".to_owned());
                };
                let mut teleported = None;
                server.with_player(actor_id, &mut |actor| {
                    teleported = Some(actor.teleport(dest.clone()));
                });
                match teleported {
                    Some(Ok(())) => CommandResult::Ok(Some(format!("Teleported to {target_name}"))),
                    Some(Err(err)) => CommandResult::Error(err.to_string()),
                    None => CommandResult::Error("actor missing".to_owned()),
                }
            }),
            Box::new(|_ctx, server, _arg_index, prefix| {
                server
                    .online_players()
                    .into_iter()
                    .map(|player| player.name)
                    .filter(|name| name.to_ascii_lowercase().starts_with(prefix))
                    .collect()
            }),
        )?;

    host.plugin_context("admin-tools").register_command(
        give_spec,
        Box::new(|ctx, server, sink| {
            let Some(target_name) = ctx.args.first() else {
                return CommandResult::Usage("/give <player> <item> [amount]".to_owned());
            };
            let Some(raw_item) = ctx.args.get(1) else {
                return CommandResult::Usage("/give <player> <item> [amount]".to_owned());
            };
            let Some(target_id) = server.player_by_name(target_name) else {
                sink.send_message(&format!("Unknown player: {target_name}"));
                return CommandResult::Error("unknown player".to_owned());
            };
            let Ok(material) = MaterialId::parse(raw_item) else {
                sink.send_message(&format!("Unknown item: {raw_item}"));
                return CommandResult::Error("unknown item".to_owned());
            };
            let amount = match ctx.args.get(2) {
                Some(raw) => match raw.parse::<u8>() {
                    Ok(amount) => amount,
                    Err(_) => {
                        return CommandResult::Usage("/give <player> <item> [amount]".to_owned());
                    }
                },
                None => 1,
            };
            let Ok(stack) = ItemStack::new(material, amount) else {
                return CommandResult::Usage("/give <player> <item> [amount]".to_owned());
            };
            let max_stack = stack.max_stack_size();
            let mut stack = Some(stack);
            let mut inventory_full = false;
            let called = server.with_player(target_id, &mut |player| {
                let Some(stack) = stack.take() else {
                    return;
                };
                inventory_full = player.inventory_mut().add_item(stack, max_stack).is_some();
            });
            if !called {
                return CommandResult::Error("target missing".to_owned());
            }
            if inventory_full {
                CommandResult::Error("inventory full".to_owned())
            } else {
                CommandResult::Ok(Some(format!("Gave {amount} {raw_item}")))
            }
        }),
    )?;

    host.plugin_context("admin-tools").register_command(
        ban_spec,
        Box::new(|ctx, server, sink| {
            let Some(name) = ctx.args.first() else {
                return CommandResult::Usage("/ban <player> [reason]".to_owned());
            };
            let Some(offline) = server.offline_player_by_name(name) else {
                sink.send_message(&format!("Unknown player: {name}"));
                return CommandResult::Error("unknown player".to_owned());
            };
            let target = offline.name().unwrap_or(name.as_str()).to_owned();
            server.ban_list_mut().add_ban(BanEntry {
                target: target.clone(),
                reason: ctx.args.get(1).cloned(),
                created_epoch_secs: 1_000,
                expires_epoch_secs: None,
                source: ctx.actor.name().to_owned(),
            });
            sink.send_message(&format!("Banned {target}"));
            CommandResult::Ok(Some(target))
        }),
    )?;

    let dispatcher = std::mem::take(host.commands_mut());
    assert_eq!(dispatcher.command_count(), 3);

    let alex_actor = player_actor(alex, "Alex", &world_id);
    let mut sink = VecMessageSink::new();

    assert_eq!(
        dispatcher.tab_complete(&alex_actor, &host, "/tp Al"),
        vec!["Alex"]
    );
    assert_eq!(
        dispatcher.tab_complete(&alex_actor, &host, "/tp "),
        vec!["@a", "@e", "@p", "@r", "@s", "Alex", "Bob"]
    );

    assert!(
        dispatcher
            .dispatch(&alex_actor, &mut host, "/tp Bob", &mut sink)?
            .is_ok()
    );
    let alex_location = host
        .server()
        .mock_player(alex)
        .ok_or_else(|| plugin_error("alex"))?
        .location();
    let bob_location = host
        .server()
        .mock_player(bob)
        .ok_or_else(|| plugin_error("bob"))?
        .location();
    assert_eq!(alex_location, bob_location);

    assert!(
        dispatcher
            .dispatch(
                &alex_actor,
                &mut host,
                "/give Alex diamond_sword 2",
                &mut sink
            )?
            .is_ok()
    );
    let given = host
        .server()
        .mock_player(alex)
        .ok_or_else(|| plugin_error("alex"))?
        .inventory()
        .get(0)?
        .ok_or_else(|| plugin_error("slot 0"))?;
    assert_eq!(given.material, MaterialId::DIAMOND_SWORD);
    assert_eq!(given.amount, 2);

    assert!(
        dispatcher
            .dispatch(
                &alex_actor,
                &mut host,
                "/ban OldGriefer griefing",
                &mut sink
            )?
            .is_ok()
    );
    let ban = host
        .ban_list()
        .get_ban("OldGriefer")
        .ok_or_else(|| plugin_error("ban entry"))?;
    assert_eq!(ban.reason.as_deref(), Some("griefing"));
    assert_eq!(ban.source, "Alex");
    assert!(host.ban_list().is_banned("OldGriefer", 1_500));

    let bob_actor = player_actor(bob, "Bob", &world_id);
    assert_eq!(
        dispatcher.dispatch(&bob_actor, &mut host, "/ban Innocent", &mut sink),
        Err(SdkError::PermissionDenied {
            node: "sunrise.ban".to_owned(),
        })
    );
    assert_eq!(
        sink.messages().last().map(String::as_str),
        Some("You do not have permission to run this command (requires 'sunrise.ban').")
    );
    assert!(host.ban_list().get_ban("Innocent").is_none());
    assert_eq!(host.ban_list().entries.len(), 1);

    // Only the owning plugin's disable path can unregister, so the commands stay registered.
    assert_eq!(dispatcher.command_count(), 3);
    Ok(())
}

#[test]
fn world_live_entity_mutation_and_removal_through_server_context() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    let mut world = MockWorld::new(world_id.clone());
    World::spawn_entity(
        &mut world,
        NamespacedKey::minecraft("cow")?,
        Location::at(world_id.clone(), 4.0, 64.0, 4.0),
    )?;
    World::spawn_entity(
        &mut world,
        NamespacedKey::minecraft("zombie")?,
        Location::at(world_id.clone(), 6.0, 64.0, 6.0),
    )?;
    host.server_mut().add_world(world);

    // The attach renumbers pre-add entities, so the ids are only known afterwards.
    let (cow, zombie) = {
        let mock = host
            .server()
            .mock_world(&world_id)
            .ok_or_else(|| plugin_error("world"))?;
        let id_of = |kind: NamespacedKey| {
            mock.entities()
                .into_iter()
                .find(|snapshot| snapshot.kind == kind)
                .map(|snapshot| EntityId::new(snapshot.id))
                .ok_or_else(|| plugin_error("entity"))
        };
        (
            id_of(NamespacedKey::minecraft("cow")?)?,
            id_of(NamespacedKey::minecraft("zombie")?)?,
        )
    };
    let bounds = BoundingBox::new(BlockPos::new(0, 60, 0), BlockPos::new(10, 70, 10));

    let mut damage_result: SdkResult<()> = Ok(());
    let mut teleport_result: SdkResult<()> = Ok(());
    assert!(host.server_mut().with_world(&world_id, &mut |world| {
        assert!(world.with_living_entity(cow, &mut |living| {
            damage_result = living.damage(6.5);
            assert_eq!(living.health(), 13.5);
        }));
        assert!(world.with_entity(zombie, &mut |entity| {
            teleport_result = entity.teleport(Location::at(world_id.clone(), 100.0, 64.0, 100.0));
        }));
    }));
    damage_result?;
    teleport_result?;

    let mut in_box = Vec::new();
    assert!(host.server_mut().with_world(&world_id, &mut |world| {
        in_box = world.entities_in_box(&bounds);
    }));
    assert_eq!(in_box.len(), 1);
    assert_eq!(in_box[0].id, cow.as_u64());
    assert_eq!(in_box[0].kind, NamespacedKey::minecraft("cow")?);

    assert!(host.server_mut().with_world(&world_id, &mut |world| {
        let mut health = None;
        assert!(world.with_living_entity(cow, &mut |entity| {
            health = Some(entity.health());
        }));
        assert_eq!(health, Some(13.5));
        assert!(world.remove_entity(cow));
        assert!(!world.remove_entity(cow));
        assert!(!world.with_entity(cow, &mut |_entity| {
            panic!("removed entity callback must not run");
        }));
        assert!(world.entities_in_box(&bounds).is_empty());
        let mut zombie_health = None;
        assert!(world.with_living_entity(zombie, &mut |entity| {
            zombie_health = Some(entity.health());
        }));
        assert_eq!(zombie_health, Some(20.0));
        let mut zombie_id = None;
        assert!(world.with_entity(zombie, &mut |entity| {
            zombie_id = Some(entity.entity_id());
        }));
        assert_eq!(zombie_id, Some(zombie));
    }));
    Ok(())
}

#[test]
fn folia_async_thread_hops_back_into_region_tick() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    let entity = EntityId::new(900);

    let global = Arc::new(AtomicU32::new(0));
    let region = Arc::new(AtomicU32::new(0));
    let entity_hits = Arc::new(AtomicU32::new(0));
    let deferred = Arc::new(AtomicU32::new(0));
    let inside = Arc::new(AtomicBool::new(false));
    let overlapped = Arc::new(AtomicBool::new(false));
    let on_tick_thread = Arc::new(AtomicU32::new(0));
    let tick_thread = std::thread::current().id();

    let task_global = Arc::clone(&global);
    let task_region = Arc::clone(&region);
    let task_entity = Arc::clone(&entity_hits);
    let task_deferred = Arc::clone(&deferred);
    let task_inside = Arc::clone(&inside);
    let task_overlapped = Arc::clone(&overlapped);
    let task_on_tick_thread = Arc::clone(&on_tick_thread);
    let submission_world = world_id.clone();
    let hop_owner = host.folia_owner("hop");
    AsyncScheduler::run_now(
        host.folia_mut(),
        &hop_owner,
        Box::new(move |scheduler: &FoliaSchedulerHandle| {
            let scheduler = scheduler.clone();
            let joined = std::thread::spawn(move || {
                let nested = scheduler.clone();
                let g_active = Arc::clone(&task_inside);
                let g_overlap = Arc::clone(&task_overlapped);
                let g_seen = Arc::clone(&task_on_tick_thread);
                let g = Arc::clone(&task_global);
                let g_deferred = Arc::clone(&task_deferred);
                let _ = scheduler.submit(
                    FoliaTaskTarget::Global,
                    Box::new(move |_ctx: &mut dyn ServerContext| {
                        if std::thread::current().id() == tick_thread {
                            g_seen.fetch_add(1, Ordering::SeqCst);
                        }
                        if g_active.swap(true, Ordering::SeqCst) {
                            g_overlap.store(true, Ordering::SeqCst);
                        }
                        g.fetch_add(1, Ordering::SeqCst);
                        g_active.store(false, Ordering::SeqCst);
                        let _ = nested.submit(
                            FoliaTaskTarget::Global,
                            Box::new(move |_ctx: &mut dyn ServerContext| {
                                g_deferred.fetch_add(1, Ordering::SeqCst);
                            }),
                        );
                    }),
                );
                let r_active = Arc::clone(&task_inside);
                let r_overlap = Arc::clone(&task_overlapped);
                let r_seen = Arc::clone(&task_on_tick_thread);
                let r = Arc::clone(&task_region);
                let _ = scheduler.submit(
                    FoliaTaskTarget::Region {
                        world: submission_world,
                        chunk: ChunkPos::new(0, 0),
                    },
                    Box::new(move |_ctx: &mut dyn ServerContext| {
                        if std::thread::current().id() == tick_thread {
                            r_seen.fetch_add(1, Ordering::SeqCst);
                        }
                        if r_active.swap(true, Ordering::SeqCst) {
                            r_overlap.store(true, Ordering::SeqCst);
                        }
                        r.fetch_add(1, Ordering::SeqCst);
                        r_active.store(false, Ordering::SeqCst);
                    }),
                );
                let e = Arc::clone(&task_entity);
                let _ = scheduler.submit(
                    FoliaTaskTarget::Entity(entity),
                    Box::new(move |_ctx: &mut dyn ServerContext| {
                        e.fetch_add(1, Ordering::SeqCst);
                    }),
                );
            });
            if joined.join().is_err() {
                panic!("folia hop worker panicked");
            }
        }),
    )?;

    host.folia_mut().advance_async(Duration::from_millis(1));
    assert_eq!(global.load(Ordering::SeqCst), 0);
    assert_eq!(host.folia_handle().pending_len(), 3);

    assert_eq!(host.folia_mut().retire_entity(entity), 0);

    host.tick_folia();
    assert_eq!(global.load(Ordering::SeqCst), 1);
    assert_eq!(region.load(Ordering::SeqCst), 1);
    assert_eq!(entity_hits.load(Ordering::SeqCst), 0);
    assert_eq!(deferred.load(Ordering::SeqCst), 0);
    assert_eq!(on_tick_thread.load(Ordering::SeqCst), 2);
    assert!(!overlapped.load(Ordering::SeqCst));
    assert_eq!(host.folia_handle().pending_len(), 1);

    host.tick_folia();
    assert_eq!(deferred.load(Ordering::SeqCst), 1);
    assert_eq!(on_tick_thread.load(Ordering::SeqCst), 2);
    assert!(host.folia_handle().is_empty());
    assert!(!overlapped.load(Ordering::SeqCst));
    assert_eq!(entity_hits.load(Ordering::SeqCst), 0);
    Ok(())
}

#[derive(Default)]
struct CleanupCounters {
    events: AtomicU32,
    folia: AtomicU32,
    region: AtomicU32,
    entity: AtomicU32,
    async_tasks: AtomicU32,
    data_dir: Mutex<Option<PathBuf>>,
}

impl CleanupCounters {
    fn data_dir(&self) -> Option<PathBuf> {
        self.data_dir.lock().ok().and_then(|slot| slot.clone())
    }
}

struct CleanupPing {
    hits: u32,
}

struct CleanupPlugin {
    meta: PluginMeta,
    counters: Arc<CleanupCounters>,
}

impl Plugin for CleanupPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let events = Arc::clone(&self.counters);
        ctx.subscribe::<CleanupPing>(EventPriority::Normal, move |event, _server| {
            event.hits += 1;
            events.events.fetch_add(1, Ordering::SeqCst);
        });

        if let Ok(mut slot) = self.counters.data_dir.lock() {
            *slot = Some(ctx.data_dir());
        }
        ctx.config().save_raw("plugin.toml", "enabled = true")?;
        ctx.logger().info(&self.meta.name, "cleanup plugin enabled");

        let owner = ctx.folia_owner();
        let folia = Arc::clone(&self.counters);
        ctx.server().global_scheduler_mut().run_at_fixed_rate(
            &owner,
            1,
            1,
            Box::new(move |_ctx, _handle| {
                folia.folia.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let region = Arc::clone(&self.counters);
        ctx.server().region_scheduler_mut().run_at_fixed_rate(
            &owner,
            WorldId::new("overworld")?,
            ChunkPos::new(0, 0),
            1,
            1,
            Box::new(move |_ctx, _handle| {
                region.region.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let entity = Arc::clone(&self.counters);
        ctx.server().entity_scheduler_mut().run_at_fixed_rate(
            &owner,
            EntityId::new(7),
            1,
            1,
            Box::new(move |_ctx, _handle| {
                entity.entity.fetch_add(1, Ordering::SeqCst);
            }),
            None,
        )?;

        let async_tasks = Arc::clone(&self.counters);
        ctx.server().async_scheduler_mut().run_at_fixed_rate(
            &owner,
            Duration::ZERO,
            Duration::from_millis(10),
            Box::new(move |_handle, _scheduler| {
                async_tasks.async_tasks.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        let scheduler_owner = ctx.scheduler_owner();
        ctx.server().scheduler_mut().schedule_without_server(
            &scheduler_owner,
            TaskSchedule::Repeating {
                delay: 1,
                period: 1,
            },
            Box::new(|_handle| {}),
        )?;

        ctx.register_command(
            CommandSpec::new("cleanup").permission("cleanup.use"),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        )?;
        Ok(())
    }
}

#[test]
fn plugin_context_env_and_disable_auto_cleanup() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    host.server_mut()
        .add_world(MockWorld::new(WorldId::new("overworld")?));
    host.server_mut().set_data_dir("srv/plugins");

    let counters = Arc::new(CleanupCounters::default());
    let mut manager = PluginManager::new();
    manager.register(Box::new(CleanupPlugin {
        meta: PluginMeta::new("cleanup", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
        counters: Arc::clone(&counters),
    }))?;
    manager.enable_all(&mut host)?;

    assert_eq!(manager.state("cleanup"), Some(&PluginState::Enabled));
    assert_eq!(host.event_bus().listener_count_for::<CleanupPing>(), 1);
    assert_eq!(host.commands().command_count(), 1);
    // 4.1.0 re-homes the plugin store under its own namespace: the write lands at the scoped
    // path and the host root stays untouched, which is the isolation the re-home exists for.
    assert_eq!(
        host.server()
            .config()
            .load_raw("cleanup/plugin.toml")?
            .as_deref(),
        Some("enabled = true")
    );
    assert_eq!(host.server().config().load_raw("plugin.toml")?, None);
    assert_eq!(host.server().logger().entries().len(), 1);
    assert_eq!(
        counters.data_dir().as_deref(),
        Some(Path::new("srv/plugins/cleanup"))
    );

    let mut ping = CleanupPing { hits: 0 };
    dispatch_event_observe(&mut host, &mut ping)?;
    assert_eq!(ping.hits, 1);
    assert_eq!(counters.events.load(Ordering::SeqCst), 1);

    host.advance_folia(3);
    host.folia_mut().advance_async(Duration::from_millis(35));
    assert_eq!(counters.folia.load(Ordering::SeqCst), 3);
    assert_eq!(counters.region.load(Ordering::SeqCst), 3);
    assert_eq!(counters.entity.load(Ordering::SeqCst), 3);
    assert!(counters.async_tasks.load(Ordering::SeqCst) >= 2);

    let folia_before = counters.folia.load(Ordering::SeqCst);
    let region_before = counters.region.load(Ordering::SeqCst);
    let entity_before = counters.entity.load(Ordering::SeqCst);
    let async_before = counters.async_tasks.load(Ordering::SeqCst);

    manager.disable_all(&mut host)?;
    assert_eq!(manager.state("cleanup"), Some(&PluginState::Disabled));
    assert_eq!(host.event_bus().listener_count_for::<CleanupPing>(), 0);
    assert_eq!(host.commands().command_count(), 0);

    let mut ping = CleanupPing { hits: 0 };
    dispatch_event_observe(&mut host, &mut ping)?;
    host.advance_folia(5);
    host.folia_mut().advance_async(Duration::from_millis(50));

    assert_eq!(ping.hits, 0);
    assert_eq!(counters.events.load(Ordering::SeqCst), 1);
    assert_eq!(counters.folia.load(Ordering::SeqCst), folia_before);
    assert_eq!(counters.region.load(Ordering::SeqCst), region_before);
    assert_eq!(counters.entity.load(Ordering::SeqCst), entity_before);
    assert_eq!(counters.async_tasks.load(Ordering::SeqCst), async_before);
    Ok(())
}

#[test]
fn item_ergonomics_from_material_and_namespaced_key_constants() -> SdkResult<()> {
    let trim = ArmorTrim {
        material: trim::material::NETHERITE,
        pattern: trim::pattern::SILENCE,
    };
    let pickaxe = material!(diamond_pickaxe);
    assert_eq!(pickaxe, MaterialId::vanilla("diamond_pickaxe"));
    assert_eq!(pickaxe.key().to_string(), "minecraft:diamond_pickaxe");

    let chestplate = ItemStack::new(MaterialId::NETHERITE_CHESTPLATE, 1)?
        .with_damage(37)
        .with_max_damage(592)
        .with_dyed_color((18, 52, 86))
        .with_trim(trim.clone())
        .with_enchantment(enchantment::PROTECTION, 4)
        .with_enchantment(enchantment::UNBREAKING, 3);

    assert_eq!(chestplate.material, MaterialId::NETHERITE_CHESTPLATE);
    assert_eq!(chestplate.components.damage, Some(37));
    assert_eq!(chestplate.components.max_damage, Some(592));
    assert_eq!(chestplate.components.dyed_color, Some((18, 52, 86)));
    assert_eq!(chestplate.components.trim, Some(trim));
    assert_eq!(chestplate.components.enchantments.len(), 2);
    assert_eq!(
        chestplate
            .components
            .enchantments
            .get(&enchantment::PROTECTION),
        Some(&4)
    );
    assert_eq!(
        chestplate
            .components
            .enchantments
            .get(&enchantment::UNBREAKING),
        Some(&3)
    );

    let tool = ItemStack::new(pickaxe.clone(), 1)?
        .with_enchantment(enchantment::EFFICIENCY, 5)
        .with_enchantment(enchantment::FORTUNE, 3)
        .with_unbreakable(true);
    assert_eq!(tool.material, material!(diamond_pickaxe));
    assert!(tool.components.unbreakable);
    assert_eq!(
        tool.components.enchantments.get(&enchantment::FORTUNE),
        Some(&3)
    );
    assert!(tool.can_stack_with(&tool.clone()));
    assert!(!tool.can_stack_with(&chestplate));
    Ok(())
}
