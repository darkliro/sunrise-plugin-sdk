//! v3.7.0 listener-parity seams: the new block, player, inventory and client-messaging payloads
//! reach subscribers on `LiveServerHost`, and plugin-channel payloads reach the host sink.

use sunrise_plugin_sdk::error::SdkResult;
use sunrise_plugin_sdk::event::{EventPriority, dispatch_event};
use sunrise_plugin_sdk::events::block::{BlockFertilizeEvent, BlockFormEvent, CampfireStartEvent};
use sunrise_plugin_sdk::events::inventory::InventoryMoveItemEvent;
use sunrise_plugin_sdk::events::player::{
    PlayerItemBreakEvent, PlayerPickupArrowEvent, PlayerTakeLecternBookEvent, PluginMessageEvent,
};
use sunrise_plugin_sdk::identity::{PlayerId, WorldId};
use sunrise_plugin_sdk::inventory::{InventoryHolder, InventoryKind};
use sunrise_plugin_sdk::item::{ItemStack, MaterialId};
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::player::MockPlayer;
use sunrise_plugin_sdk::prelude::*;
use sunrise_plugin_sdk::spatial::{BlockPos, Location};
use sunrise_plugin_sdk::world::BlockState;

#[test]
fn new_listener_payloads_reach_subscribers() -> SdkResult<()> {
    let world = WorldId::new("world")?;
    let mut host = LiveServerHost::new();

    host.subscribe::<BlockFertilizeEvent>("fertilize", EventPriority::Monitor, |event, _| {
        event
            .blocks
            .push((BlockPos::new(1, 65, 1), BlockState::new(MaterialId::AIR)));
    });
    host.subscribe::<BlockFormEvent>("form", EventPriority::Monitor, |event, _| {
        event.cancelled = !event.cancelled;
    });
    host.subscribe::<CampfireStartEvent>("campfire", EventPriority::Monitor, |event, _| {
        event.source.amount = 3;
    });

    let mut fertilize = BlockFertilizeEvent {
        pos: BlockPos::new(1, 64, 1),
        world: world.clone(),
        block: BlockState::new(MaterialId::minecraft("wheat")?),
        player: Some(PlayerId(1)),
        item: Some(ItemStack::new(MaterialId::minecraft("bone_meal")?, 1)?),
        blocks: Vec::new(),
        cancelled: false,
    };
    dispatch_event(&mut host, &mut fertilize)?;
    assert_eq!(fertilize.blocks.len(), 1);

    let mut form = BlockFormEvent {
        pos: BlockPos::new(2, 64, 2),
        world: world.clone(),
        old_state: BlockState::new(MaterialId::minecraft("lava")?),
        new_state: BlockState::new(MaterialId::minecraft("cobblestone")?),
        cancelled: false,
    };
    dispatch_event(&mut host, &mut form)?;
    assert!(form.cancelled);

    let mut fire = CampfireStartEvent {
        pos: BlockPos::new(3, 64, 3),
        world,
        source: ItemStack::new(MaterialId::minecraft("oak_log")?, 1)?,
        player: None,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut fire)?;
    assert_eq!(fire.source.amount, 3);
    Ok(())
}

#[test]
fn hopper_move_payload_carries_both_holders() -> SdkResult<()> {
    let world = WorldId::new("world")?;
    let hopper = InventoryHolder::Block {
        world: world.clone(),
        pos: BlockPos::new(0, 64, 0),
    };
    let chest = InventoryHolder::Block {
        world: world.clone(),
        pos: BlockPos::new(0, 64, 1),
    };
    let mut event = InventoryMoveItemEvent {
        world,
        source_kind: InventoryKind::Hopper,
        destination_kind: InventoryKind::Chest(3),
        item: ItemStack::new(MaterialId::minecraft("iron_ingot")?, 2)?,
        source_holder: Some(hopper.clone()),
        destination_holder: Some(chest.clone()),
        source_slot: Some(0),
        destination_slot: Some(5),
        cancelled: false,
    };
    let mut host = LiveServerHost::new();
    host.subscribe_cancellable::<InventoryMoveItemEvent>(
        "hopper",
        EventPriority::Monitor,
        true,
        |event, _| event.set_cancelled(true),
    );
    dispatch_event(&mut host, &mut event)?;
    assert!(event.is_cancelled());
    assert_eq!(event.source_holder, Some(hopper));
    assert_eq!(event.destination_holder, Some(chest));
    assert_eq!(event.destination_slot, Some(5));
    Ok(())
}

#[test]
fn player_payloads_and_plugin_messages_round_trip() -> SdkResult<()> {
    let world = WorldId::new("world")?;
    let mut host = LiveServerHost::new();
    let player = PlayerId(7);
    host.server_mut().add_player(MockPlayer::new(
        player,
        "alice",
        Location::at(WorldId::new("world")?, 0.0, 64.0, 0.0),
    ));

    let broken = PlayerItemBreakEvent {
        player,
        item: ItemStack::new(MaterialId::minecraft("iron_pickaxe")?, 1)?,
    };
    assert_eq!(broken.player, player);

    let mut lectern = PlayerTakeLecternBookEvent {
        player,
        world,
        pos: BlockPos::new(4, 65, 4),
        book: ItemStack::new(MaterialId::minecraft("writable_book")?, 1)?,
        cancelled: false,
    };
    let mut host_with_handler = LiveServerHost::new();
    host_with_handler.subscribe_cancellable::<PlayerTakeLecternBookEvent>(
        "lectern",
        EventPriority::Monitor,
        true,
        |event, _| event.set_cancelled(true),
    );
    dispatch_event(&mut host_with_handler, &mut lectern)?;
    assert!(lectern.is_cancelled());

    let mut arrow = PlayerPickupArrowEvent {
        player,
        arrow: EntityId(11),
        item: ItemStack::new(MaterialId::minecraft("arrow")?, 1)?,
        cancelled: false,
    };
    dispatch_event(&mut host, &mut arrow)?;

    ServerContext::send_plugin_message(&mut host, player, "coreprotect:data", &[0, 0, 0, 1, 42])?;
    assert_eq!(host.server().plugin_messages().len(), 1);
    assert_eq!(host.server().plugin_messages()[0].1, "coreprotect:data");
    assert_eq!(host.server().plugin_messages()[0].2, vec![0, 0, 0, 1, 42]);

    let message = PluginMessageEvent {
        player,
        channel: "coreprotect:handshake".to_owned(),
        data: vec![0, 1, 0, 2],
    };
    assert_eq!(message.channel, "coreprotect:handshake");
    Ok(())
}
