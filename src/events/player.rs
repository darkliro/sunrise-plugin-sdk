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
pub enum LoginResult {
    #[default]
    Allowed,
    KickFull,
    KickBanned,
    KickWhitelist,
    KickOther,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum InteractAction {
    LeftClickBlock,
    RightClickBlock,
    LeftClickAir,
    RightClickAir,
    Physical,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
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
    pub action: InteractAction,
    pub hand: EquipmentSlot,
    pub clicked_block: Option<BlockPos>,
    pub block_face: Option<BlockFace>,
    pub item: Option<ItemStack>,
    pub cancelled: bool,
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

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AsyncChatEvent {
    pub player: PlayerId,
    pub message: Component,
    pub original_message: Component,
    pub viewers: Vec<PlayerId>,
    pub cancelled: bool,
}

impl AsyncChatEvent {
    pub const fn is_async(&self) -> bool {
        true
    }
}

impl_cancellable!(
    PlayerKickEvent,
    PlayerMoveEvent,
    PlayerTeleportEvent,
    PlayerDeathEvent,
    PlayerInteractEvent,
    PlayerInteractEntityEvent,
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
    use crate::event::{EventPriority, dispatch_event};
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
            cancelled: false,
        };
        assert!(chat.is_async());
    }

    #[test]
    fn event_bus_mutates_join_and_chat_events() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe::<PlayerJoinEvent>("welcome", EventPriority::Normal, |event, _| {
            event.join_message = Some(Component::text("Welcome!"));
        });
        host.event_bus_mut().subscribe_cancellable::<AsyncChatEvent>(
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
        let _ = dispatch_event(&mut host, &mut join);
        assert_eq!(join.join_message, Some(Component::text("Welcome!")));

        let mut chat = AsyncChatEvent {
            player: PlayerId(1),
            message: Component::text("raw"),
            original_message: Component::text("raw"),
            viewers: vec![PlayerId(1), PlayerId(2)],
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

        host.event_bus_mut().subscribe_cancellable::<PlayerMoveEvent>("guard", EventPriority::Low, false, |event, _| {
            event.set_cancelled(true);
        });
        host.event_bus_mut().subscribe_cancellable::<PlayerMoveEvent>(
            "skipped",
            EventPriority::Normal,
            true,
            move |_event, _| {
                skipped_flag.store(true, Ordering::SeqCst);
            },
        );
        host.event_bus_mut().subscribe_cancellable::<PlayerMoveEvent>(
            "override",
            EventPriority::High,
            false,
            |event, _| {
                event.set_cancelled(false);
                event.to.x = 42.0;
            },
        );
        host.event_bus_mut().subscribe_cancellable::<PlayerMoveEvent>(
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
}
