#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use sunrise_plugin_sdk::item::MAX_STACK_SIZE;
use sunrise_plugin_sdk::prelude::*;

const ORACLES_TOML: &str = include_str!("../parity/layer2_oracles.toml");

#[derive(Default)]
struct SampleEvent {
    cancelled: bool,
    trace: Vec<String>,
}

impl Cancellable for SampleEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[test]
fn oracle_manifest_contains_all_layer2_sections() {
    for section in [
        "[event_priority]",
        "[namespaced_key]",
        "[adventure_component]",
        "[item_stack]",
        "[boss_bar]",
        "[reentrancy]",
    ] {
        assert!(
            ORACLES_TOML.contains(section),
            "missing expected oracle section {section}"
        );
    }
}

#[test]
fn oracle_event_priority_strict_order_and_slots() {
    let ordered = [
        EventPriority::Lowest,
        EventPriority::Low,
        EventPriority::Normal,
        EventPriority::High,
        EventPriority::Highest,
        EventPriority::Monitor,
    ];
    for (idx, priority) in ordered.iter().enumerate() {
        assert_eq!(*priority as usize, idx);
    }
    for pair in ordered.windows(2) {
        assert!(pair[0] < pair[1]);
    }

    let mut host = LiveServerHost::new();
    let registrations = [
        ("h_monitor", EventPriority::Monitor),
        ("h_normal", EventPriority::Normal),
        ("h_lowest", EventPriority::Lowest),
        ("h_highest", EventPriority::Highest),
        ("h_low", EventPriority::Low),
        ("h_high", EventPriority::High),
    ];
    for (id, priority) in registrations {
        host.event_bus_mut().subscribe_cancellable(
            "oracle",
            priority,
            false,
            move |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
                ev.trace.push(id.to_string());
            },
        );
    }

    let mut event = SampleEvent::default();
    let _ = dispatch_event(&mut host, &mut event);
    assert_eq!(
        event.trace,
        vec![
            "h_lowest",
            "h_low",
            "h_normal",
            "h_high",
            "h_highest",
            "h_monitor"
        ]
    );
    assert!(!event.is_cancelled());
}

#[test]
fn oracle_event_priority_ignore_cancelled_and_uncancel() {
    let mut host = LiveServerHost::new();
    host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Lowest,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.set_cancelled(true);
            ev.trace.push("h_cancel".to_string());
        },
    );
    host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Normal,
        true,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_skip".to_string());
        },
    );
    host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::High,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_observe".to_string());
        },
    );
    host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Monitor,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_monitor".to_string());
        },
    );

    let mut event = SampleEvent::default();
    let _ = dispatch_event(&mut host, &mut event);
    assert_eq!(event.trace, vec!["h_cancel", "h_observe", "h_monitor"]);
    assert!(event.is_cancelled());

    let mut uncancel_host = LiveServerHost::new();
    uncancel_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Lowest,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.set_cancelled(true);
            ev.trace.push("h_cancel".to_string());
        },
    );
    uncancel_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Low,
        true,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_skipped_while_cancelled".to_string());
        },
    );
    uncancel_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Normal,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.set_cancelled(false);
            ev.trace.push("h_uncancel".to_string());
        },
    );
    uncancel_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::High,
        true,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_runs_after_uncancel".to_string());
        },
    );
    uncancel_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Monitor,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_monitor".to_string());
        },
    );

    let mut uncancel_event = SampleEvent::default();
    let _ = dispatch_event(&mut uncancel_host, &mut uncancel_event);
    assert_eq!(
        uncancel_event.trace,
        vec![
            "h_cancel",
            "h_uncancel",
            "h_runs_after_uncancel",
            "h_monitor"
        ]
    );
    assert!(!uncancel_event.is_cancelled());

    let mut monitor_host = LiveServerHost::new();
    monitor_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Normal,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.set_cancelled(true);
            ev.trace.push("h_cancel".to_string());
        },
    );
    monitor_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Monitor,
        true,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_monitor_ignore".to_string());
        },
    );
    monitor_host.event_bus_mut().subscribe_cancellable(
        "oracle",
        EventPriority::Monitor,
        false,
        |ev: &mut SampleEvent, _ctx: &mut dyn ServerContext| {
            ev.trace.push("h_monitor_all".to_string());
        },
    );

    let mut monitor_event = SampleEvent::default();
    let _ = dispatch_event(&mut monitor_host, &mut monitor_event);
    assert_eq!(monitor_event.trace, vec!["h_cancel", "h_monitor_all"]);
    assert!(monitor_event.is_cancelled());
}

