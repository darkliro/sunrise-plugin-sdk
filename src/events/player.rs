use std::fmt;
use std::sync::Arc;

use crate::block_data::BlockFace;
use crate::component::Component;
use crate::entity::{EntityId, EquipmentSlot};
use crate::event::Cancellable;
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::spatial::{BlockPos, Location};
use crate::world_services::GameMode;

macro_rules! impl_cancellable {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Cancellable for $ty {
                fn is_cancelled(&self) -> bool {
                    self.cancelled
                }

                fn set_cancelled(&mut self, cancelled: bool) {
                    self.cancelled = cancelled;
                }
            }
        )*
    };
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LoginResult {
    #[default]
    Allowed,
    KickFull,
    KickBanned,
    KickWhitelist,
    KickOther,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EventResult {
    Deny,
    #[default]
    Default,
    Allow,
}

pub type ChatRenderer = Arc<dyn Fn(PlayerId, &Component, &Component) -> Component + Send + Sync>;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum InteractAction {
    LeftClickBlock,
    RightClickBlock,
    LeftClickAir,
    RightClickAir,
    Physical,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TeleportCause {
    Plugin,
    Command,
    EnderPearl,
    NetherPortal,
    EndPortal,
    Spectate,
    ChorusFruit,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AsyncPlayerPreLoginEvent {
    pub player: PlayerId,
    pub name: String,
    pub result: LoginResult,
    pub kick_message: Component,
}

impl AsyncPlayerPreLoginEvent {
    pub const fn is_async(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerLoginEvent {
    pub player: PlayerId,
    pub name: String,
    pub result: LoginResult,
    pub kick_message: Component,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerJoinEvent {
    pub player: PlayerId,
    pub join_message: Option<Component>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerQuitEvent {
    pub player: PlayerId,
    pub quit_message: Option<Component>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerKickEvent {
    pub player: PlayerId,
    pub reason: Component,
    pub leave_message: Option<Component>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerMoveEvent {
    pub player: PlayerId,
    pub from: Location,
    pub to: Location,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerTeleportEvent {
    pub player: PlayerId,
    pub from: Location,
    pub to: Location,
    pub cause: TeleportCause,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerRespawnEvent {
    pub player: PlayerId,
    pub respawn_location: Location,
    pub is_bed_spawn: bool,
    pub is_anchor_spawn: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerDeathEvent {
    pub player: PlayerId,
    pub drops: Vec<ItemStack>,
    pub keep_inventory: bool,
    pub dropped_exp: u32,
    pub death_message: Option<Component>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerInteractEvent {
    pub player: PlayerId,
    pub world: WorldId,
    pub action: InteractAction,
    pub hand: EquipmentSlot,
    pub clicked_block: Option<BlockPos>,
    pub block_face: Option<BlockFace>,
    pub item: Option<ItemStack>,
    pub use_interacted_block: EventResult,
    pub use_item_in_hand: EventResult,
}

impl Cancellable for PlayerInteractEvent {
    fn is_cancelled(&self) -> bool {
        self.use_interacted_block == EventResult::Deny && self.use_item_in_hand == EventResult::Deny
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        let result = if cancelled {
            EventResult::Deny
        } else {
            EventResult::Default
        };
        self.use_interacted_block = result;
        self.use_item_in_hand = result;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerInteractEntityEvent {
    pub player: PlayerId,
    pub entity: EntityId,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerDropItemEvent {
    pub player: PlayerId,
    pub item: ItemStack,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerItemConsumeEvent {
    pub player: PlayerId,
    pub item: ItemStack,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerItemHeldEvent {
    pub player: PlayerId,
    pub previous_slot: u8,
    pub new_slot: u8,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerSwapHandItemsEvent {
    pub player: PlayerId,
    pub main_hand_item: Option<ItemStack>,
    pub off_hand_item: Option<ItemStack>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerCommandPreprocessEvent {
    pub player: PlayerId,
    pub message: String,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerGameModeChangeEvent {
    pub player: PlayerId,
    pub new_game_mode: GameMode,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerToggleSneakEvent {
    pub player: PlayerId,
    pub is_sneaking: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerToggleSprintEvent {
    pub player: PlayerId,
    pub is_sprinting: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerToggleFlightEvent {
    pub player: PlayerId,
    pub is_flying: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerExpChangeEvent {
    pub player: PlayerId,
    pub amount: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerLevelChangeEvent {
    pub player: PlayerId,
    pub old_level: i32,
    pub new_level: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerChangedWorldEvent {
    pub player: PlayerId,
    pub from: WorldId,
    pub to: WorldId,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerBucketFillEvent {
    pub player: PlayerId,
    pub world: WorldId,
    pub block: BlockPos,
    pub block_face: BlockFace,
    pub bucket: ItemStack,
    pub item_stack: Option<ItemStack>,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerBucketEmptyEvent {
    pub player: PlayerId,
    pub world: WorldId,
    pub block: BlockPos,
    pub block_face: BlockFace,
    pub bucket: ItemStack,
    pub item_stack: Option<ItemStack>,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerArmorStandManipulateEvent {
    pub player: PlayerId,
    pub armor_stand: EntityId,
    pub player_item: Option<ItemStack>,
    pub armor_stand_item: Option<ItemStack>,
    pub slot: EquipmentSlot,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AsyncChatEvent {
    pub player: PlayerId,
    pub message: Component,
    pub original_message: Component,
    pub viewers: Vec<PlayerId>,
    #[cfg_attr(feature = "serde", serde(skip))]
    pub renderer: Option<ChatRenderer>,
    pub cancelled: bool,
}

impl fmt::Debug for AsyncChatEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AsyncChatEvent")
            .field("player", &self.player)
            .field("message", &self.message)
            .field("original_message", &self.original_message)
            .field("viewers", &self.viewers)
            .field("has_renderer", &self.renderer.is_some())
            .field("cancelled", &self.cancelled)
            .finish()
    }
}

impl PartialEq for AsyncChatEvent {
    fn eq(&self, other: &Self) -> bool {
        self.player == other.player
            && self.message == other.message
            && self.original_message == other.original_message
            && self.viewers == other.viewers
            && self.cancelled == other.cancelled
    }
}

impl Eq for AsyncChatEvent {}

impl AsyncChatEvent {
    pub const fn is_async(&self) -> bool {
        true
    }

    pub fn render(&self, display_name: &Component) -> Component {
        if let Some(renderer) = &self.renderer {
            renderer(self.player, display_name, &self.message)
        } else {
            Component::text("<")
                .append(display_name.clone())
                .append(Component::text("> "))
                .append(self.message.clone())
        }
    }
}

/// A tool or armour piece reached zero durability in `player`'s inventory.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerItemBreakEvent {
    pub player: PlayerId,
    pub item: ItemStack,
}

/// A player picked up an arrow entity. Arrows are entities rather than item stacks, so this is
/// separate from [`EntityPickupItemEvent`](crate::events::entity::EntityPickupItemEvent).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerPickupArrowEvent {
    pub player: PlayerId,
    pub arrow: EntityId,
    /// The arrow item the pickup produced, including its type and metadata.
    pub item: ItemStack,
    pub cancelled: bool,
}

/// A player removed the book from a lectern at `pos`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerTakeLecternBookEvent {
    pub player: PlayerId,
    pub world: WorldId,
    pub pos: BlockPos,
    pub book: ItemStack,
    pub cancelled: bool,
}

/// A raw plugin-channel message a client sent to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PluginMessageEvent {
    pub player: PlayerId,
    pub channel: String,
    pub data: Vec<u8>,
}

/// A client registered a plugin channel it can receive.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerRegisterChannelEvent {
    pub player: PlayerId,
    pub channel: String,
}

/// A client unregistered a plugin channel.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerUnregisterChannelEvent {
    pub player: PlayerId,
    pub channel: String,
}

impl_cancellable!(
    PlayerPickupArrowEvent,
    PlayerTakeLecternBookEvent,
    PlayerKickEvent,
    PlayerMoveEvent,
    PlayerTeleportEvent,
    PlayerDeathEvent,
    PlayerInteractEntityEvent,
    PlayerBucketFillEvent,
    PlayerBucketEmptyEvent,
    PlayerArmorStandManipulateEvent,
    PlayerDropItemEvent,
    PlayerItemConsumeEvent,
    PlayerItemHeldEvent,
    PlayerSwapHandItemsEvent,
    PlayerCommandPreprocessEvent,
    PlayerGameModeChangeEvent,
    PlayerToggleSneakEvent,
    PlayerToggleSprintEvent,
    PlayerToggleFlightEvent,
    AsyncChatEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event, dispatch_event_observe};
    use crate::item::MaterialId;
    use crate::live_host::LiveServerHost;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn async_events_report_async() {
        let pre_login = AsyncPlayerPreLoginEvent {
            player: PlayerId(1),
            name: "Alice".to_string(),
            result: LoginResult::Allowed,
            kick_message: Component::empty(),
        };
        assert!(pre_login.is_async());

        let chat = AsyncChatEvent {
            player: PlayerId(1),
            message: Component::text("hello"),
            original_message: Component::text("hello"),
            viewers: vec![PlayerId(1), PlayerId(2)],
            renderer: None,
            cancelled: false,
        };
        assert!(chat.is_async());
    }

    #[test]
    fn event_bus_mutates_join_and_chat_events() {
        let mut host = LiveServerHost::new();
        host.subscribe::<PlayerJoinEvent>("welcome", EventPriority::Normal, |event, _| {
            event.join_message = Some(Component::text("Welcome!"));
        });
        host.subscribe_cancellable::<AsyncChatEvent>(
            "chat-filter",
            EventPriority::Normal,
            true,
            |event, _| {
                event.message = Component::text("[filtered]");
                event.viewers.retain(|id| *id != PlayerId(2));
            },
        );

        let mut join = PlayerJoinEvent {
            player: PlayerId(1),
            join_message: None,
        };
        let _ = dispatch_event_observe(&mut host, &mut join);
        assert_eq!(join.join_message, Some(Component::text("Welcome!")));

        let mut chat = AsyncChatEvent {
            player: PlayerId(1),
            message: Component::text("raw"),
            original_message: Component::text("raw"),
            viewers: vec![PlayerId(1), PlayerId(2)],
            renderer: None,
            cancelled: false,
        };
        let _ = dispatch_event(&mut host, &mut chat);
        assert_eq!(chat.message, Component::text("[filtered]"));
        assert_eq!(chat.original_message, Component::text("raw"));
        assert_eq!(chat.viewers, vec![PlayerId(1)]);
    }

    #[test]
    fn ignore_cancelled_and_uncancelling_on_player_move() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let skipped_handler_ran = Arc::new(AtomicBool::new(false));
        let skipped_flag = Arc::clone(&skipped_handler_ran);
        let final_handler_ran = Arc::new(AtomicBool::new(false));
        let final_flag = Arc::clone(&final_handler_ran);

        host.subscribe_cancellable::<PlayerMoveEvent>(
            "guard",
            EventPriority::Low,
            false,
            |event, _| {
                event.set_cancelled(true);
            },
        );
        host.subscribe_cancellable::<PlayerMoveEvent>(
            "skipped",
            EventPriority::Normal,
            true,
            move |_event, _| {
                skipped_flag.store(true, Ordering::SeqCst);
            },
        );
        host.subscribe_cancellable::<PlayerMoveEvent>(
            "override",
            EventPriority::High,
            false,
            |event, _| {
                event.set_cancelled(false);
                event.to.x = 42.0;
            },
        );
        host.subscribe_cancellable::<PlayerMoveEvent>(
            "after-uncancel",
            EventPriority::Highest,
            true,
            move |_event, _| {
                final_flag.store(true, Ordering::SeqCst);
            },
        );

        let world = WorldId::new("world")?;
        let mut event = PlayerMoveEvent {
            player: PlayerId(7),
            from: Location::new(world.clone(), 0.0, 64.0, 0.0, 0.0, 0.0),
            to: Location::new(world, 1.0, 64.0, 0.0, 0.0, 0.0),
            cancelled: false,
        };
        let _ = dispatch_event(&mut host, &mut event);

        assert!(!event.is_cancelled());
        assert!(!skipped_handler_ran.load(Ordering::SeqCst));
        assert!(final_handler_ran.load(Ordering::SeqCst));
        assert_eq!(event.to.x, 42.0);
        Ok(())
    }

    #[test]
    fn player_interact_event_uses_event_result_for_cancellable() -> SdkResult<()> {
        let world = WorldId::new("world")?;
        let mut event = PlayerInteractEvent {
            player: PlayerId(1),
            world,
            action: InteractAction::RightClickBlock,
            hand: EquipmentSlot::Hand,
            clicked_block: Some(BlockPos::new(1, 64, 2)),
            block_face: Some(BlockFace::Up),
            item: None,
            use_interacted_block: EventResult::Default,
            use_item_in_hand: EventResult::Default,
        };
        assert!(!event.is_cancelled());
        event.use_interacted_block = EventResult::Deny;
        assert!(!event.is_cancelled());
        event.set_cancelled(true);
        assert!(event.is_cancelled());
        assert_eq!(event.use_interacted_block, EventResult::Deny);
        assert_eq!(event.use_item_in_hand, EventResult::Deny);
        event.set_cancelled(false);
        assert!(!event.is_cancelled());
        assert_eq!(event.use_interacted_block, EventResult::Default);
        assert_eq!(event.use_item_in_hand, EventResult::Default);
        Ok(())
    }

    #[test]
    fn async_chat_event_render_default_and_custom() {
        let mut chat = AsyncChatEvent {
            player: PlayerId(1),
            message: Component::text("hello"),
            original_message: Component::text("hello"),
            viewers: vec![PlayerId(1)],
            renderer: None,
            cancelled: false,
        };
        assert_eq!(
            chat.render(&Component::text("Alice")).to_plain_text(),
            "<Alice> hello"
        );
        chat.renderer = Some(Arc::new(|_player, display_name, message| {
            Component::text("[VIP] ")
                .append(display_name.clone())
                .append(Component::text(": "))
                .append(message.clone())
        }));
        assert_eq!(
            chat.render(&Component::text("Alice")).to_plain_text(),
            "[VIP] Alice: hello"
        );
    }

    #[test]
    fn protection_events_are_cancellable() -> SdkResult<()> {
        let world = WorldId::new("world")?;
        let bucket = ItemStack::new(
            crate::item::MaterialId::new(crate::pdc::NamespacedKey::new("minecraft", "bucket")?),
            1,
        )?;
        let mut fill = PlayerBucketFillEvent {
            player: PlayerId(1),
            world: world.clone(),
            block: BlockPos::new(0, 64, 0),
            block_face: BlockFace::Up,
            bucket: bucket.clone(),
            item_stack: None,
            hand: EquipmentSlot::Hand,
            cancelled: false,
        };
        fill.set_cancelled(true);
        assert!(fill.is_cancelled());

        let mut empty = PlayerBucketEmptyEvent {
            player: PlayerId(1),
            world,
            block: BlockPos::new(0, 64, 0),
            block_face: BlockFace::Up,
            bucket,
            item_stack: None,
            hand: EquipmentSlot::Hand,
            cancelled: false,
        };
        empty.set_cancelled(true);
        assert!(empty.is_cancelled());

        let mut stand = PlayerArmorStandManipulateEvent {
            player: PlayerId(1),
            armor_stand: EntityId(9),
            player_item: None,
            armor_stand_item: None,
            slot: EquipmentSlot::Chest,
            hand: EquipmentSlot::Hand,
            cancelled: false,
        };
        stand.set_cancelled(true);
        assert!(stand.is_cancelled());
        Ok(())
    }

    #[test]
    fn item_break_lectern_arrow_and_channel_payloads_round_trip() -> SdkResult<()> {
        let book = ItemStack::new(MaterialId::minecraft("writable_book")?, 1)?;
        let broken = ItemStack::new(MaterialId::minecraft("diamond_pickaxe")?, 1)?;

        let item_break = PlayerItemBreakEvent {
            player: PlayerId(4),
            item: broken,
        };
        assert_eq!(
            item_break.item.material.to_string(),
            "minecraft:diamond_pickaxe"
        );

        let mut lectern = PlayerTakeLecternBookEvent {
            player: PlayerId(4),
            world: WorldId::new("world")?,
            pos: BlockPos::new(1, 65, 1),
            book: book.clone(),
            cancelled: false,
        };
        lectern.set_cancelled(true);
        assert!(lectern.is_cancelled());

        let mut arrow = PlayerPickupArrowEvent {
            player: PlayerId(4),
            arrow: EntityId(88),
            item: book,
            cancelled: false,
        };
        arrow.set_cancelled(true);
        assert!(arrow.is_cancelled());

        let message = PluginMessageEvent {
            player: PlayerId(4),
            channel: "coreprotect:handshake".to_owned(),
            data: vec![0, 1, 2, 3],
        };
        assert_eq!(message.data.len(), 4);
        let register = PlayerRegisterChannelEvent {
            player: PlayerId(4),
            channel: "coreprotect:data".to_owned(),
        };
        assert_eq!(register.channel, "coreprotect:data");
        let unregister = PlayerUnregisterChannelEvent {
            player: PlayerId(4),
            channel: register.channel.clone(),
        };
        assert_eq!(unregister.channel, register.channel);
        Ok(())
    }
}
