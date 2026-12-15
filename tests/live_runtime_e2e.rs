#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sunrise_plugin_sdk::prelude::*;

#[derive(Debug, Clone)]
struct ShopPurchaseEvent {
    buyer: String,
    item: String,
    amount: u32,
}

#[derive(Default)]
struct RecordingSink {
    messages: Vec<String>,
}

impl MessageSink for RecordingSink {
    fn send_message(&mut self, msg: &str) {
        self.messages.push(msg.to_string());
    }
}

struct LifecycleLog {
    enabled: Mutex<Vec<String>>,
    disabled: Mutex<Vec<String>>,
}

impl LifecycleLog {
    fn new() -> Self {
        Self {
            enabled: Mutex::new(Vec::new()),
            disabled: Mutex::new(Vec::new()),
        }
    }

    fn record_enable(&self, name: &str) {
        if let Ok(mut guard) = self.enabled.lock() {
            guard.push(name.to_string());
        }
    }

    fn record_disable(&self, name: &str) {
        if let Ok(mut guard) = self.disabled.lock() {
            guard.push(name.to_string());
        }
    }

    fn enabled_snapshot(&self) -> Vec<String> {
        self.enabled
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn disabled_snapshot(&self) -> Vec<String> {
        self.disabled
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

struct CorePlugin {
    meta: PluginMeta,
    log: Arc<LifecycleLog>,
    config: Arc<MemoryConfigStore>,
    ticks: Arc<AtomicUsize>,
    task_id: Option<FoliaTaskId>,
}

impl Plugin for CorePlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let motd = load_or_default_raw(
            self.config.as_ref(),
            "core/config.toml",
            "motd = \"Sunrise\"",
        )?;
        ctx.server()
            .broadcast(&Component::text(format!("Core ready: {motd}")));

        let ticks = Arc::clone(&self.ticks);
        let owner = ctx.folia_owner();
        let id = ctx.server().global_scheduler_mut().run_at_fixed_rate(
            &owner,
            1,
            2,
            Box::new(move |_ctx, _handle| {
                ticks.fetch_add(1, Ordering::SeqCst);
            }),
        )?;
        self.task_id = Some(id);
        self.log.record_enable(&self.meta.name);
        Ok(())
    }

    fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        self.log.record_disable(&self.meta.name);
        Ok(())
    }
}

struct AnalyticsPlugin {
    meta: PluginMeta,
    depends: Vec<String>,
    log: Arc<LifecycleLog>,
    events_seen: Arc<AtomicUsize>,
}

impl Plugin for AnalyticsPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn depends(&self) -> &[String] {
        &self.depends
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let seen = Arc::clone(&self.events_seen);
        ctx.subscribe::<ShopPurchaseEvent>(EventPriority::Monitor, move |_ev, _ctx| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        self.log.record_enable(&self.meta.name);
        Ok(())
    }

    fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        self.log.record_disable(&self.meta.name);
        Ok(())
    }
}

struct ShopPlugin {
    meta: PluginMeta,
    depends: Vec<String>,
    log: Arc<LifecycleLog>,
    config: Arc<MemoryConfigStore>,
    events_seen: Arc<AtomicUsize>,
    ticks: Arc<AtomicUsize>,
}

impl Plugin for ShopPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn depends(&self) -> &[String] {
        &self.depends
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        self.config
            .save_raw("shop/items.json", r#"{"diamond": 100}"#)?;

        let seen = Arc::clone(&self.events_seen);
        ctx.subscribe::<ShopPurchaseEvent>(EventPriority::Normal, move |_ev, _ctx| {
            seen.fetch_add(1, Ordering::SeqCst);
        });

        let ticks = Arc::clone(&self.ticks);
        let owner = ctx.folia_owner();
        ctx.server().global_scheduler_mut().run_at_fixed_rate(
            &owner,
            1,
            1,
            Box::new(move |_ctx, _handle| {
                ticks.fetch_add(1, Ordering::SeqCst);
            }),
        )?;

        self.log.record_enable(&self.meta.name);
        Ok(())
    }

    fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        self.log.record_disable(&self.meta.name);
        Ok(())
    }
}