#[test]
fn oracle_namespaced_key_validation() -> SdkResult<()> {
    let default_key = NamespacedKey::minecraft("stone")?;
    assert_eq!(default_key.namespace(), "minecraft");
    assert_eq!(default_key.key(), "stone");

    let cases = [
        ("minecraft", "diamond_sword", true),
        ("sunrise-sdk.v2_0", "items/weapons/iron.sword-1", true),
        ("Minecraft", "stone", false),
        ("minecraft", "Diamond_Sword", false),
        ("my/plugin", "item", false),
        ("", "stone", false),
        ("minecraft", "", false),
        ("minecraft", "diamond sword", false),
        ("minecraft", "a:b", false),
        ("plugin!", "item@1", false),
    ];

    for (namespace, key, expected_valid) in cases {
        let result = NamespacedKey::new(namespace, key);
        assert_eq!(
            result.is_ok(),
            expected_valid,
            "unexpected validity for {namespace}:{key}"
        );
    }
    Ok(())
}

#[test]
fn oracle_adventure_component_decoration_states() {
    let cases = [
        (DecorationState::True, DecorationState::NotSet, true),
        (DecorationState::True, DecorationState::False, false),
        (DecorationState::False, DecorationState::True, true),
        (DecorationState::NotSet, DecorationState::NotSet, false),
    ];
    for (parent_bold, child_bold, expected_effective) in cases {
        let effective = child_bold.merge_over(parent_bold).is_true();
        assert_eq!(effective, expected_effective);
    }
}

fn flatten_leaves(component: &Component, out: &mut Vec<Component>) {
    if !component.content.is_empty() {
        out.push(component.clone());
    }
    for child in &component.children {
        flatten_leaves(child, out);
    }
}

#[test]
fn oracle_adventure_component_minimessage_and_legacy() {
    let bold_close = Component::from_minimessage("<bold>hi</bold> there");
    assert_eq!(bold_close.to_plain_text(), "hi there");
    let mut leaves = Vec::new();
    flatten_leaves(&bold_close, &mut leaves);
    assert_eq!(leaves.len(), 2);
    assert_eq!(leaves[0].content, "hi");
    assert_eq!(leaves[0].decorations.bold, DecorationState::True);
    assert_eq!(leaves[1].content, " there");
    assert_eq!(leaves[1].decorations.bold, DecorationState::NotSet);

    let color_close = Component::from_minimessage("<red>err</red> ok");
    assert_eq!(color_close.to_plain_text(), "err ok");
    leaves.clear();
    flatten_leaves(&color_close, &mut leaves);
    assert_eq!(leaves.len(), 2);
    assert_eq!(leaves[0].content, "err");
    assert_eq!(
        leaves[0].color.map(TextColor::to_rgb),
        Some((0xff, 0x55, 0x55))
    );
    assert_eq!(leaves[1].content, " ok");
    assert_eq!(leaves[1].color, None);

    let negated = Component::from_minimessage("<bold>on <!bold>off</!bold> on</bold>");
    assert_eq!(negated.to_plain_text(), "on off on");
    leaves.clear();
    flatten_leaves(&negated, &mut leaves);
    assert_eq!(leaves.len(), 3);
    assert_eq!(leaves[0].content, "on ");
    assert_eq!(leaves[0].decorations.bold, DecorationState::True);
    assert_eq!(leaves[1].content, "off");
    assert_eq!(leaves[1].decorations.bold, DecorationState::False);
    assert_eq!(leaves[2].content, " on");
    assert_eq!(leaves[2].decorations.bold, DecorationState::True);

    let gradient = Component::from_minimessage("<gradient:#ff0000:#0000ff>ABC</gradient>");
    assert_eq!(gradient.to_plain_text(), "ABC");
    leaves.clear();
    flatten_leaves(&gradient, &mut leaves);
    assert_eq!(leaves.len(), 3);
    assert_eq!(
        leaves[0].color.map(TextColor::to_rgb),
        Some((0xff, 0x00, 0x00))
    );
    assert_eq!(
        leaves[2].color.map(TextColor::to_rgb),
        Some((0x00, 0x00, 0xff))
    );

    let escaped = Component::from_minimessage("\\<red>not red");
    assert_eq!(escaped.to_plain_text(), "<red>not red");
    leaves.clear();
    flatten_leaves(&escaped, &mut leaves);
    assert!(leaves.iter().all(|leaf| leaf.color.is_none()));

    let amp = Component::from_legacy("&c&lHello &rWorld");
    assert_eq!(amp.to_plain_text(), "Hello World");
    assert_eq!(amp.to_legacy(), "§c§lHello §rWorld");

    let hex = Component::from_legacy("§x§f§f§0§0§8§8Pink");
    assert_eq!(hex.to_plain_text(), "Pink");
    leaves.clear();
    flatten_leaves(&hex, &mut leaves);
    assert_eq!(leaves.len(), 1);
    assert_eq!(
        leaves[0].color.map(TextColor::to_rgb),
        Some((0xff, 0x00, 0x88))
    );

    let plain = Component::from_legacy("Plain text");
    assert_eq!(plain.to_plain_text(), "Plain text");
    assert_eq!(plain.to_legacy(), "Plain text");
}

