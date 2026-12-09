use crate::block_data::BlockFace;
use crate::component::Component;
use crate::entity::{EntityId, EquipmentSlot};
use crate::event::Cancellable;
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::spatial::{BlockPos, Vec3};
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

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPistonExtendEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub direction: BlockFace,
    pub blocks: Vec<BlockPos>,
    pub is_sticky: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPistonRetractEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub direction: BlockFace,
    pub blocks: Vec<BlockPos>,
    pub is_sticky: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockDispenseEvent {
    pub pos: BlockPos,
    pub world: WorldId,
    pub item: ItemStack,
    pub velocity: Vec3,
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
    BlockPistonExtendEvent,
    BlockPistonRetractEvent,
    BlockDispenseEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event};
    use crate::item::MaterialId;
    use crate::live_host::LiveServerHost;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn event_bus_mutates_redstone_and_sign_events() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe::<BlockRedstoneEvent>(
            "redstone-boost",
            EventPriority::Normal,
            |event, _| {
                event.new_current = 15;
            },
        );
        host.event_bus_mut()
            .subscribe_cancellable::<SignChangeEvent>(
                "sign-format",
                EventPriority::Normal,
                true,
                |event, _| {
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
        let _ = dispatch_event(&mut host, &mut redstone);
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
        let _ = dispatch_event(&mut host, &mut sign);
        assert_eq!(sign.lines[0], Component::text("[Shop]"));
        Ok(())
    }

    #[test]
    fn ignore_cancelled_and_uncancelling_on_block_break() -> SdkResult<()> {
        let mut host = LiveServerHost::new();
        let skipped_handler_ran = Arc::new(AtomicBool::new(false));
        let skipped_flag = Arc::clone(&skipped_handler_ran);
        let final_handler_ran = Arc::new(AtomicBool::new(false));
        let final_flag = Arc::clone(&final_handler_ran);

        host.event_bus_mut()
            .subscribe_cancellable::<BlockBreakEvent>(
                "region-protect",
                EventPriority::Low,
                false,
                |event, _| {
                    event.set_cancelled(true);
                },
            );
        host.event_bus_mut()
            .subscribe_cancellable::<BlockBreakEvent>(
                "drops-modifier",
                EventPriority::Normal,
                true,
                move |event, _| {
                    skipped_flag.store(true, Ordering::SeqCst);
                    event.drop_items = false;
                },
            );
        host.event_bus_mut()
            .subscribe_cancellable::<BlockBreakEvent>(
                "admin-bypass",
                EventPriority::High,
                false,
                |event, _| {
                    event.set_cancelled(false);
                    event.exp_to_drop = 10;
                },
            );
        host.event_bus_mut()
            .subscribe_cancellable::<BlockBreakEvent>(
                "post-uncancel",
                EventPriority::Highest,
                true,
                move |_event, _| {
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
        let _ = dispatch_event(&mut host, &mut event);

        assert!(!event.is_cancelled());
        assert!(!skipped_handler_ran.load(Ordering::SeqCst));
        assert!(final_handler_ran.load(Ordering::SeqCst));
        assert!(event.drop_items);
        assert_eq!(event.exp_to_drop, 10);
        Ok(())
    }

    #[test]
    fn piston_and_dispense_events_are_cancellable() -> SdkResult<()> {
        let world = WorldId::new("world")?;
        let mut extend = BlockPistonExtendEvent {
            pos: BlockPos::new(1, 64, 1),
            world: world.clone(),
            direction: BlockFace::North,
            blocks: vec![BlockPos::new(1, 64, 0)],
            is_sticky: false,
            cancelled: false,
        };
        extend.set_cancelled(true);
        assert!(extend.is_cancelled());

        let mut retract = BlockPistonRetractEvent {
            pos: BlockPos::new(1, 64, 1),
            world: world.clone(),
            direction: BlockFace::South,
            blocks: vec![BlockPos::new(1, 64, 2)],
            is_sticky: true,
            cancelled: false,
        };
        retract.set_cancelled(true);
        assert!(retract.is_cancelled());

        let mut dispense = BlockDispenseEvent {
            pos: BlockPos::new(2, 64, 2),
            world,
            item: ItemStack::new(
                MaterialId::new(crate::pdc::NamespacedKey::new("minecraft", "arrow")?),
                1,
            )?,
            velocity: Vec3::new(0.0, 0.1, 1.0),
            cancelled: false,
        };
        dispense.set_cancelled(true);
        assert!(dispense.is_cancelled());
        Ok(())
    }
}