#[test]
fn multi_plugin_live_runtime_lifecycle_end_to_end() -> SdkResult<()> {
    let mut server = LiveServerHost::new();
    let overworld_id = WorldId::new("overworld")?;
    let mut world = MockWorld::new(overworld_id.clone());
    world.set_block(
        BlockPos::new(0, 64, 0),
        BlockState::new(MaterialId::new(NamespacedKey::new(
            "minecraft",
            "diamond_block",
        )?)),
    )?;
    server.server_mut().add_world(world);

    let alice_id = PlayerId::new(0xA11CE);
    let alice_loc = Location::new(overworld_id.clone(), 0.5, 65.0, 0.5, 0.0, 0.0);
    let alice = MockPlayer::new(alice_id, "Alice", alice_loc.clone());
    server.server_mut().add_player(alice);

    assert_eq!(server.server().player_by_name("Alice"), Some(alice_id));
    assert_eq!(server.server().world_ids(), vec![overworld_id]);

    let log = Arc::new(LifecycleLog::new());
    let config = Arc::new(MemoryConfigStore::new());
    let core_ticks = Arc::new(AtomicUsize::new(0));
    let shop_ticks = Arc::new(AtomicUsize::new(0));
    let analytics_events = Arc::new(AtomicUsize::new(0));
    let shop_events = Arc::new(AtomicUsize::new(0));

    let core_plugin = CorePlugin {
        meta: PluginMeta::new("core", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
        log: Arc::clone(&log),
        config: Arc::clone(&config),
        ticks: Arc::clone(&core_ticks),
        task_id: None,
    };

    let analytics_plugin = AnalyticsPlugin {
        meta: PluginMeta::new("analytics", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
        depends: vec!["core".to_string()],
        log: Arc::clone(&log),
        events_seen: Arc::clone(&analytics_events),
    };

    let mut shop_meta = PluginMeta::new("shop", "1.0.0").with_api_version(ApiVersion::new(8, 0));
    shop_meta.soft_depends = vec!["analytics".to_string(), "missing-optional".to_string()];
    let shop_plugin = ShopPlugin {
        meta: shop_meta,
        depends: vec!["core".to_string()],
        log: Arc::clone(&log),
        config: Arc::clone(&config),
        events_seen: Arc::clone(&shop_events),
        ticks: Arc::clone(&shop_ticks),
    };

    let mut manager = PluginManager::new();
    // Register in scrambled order to verify topological resolution of hard + soft deps.
    manager.register(Box::new(shop_plugin))?;
    manager.register(Box::new(analytics_plugin))?;
    manager.register(Box::new(core_plugin))?;

    let enabled_order = manager.enable_all(&mut server)?;
    assert_eq!(
        enabled_order,
        vec![
            "core".to_string(),
            "analytics".to_string(),
            "shop".to_string()
        ]
    );
    assert_eq!(log.enabled_snapshot(), enabled_order);
    assert_eq!(manager.state("core"), Some(&PluginState::Enabled));
    assert_eq!(manager.state("analytics"), Some(&PluginState::Enabled));
    assert_eq!(manager.state("shop"), Some(&PluginState::Enabled));
    assert!(config.exists("core/config.toml"));
    assert_eq!(
        config.load_raw("shop/items.json")?,
        Some(r#"{"diamond": 100}"#.to_string())
    );
    assert_eq!(server.server().broadcasts().len(), 1);

    let shop_spec = CommandSpec::new("shop")
        .alias("s")
        .permission("shop.use")
        .subcommand(
            CommandSpec::new("buy")
                .permission("shop.buy")
                .arg(ArgSpec::required("item").with_suggestions([
                    "diamond",
                    "emerald",
                    "netherite",
                ]))
                .arg(ArgSpec::optional("amount").with_suggestions(["1", "16", "64"])),
        );

    let purchased_log = Arc::new(Mutex::new(Vec::<ShopPurchaseEvent>::new()));
    let purchased_for_handler = Arc::clone(&purchased_log);
    server.plugin_context("shop").register_command(
        shop_spec,
        Box::new(move |ctx, _server, sink| {
            let item = ctx.args.get(1).cloned().unwrap_or_default();
            let amount = ctx
                .args
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            if let Ok(mut guard) = purchased_for_handler.lock() {
                guard.push(ShopPurchaseEvent {
                    buyer: ctx.actor.name().to_string(),
                    item: item.clone(),
                    amount,
                });
            }
            sink.send_message(&format!("Purchased {amount}x {item}"));
            CommandResult::Ok(None)
        }),
    )?;
    let dispatcher = std::mem::take(server.commands_mut());

    let alice_actor = CommandActor::Player {
        player: PlayerRef::new(alice_id, "Alice"),
        location: Some(alice_loc),
    };
    let mut sink = RecordingSink::default();
    server
        .server_mut()
        .set_permission_provider(Box::new(MapPermissionProvider::new()));

    // Denied before permission is granted.
    let denied = dispatcher.dispatch(&alice_actor, &mut server, "/shop buy diamond 2", &mut sink);
    assert!(matches!(denied, Err(SdkError::PermissionDenied { .. })));
    assert!(
        dispatcher
            .tab_complete(&alice_actor, &server, "/sh")
            .is_empty()
    );
    sink.messages.clear();

    // Grant permissions and verify tab-completion + execution.
    let mut perms = MapPermissionProvider::new();
    perms.set(alice_id, "shop.use", Tristate::True);
    perms.set(alice_id, "shop.buy", Tristate::True);
    server.server_mut().set_permission_provider(Box::new(perms));
    assert_eq!(
        dispatcher.tab_complete(&alice_actor, &server, "/shop buy di"),
        vec!["diamond".to_string()]
    );

    let res = dispatcher.dispatch(&alice_actor, &mut server, "/s buy diamond 4", &mut sink)?;
    assert_eq!(res, CommandResult::Ok(None));
    assert_eq!(sink.messages, vec!["Purchased 4x diamond".to_string()]);

    // Fire the recorded purchase event through the server EventBus while plugins are enabled.
    let recorded_events = purchased_log
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    assert_eq!(recorded_events.len(), 1);
    for mut ev in recorded_events {
        assert_eq!(ev.buyer, "Alice");
        assert_eq!(ev.item, "diamond");
        assert_eq!(ev.amount, 4);
        dispatch_event_observe(&mut server, &mut ev)?;
    }
    assert_eq!(analytics_events.load(Ordering::SeqCst), 1);
    assert_eq!(shop_events.load(Ordering::SeqCst), 1);

    // Advance scheduler while plugins are enabled.
    server.advance_folia(5);
    assert!(core_ticks.load(Ordering::SeqCst) > 0);
    assert!(shop_ticks.load(Ordering::SeqCst) > 0);

    // Disable all plugins and verify reverse order + automatic event & scheduler cleanup.
    manager.disable_all(&mut server)?;
    assert_eq!(
        log.disabled_snapshot(),
        vec![
            "shop".to_string(),
            "analytics".to_string(),
            "core".to_string()
        ]
    );
    assert_eq!(manager.state("shop"), Some(&PluginState::Disabled));
    assert_eq!(manager.state("analytics"), Some(&PluginState::Disabled));
    assert_eq!(manager.state("core"), Some(&PluginState::Disabled));
    assert!(manager.enabled_plugins().is_empty());

    let core_ticks_after_disable = core_ticks.load(Ordering::SeqCst);
    let shop_ticks_after_disable = shop_ticks.load(Ordering::SeqCst);
    server.advance_folia(10);
    assert_eq!(core_ticks.load(Ordering::SeqCst), core_ticks_after_disable);
    assert_eq!(shop_ticks.load(Ordering::SeqCst), shop_ticks_after_disable);

    let mut post_disable_event = ShopPurchaseEvent {
        buyer: "Alice".to_string(),
        item: "emerald".to_string(),
        amount: 1,
    };
    dispatch_event_observe(&mut server, &mut post_disable_event)?;
    assert_eq!(analytics_events.load(Ordering::SeqCst), 1);
    assert_eq!(shop_events.load(Ordering::SeqCst), 1);

    Ok(())
}
