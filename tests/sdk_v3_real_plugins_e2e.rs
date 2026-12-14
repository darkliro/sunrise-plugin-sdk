#![deny(clippy::unwrap_used, clippy::expect_used)]

use sunrise_plugin_sdk::events::entity::EntityDamageByEntityEvent;
use sunrise_plugin_sdk::inventory::{ClickType, InventoryAction};
use sunrise_plugin_sdk::prelude::*;

struct JoinWelcomePlugin {
    meta: PluginMeta,
    spawn: Location,
}

impl Plugin for JoinWelcomePlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let spawn = self.spawn.clone();
        let folia = ctx.folia_handle();
        ctx.subscribe::<PlayerJoinEvent>(EventPriority::Normal, move |ev, server| {
            let player_id = ev.player;
            let spawn = spawn.clone();
            server.with_player(player_id, &mut |player| {
                let _ = player.teleport(spawn.clone());
                player.send_title(&Title::new(
                    Component::text("Welcome"),
                    Component::text("Enjoy Sunrise!"),
                    10,
                    40,
                    10,
                ));
            });
            let _ = folia.submit(
                FoliaTaskTarget::Global,
                Box::new(move |delayed_ctx| {
                    delayed_ctx.with_player(player_id, &mut |player| {
                        player.set_exp_level(5);
                        player.send_component(&Component::text("Starter XP granted!"));
                    });
                }),
            );
        });
        Ok(())
    }
}

struct ShopGuiPlugin {
    meta: PluginMeta,
}

impl Plugin for ShopGuiPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        ctx.subscribe_cancellable::<InventoryClickEvent>(
            EventPriority::Normal,
            false,
            move |ev, server| {
                let is_shop = matches!(
                    &ev.holder,
                    Some(InventoryHolder::Custom { plugin, tag })
                        if plugin == "shop" && tag == "main"
                );
                if !is_shop || ev.clicked_section != Some(InventorySection::Top) {
                    return;
                }
                ev.set_cancelled(true);

                let Ok(material) = MaterialId::minecraft("leather_chestplate") else {
                    return;
                };
                let Ok(trim_mat) = NamespacedKey::minecraft("gold") else {
                    return;
                };
                let Ok(trim_pat) = NamespacedKey::minecraft("silence") else {
                    return;
                };
                let Ok(base) = ItemStack::new(material, 1) else {
                    return;
                };
                let chestplate = base
                    .with_damage(12)
                    .with_max_damage(80)
                    .with_dyed_color((220, 40, 60))
                    .with_trim(ArmorTrim {
                        material: trim_mat,
                        pattern: trim_pat,
                    });

                let mut chestplate = Some(chestplate);
                server.with_player(ev.player, &mut |player| {
                    let Some(chestplate) = chestplate.take() else {
                        return;
                    };
                    let _ = player.inventory_mut().add_item(chestplate, 1);
                });
            },
        );
        Ok(())
    }
}

struct ProtectionPlugin {
    meta: PluginMeta,
    protected_material: MaterialId,
}

impl Plugin for ProtectionPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let protected = self.protected_material.clone();
        ctx.subscribe_cancellable::<BlockBreakEvent>(
            EventPriority::High,
            false,
            move |ev, server| {
                let world_id = ev.world.clone();
                let pos = ev.pos;
                server.with_world(&world_id, &mut |world| {
                    if world.get_block(pos).material == protected {
                        ev.set_cancelled(true);
                    }
                });
            },
        );

        ctx.subscribe_cancellable::<EntityDamageEvent>(
            EventPriority::Normal,
            false,
            move |ev, _server| {
                ev.final_damage = ev.damage * 2.0;
                if ev.cause == DamageCause::EntityAttack {
                    ev.set_cancelled(true);
                }
            },
        );

        Ok(())
    }
}

#[test]
fn real_plugin_1_join_welcome_teleports_titles_and_schedules_folia_task() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    host.server_mut()
        .add_world(MockWorld::new(world_id.clone()));

    let player_id = PlayerId(101);
    let initial_loc = Location::new(world_id.clone(), 50.0, 70.0, 50.0, 0.0, 0.0);
    let spawn_loc = Location::new(world_id, 0.5, 64.0, 0.5, 90.0, 0.0);
    host.server_mut()
        .add_player(MockPlayer::new(player_id, "Alex", initial_loc));

    let mut manager = PluginManager::new();
    manager.register(Box::new(JoinWelcomePlugin {
        meta: PluginMeta::new("join-welcome", "1.0.0").with_api_version(ApiVersion::new(7, 0)),
        spawn: spawn_loc.clone(),
    }))?;
    manager.enable_all(&mut host)?;

    let mut join = PlayerJoinEvent {
        player: player_id,
        join_message: Some(Component::text("Alex joined")),
    };
    dispatch_event_observe(&mut host, &mut join)?;

    let player = host
        .server()
        .mock_player(player_id)
        .ok_or_else(|| SdkError::PluginError("player".to_string()))?;
    assert_eq!(player.location(), spawn_loc);
    assert_eq!(player.sent_titles().len(), 1);
    assert_eq!(player.sent_titles()[0].title.to_plain_text(), "Welcome");
    assert_eq!(player.exp_level(), 0);

    host.advance_folia(1);

    let player = host
        .server()
        .mock_player(player_id)
        .ok_or_else(|| SdkError::PluginError("player".to_string()))?;
    assert_eq!(player.exp_level(), 5);

    manager.disable_all(&mut host)?;
    Ok(())
}