#[test]
fn oracle_item_stack_bounds() -> SdkResult<()> {
    assert_eq!(MAX_STACK_SIZE, 99);
    let stone = MaterialId::minecraft("stone")?;
    let dirt = MaterialId::minecraft("dirt")?;

    let empty = ItemStack::new(stone.clone(), 0)?;
    assert!(empty.is_empty());

    let normal = ItemStack::new(stone.clone(), 64)?;
    assert!(!normal.is_empty());

    let pearl = ItemStack::new(MaterialId::minecraft("ender_pearl")?, 16)?;
    assert!(!pearl.is_empty());

    let tool = ItemStack::new(MaterialId::minecraft("diamond_sword")?, 1)?;
    assert!(!tool.is_empty());

    assert!(ItemStack::new(stone.clone(), 100).is_err());

    let mut inv = Inventory::new(InventoryKind::Hopper);
    for slot in 1..inv.size() {
        inv.set(slot, Some(ItemStack::new(dirt.clone(), 1)?))?;
    }
    let overflow = inv.add_item(ItemStack::new(stone, 65)?, 64);
    assert_eq!(overflow.map(|item| item.amount), Some(1));
    Ok(())
}

#[test]
fn oracle_boss_bar_progress_bounds() {
    let cases = [
        (0.0_f32, true),
        (0.5_f32, true),
        (1.0_f32, true),
        (-0.001_f32, false),
        (1.001_f32, false),
        (f32::NAN, false),
        (f32::INFINITY, false),
        (f32::NEG_INFINITY, false),
    ];

    for (value, expected_valid) in cases {
        let created = BossBar::new(
            Component::text("Boss"),
            BossBarColor::Purple,
            BossBarStyle::Progress,
            value,
        );
        assert_eq!(
            created.is_ok(),
            expected_valid,
            "unexpected BossBar::new validity for progress {value}"
        );
    }
}

