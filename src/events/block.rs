use crate::block_data::BlockFace;
use crate::component::Component;
use crate::entity::{EntityId, EquipmentSlot};
use crate::event::Cancellable;
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::spatial::BlockPos;
use crate::world::BlockState;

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

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockBreakEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub player: PlayerId,
    pub drop_items: bool,
    pub exp_to_drop: u32,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPlaceEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub replaced_state: BlockState,
    pub player: PlayerId,
    pub hand: EquipmentSlot,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockDamageEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub player: PlayerId,
    pub item_in_hand: Option<ItemStack>,
    pub insta_break: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockBurnEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub igniting_block: Option<BlockPos>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockIgniteEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub igniting_block: Option<BlockPos>,
    pub igniting_entity: Option<EntityId>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockExplodeEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub affected_blocks: Vec<BlockPos>,
    pub yield_ratio: f32,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockFromToEvent {
    pub from: BlockPos,
    pub to: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub face: BlockFace,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockGrowEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub old_state: BlockState,
    pub new_state: BlockState,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockSpreadEvent {
    pub source: BlockPos,
    pub pos: BlockPos,
    pub world: WorldId,
    pub new_state: BlockState,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockFadeEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub old_state: BlockState,
    pub new_state: BlockState,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPhysicsEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub source_pos: BlockPos,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockRedstoneEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub old_current: u8,
    pub new_current: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SignChangeEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub player: PlayerId,
    pub lines: [Component; 4],
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LeavesDecayEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub block: BlockState,
    pub cancelled: bool,
}

impl_cancellable!(
    BlockBreakEvent,
    BlockPlaceEvent,
    BlockDamageEvent,
    BlockBurnEvent,
    BlockIgniteEvent,
    BlockExplodeEvent,
    BlockFromToEvent,
    BlockGrowEvent,
    BlockSpreadEvent,
    BlockFadeEvent,
    BlockPhysicsEvent,
    SignChangeEvent,
    LeavesDecayEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventBus, EventPriority};
    use crate::item::MaterialId;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn event_bus_mutates_redstone_and_sign_events() -> SdkResult<()> {
        let mut bus = EventBus::new();
        bus.subscribe::<BlockRedstoneEvent>("redstone-boost", EventPriority::Normal, |event| {
            event.new_current = 15;
        });
        bus.subscribe_cancellable::<SignChangeEvent>(
            "sign-format",
            EventPriority::Normal,
            true,
            |event| {
                event.lines[0] = Component::text("[Shop]");
            },
        );

        let world = WorldId::new("world")?;
        let mut redstone = BlockRedstoneEvent {
            pos: BlockPos::new(1, 64, 2),
            world: world.clone(),
            old_current: 0,
            new_current: 4,
        };
        bus.dispatch(&mut redstone);
        assert_eq!(redstone.new_current, 15);

        let mut sign = SignChangeEvent {
            pos: BlockPos::new(1, 65, 2),
            world,
            player: PlayerId(3),
            lines: [
                Component::text("shop"),
                Component::empty(),
                Component::empty(),
                Component::empty(),
            ],
            cancelled: false,
        };
        bus.dispatch(&mut sign);
        assert_eq!(sign.lines[0], Component::text("[Shop]"));
        Ok(())
    }

    #[test]
    fn ignore_cancelled_and_uncancelling_on_block_break() -> SdkResult<()> {
        let mut bus = EventBus::new();
        let skipped_handler_ran = Arc::new(AtomicBool::new(false));
        let skipped_flag = Arc::clone(&skipped_handler_ran);
        let final_handler_ran = Arc::new(AtomicBool::new(false));
        let final_flag = Arc::clone(&final_handler_ran);

        bus.subscribe_cancellable::<BlockBreakEvent>(
            "region-protect",
            EventPriority::Low,
            false,
            |event| {
                event.set_cancelled(true);
            },
        );
        bus.subscribe_cancellable::<BlockBreakEvent>(
            "drops-modifier",
            EventPriority::Normal,
            true,
            move |event| {
                skipped_flag.store(true, Ordering::SeqCst);
                event.drop_items = false;
            },
        );
        bus.subscribe_cancellable::<BlockBreakEvent>(
            "admin-bypass",
            EventPriority::High,
            false,
            |event| {
                event.set_cancelled(false);
                event.exp_to_drop = 10;
            },
        );
        bus.subscribe_cancellable::<BlockBreakEvent>(
            "post-uncancel",
            EventPriority::Highest,
            true,
            move |_event| {
                final_flag.store(true, Ordering::SeqCst);
            },
        );

        let mut event = BlockBreakEvent {
            pos: BlockPos::new(10, 64, -5),
            world: WorldId::new("world")?,
            block: BlockState::new(MaterialId::minecraft("diamond_ore")?),
            player: PlayerId(9),
            drop_items: true,
            exp_to_drop: 0,
            cancelled: false,
        };
        bus.dispatch(&mut event);

        assert!(!event.is_cancelled());
        assert!(!skipped_handler_ran.load(Ordering::SeqCst));
        assert!(final_handler_ran.load(Ordering::SeqCst));
        assert!(event.drop_items);
        assert_eq!(event.exp_to_drop, 10);
        Ok(())
    }
}