#[test]
fn real_plugin_2_shop_gui_cancels_top_click_and_gives_styled_chestplate() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    host.server_mut()
        .add_world(MockWorld::new(world_id.clone()));

    let player_id = PlayerId(202);
    let loc = Location::new(world_id, 0.0, 64.0, 0.0, 0.0, 0.0);
    host.server_mut()
        .add_player(MockPlayer::new(player_id, "Steve", loc));

    let mut manager = PluginManager::new();
    manager.register(Box::new(ShopGuiPlugin {
        meta: PluginMeta::new("shop", "1.0.0").with_api_version(ApiVersion::new(7, 0)),
    }))?;
    manager.enable_all(&mut host)?;

    let holder = InventoryHolder::Custom {
        plugin: "shop".to_string(),
        tag: "main".to_string(),
    };
    let mut top_inv = Inventory::new(InventoryKind::Chest(3)).with_holder(holder.clone());
    top_inv.set(
        0,
        Some(ItemStack::new(
            MaterialId::minecraft("leather_chestplate")?,
            1,
        )?),
    )?;

    let mut top_inv = Some(top_inv);
    let mut opened: Option<SdkResult<InventoryId>> = None;
    assert!(host.server_mut().with_player(player_id, &mut |player| {
        let Some(top_inv) = top_inv.take() else {
            return;
        };
        opened = Some(player.open_inventory(top_inv, Component::text("Main Shop")));
    }));
    let inv_id = opened.ok_or_else(|| SdkError::PluginError("player".to_string()))??;

    let mut view_title = None;
    let mut view_holder = None;
    assert!(host.server_mut().with_player(player_id, &mut |player| {
        if let Some(view) = player.open_view() {
            view_title = Some(view.title.to_plain_text());
            view_holder = Some(view.top.holder().cloned());
        }
    }));
    assert_eq!(view_title.as_deref(), Some("Main Shop"));
    assert_eq!(view_holder, Some(Some(holder.clone())));

    let mut click = InventoryClickEvent {
        player: player_id,
        inventory_id: inv_id,
        inventory_kind: InventoryKind::Chest(3),
        holder: Some(holder),
        title: Some(Component::text("Main Shop")),
        clicked_section: Some(InventorySection::Top),
        slot: 0,
        raw_slot: 0,
        click: ClickType::Left,
        action: InventoryAction::PickupAll,
        current_item: Some(ItemStack::new(
            MaterialId::minecraft("leather_chestplate")?,
            1,
        )?),
        cursor: None,
        hotbar_button: None,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut click)?;
    assert!(click.is_cancelled());

    let mut given = None;
    assert!(host.server_mut().with_player(player_id, &mut |player| {
        given = player.inventory().get(0).ok().flatten().cloned();
    }));
    let given = given.ok_or_else(|| SdkError::PluginError("chestplate".to_string()))?;
    assert_eq!(given.material, MaterialId::minecraft("leather_chestplate")?);
    assert_eq!(given.components.damage, Some(12));
    assert_eq!(given.components.max_damage, Some(80));
    assert_eq!(given.components.dyed_color, Some((220, 40, 60)));
    assert_eq!(
        given.components.trim,
        Some(ArmorTrim {
            material: NamespacedKey::minecraft("gold")?,
            pattern: NamespacedKey::minecraft("silence")?,
        })
    );

    manager.disable_all(&mut host)?;
    Ok(())
}

#[test]
fn real_plugin_3_protection_cancels_protected_block_and_pvp_sub_event() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world_id = WorldId::new("overworld")?;
    let bedrock = MaterialId::minecraft("bedrock")?;
    let stone = MaterialId::minecraft("stone")?;

    let mut world = MockWorld::new(world_id.clone());
    world.set_block(BlockPos::new(0, 0, 0), BlockState::new(bedrock.clone()))?;
    world.set_block(BlockPos::new(1, 64, 1), BlockState::new(stone.clone()))?;
    host.server_mut().add_world(world);

    let mut manager = PluginManager::new();
    manager.register(Box::new(ProtectionPlugin {
        meta: PluginMeta::new("protection", "1.0.0").with_api_version(ApiVersion::new(7, 0)),
        protected_material: bedrock.clone(),
    }))?;
    manager.enable_all(&mut host)?;

    let mut break_bedrock = BlockBreakEvent {
        pos: BlockPos::new(0, 0, 0),
        world: world_id.clone(),
        block: BlockState::new(bedrock),
        player: PlayerId(303),
        drop_items: true,
        exp_to_drop: 0,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut break_bedrock)?;
    assert!(break_bedrock.is_cancelled());

    let mut break_stone = BlockBreakEvent {
        pos: BlockPos::new(1, 64, 1),
        world: world_id,
        block: BlockState::new(stone),
        player: PlayerId(303),
        drop_items: true,
        exp_to_drop: 0,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut break_stone)?;
    assert!(!break_stone.is_cancelled());

    let mut pvp = EntityDamageByEntityEvent {
        entity_id: EntityId(10),
        damager_id: EntityId(20),
        world: WorldId::new("overworld")?,
        pos: BlockPos::new(0, 64, 0),
        damage: 6.0,
        final_damage: 6.0,
        cause: DamageCause::EntityAttack,
        source: DamageSource::new(NamespacedKey::minecraft("player_attack")?, None, None, None)?,
        cancelled: false,
    };
    dispatch_sub_event(&mut host, &mut pvp)?;
    assert!((pvp.final_damage - 12.0).abs() < 1e-9);
    assert!(pvp.is_cancelled());

    manager.disable_all(&mut host)?;
    Ok(())
}