#[test]
fn oracle_reentrancy_scheduler_self_cancel_and_sibling_cancel() -> SdkResult<()> {
    let mut scheduler = TestScheduler::new();
    let invocations = Arc::new(Mutex::new(0_u32));
    let invocations_cb = Arc::clone(&invocations);

    let task_id = scheduler.schedule(
        "oracle",
        TaskSchedule::Repeating {
            delay: 0,
            period: 1,
        },
        Box::new(move |handle: &mut TaskHandle| {
            if let Ok(mut count) = invocations_cb.lock() {
                *count += 1;
                if *count == 2 {
                    handle.cancel_self();
                }
            }
        }),
    )?;

    scheduler.advance(5);
    assert_eq!(invocations.lock().map(|c| *c).unwrap_or(0), 2);
    assert!(!scheduler.is_scheduled(task_id));

    let mut sibling_scheduler = TestScheduler::new();
    let a_count = Arc::new(Mutex::new(0_u32));
    let b_after_cancel = Arc::new(Mutex::new(0_u32));
    let b_cancelled = Arc::new(Mutex::new(false));

    let b_after_cb = Arc::clone(&b_after_cancel);
    let b_cancelled_cb = Arc::clone(&b_cancelled);
    let task_b = sibling_scheduler.schedule(
        "oracle",
        TaskSchedule::Repeating {
            delay: 1,
            period: 1,
        },
        Box::new(move |_handle: &mut TaskHandle| {
            if b_cancelled_cb.lock().map(|flag| *flag).unwrap_or(false)
                && let Ok(mut count) = b_after_cb.lock()
            {
                *count += 1;
            }
        }),
    )?;

    let a_count_cb = Arc::clone(&a_count);
    let b_cancelled_a = Arc::clone(&b_cancelled);
    sibling_scheduler.schedule(
        "oracle",
        TaskSchedule::Repeating {
            delay: 0,
            period: 1,
        },
        Box::new(move |handle: &mut TaskHandle| {
            if let Ok(mut count) = a_count_cb.lock() {
                *count += 1;
                if *count == 1 {
                    handle.cancel(task_b);
                    if let Ok(mut flag) = b_cancelled_a.lock() {
                        *flag = true;
                    }
                }
            }
        }),
    )?;

    sibling_scheduler.advance(3);
    assert_eq!(a_count.lock().map(|c| *c).unwrap_or(0), 3);
    assert_eq!(b_after_cancel.lock().map(|c| *c).unwrap_or(99), 0);
    assert!(!sibling_scheduler.is_scheduled(task_b));
    Ok(())
}

#[test]
fn oracle_reentrancy_event_bus_nested_dispatch() {
    struct EventA;
    struct EventB;

    let trace = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut host = LiveServerHost::new();

    let trace_b_low = Arc::clone(&trace);
    host.event_bus_mut().subscribe(
        "oracle",
        EventPriority::Lowest,
        move |_: &mut EventB, _ctx: &mut dyn ServerContext| {
            if let Ok(mut log) = trace_b_low.lock() {
                log.push("EventB:Lowest".to_string());
            }
        },
    );
    let trace_b_mon = Arc::clone(&trace);
    host.event_bus_mut().subscribe(
        "oracle",
        EventPriority::Monitor,
        move |_: &mut EventB, _ctx: &mut dyn ServerContext| {
            if let Ok(mut log) = trace_b_mon.lock() {
                log.push("EventB:Monitor".to_string());
            }
        },
    );

    let trace_a_low = Arc::clone(&trace);
    host.event_bus_mut().subscribe(
        "oracle",
        EventPriority::Lowest,
        move |_: &mut EventA, ctx: &mut dyn ServerContext| {
            if let Ok(mut log) = trace_a_low.lock() {
                log.push("EventA:Lowest".to_string());
            }
            let mut inner = EventB;
            let _ = dispatch_event(ctx, &mut inner);
        },
    );
    let trace_a_mon = Arc::clone(&trace);
    host.event_bus_mut().subscribe(
        "oracle",
        EventPriority::Monitor,
        move |_: &mut EventA, _ctx: &mut dyn ServerContext| {
            if let Ok(mut log) = trace_a_mon.lock() {
                log.push("EventA:Monitor".to_string());
            }
        },
    );

    let mut outer = EventA;
    let _ = dispatch_event(&mut host, &mut outer);

    let recorded = trace.lock().map(|log| log.clone()).unwrap_or_default();
    assert_eq!(
        recorded,
        vec![
            "EventA:Lowest",
            "EventB:Lowest",
            "EventB:Monitor",
            "EventA:Monitor"
        ]
    );
}
