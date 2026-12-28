use std::collections::BTreeMap;

use crate::component::Component;
use crate::event::Cancellable;
use crate::identity::{InventoryId, PlayerId, WorldId};
use crate::inventory::{
    ClickType, InventoryAction, InventoryHolder, InventoryKind, InventorySection,
};
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::spatial::BlockPos;

macro_rules! impl_cancellable {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Cancellable for $ty {
                fn is_cancelled(&self) -> bool {
                    self.cancelled
                }

                fn set_cancelled(&mut self, cancelled: bool) {
                    self.cancelled = cancelled;
                }
            }
        )+
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryOpenEvent {
    pub player: PlayerId,
    pub inventory_id: InventoryId,
    pub inventory_kind: InventoryKind,
    pub holder: Option<InventoryHolder>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryCloseEvent {
    pub player: PlayerId,
    pub inventory_id: InventoryId,
    pub inventory_kind: InventoryKind,
    pub holder: Option<InventoryHolder>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryClickEvent {
    pub player: PlayerId,
    pub inventory_id: InventoryId,
    pub inventory_kind: InventoryKind,
    pub holder: Option<InventoryHolder>,
    pub title: Option<Component>,
    pub clicked_section: Option<InventorySection>,
    pub slot: i32,
    pub raw_slot: i32,
    pub click: ClickType,
    pub action: InventoryAction,
    pub current_item: Option<ItemStack>,
    pub cursor: Option<ItemStack>,
    pub hotbar_button: Option<u8>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryDragEvent {
    pub player: PlayerId,
    pub inventory_id: InventoryId,
    pub inventory_kind: InventoryKind,
    pub holder: Option<InventoryHolder>,
    pub old_cursor: ItemStack,
    pub cursor: Option<ItemStack>,
    pub new_items: BTreeMap<i32, ItemStack>,
    pub cancelled: bool,
}

/// Base inventory interaction payload shared by click and drag interactions.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryInteractEvent {
    pub player: PlayerId,
    pub inventory_id: InventoryId,
    pub inventory_kind: InventoryKind,
    pub holder: Option<InventoryHolder>,
    pub title: Option<Component>,
    pub clicked_section: Option<InventorySection>,
    pub slot: i32,
    pub raw_slot: i32,
    pub action: InventoryAction,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryMoveItemEvent {
    pub world: WorldId,
    pub source_kind: InventoryKind,
    pub destination_kind: InventoryKind,
    pub item: ItemStack,
    /// The holder `item` left, when the host knows it. Hoppers, droppers and containers report
    /// their block position through [`InventoryHolder::Block`].
    pub source_holder: Option<InventoryHolder>,
    /// The holder `item` moved into, when the host knows it.
    pub destination_holder: Option<InventoryHolder>,
    /// The slot `item` occupied before the move, when the moving inventory has slots.
    pub source_slot: Option<i32>,
    /// The slot `item` lands in, when the destination inventory has slots.
    pub destination_slot: Option<i32>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CraftItemEvent {
    pub player: PlayerId,
    pub recipe_key: NamespacedKey,
    pub result: Option<ItemStack>,
    pub click: ClickType,
    pub action: InventoryAction,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrepareItemCraftEvent {
    pub player: PlayerId,
    pub recipe_key: Option<NamespacedKey>,
    pub result: Option<ItemStack>,
    pub is_repair: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrepareAnvilEvent {
    pub result: Option<ItemStack>,
    pub repair_cost: u32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FurnaceSmeltEvent {
    pub world: WorldId,
    pub block: BlockPos,
    pub source: ItemStack,
    pub result: ItemStack,
    pub cancelled: bool,
}

impl_cancellable!(
    InventoryOpenEvent,
    InventoryClickEvent,
    InventoryDragEvent,
    InventoryInteractEvent,
    InventoryMoveItemEvent,
    CraftItemEvent,
    PrepareItemCraftEvent,
    FurnaceSmeltEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event};
    use crate::identity::WorldId;
    use crate::item::MaterialId;
    use crate::live_host::LiveServerHost;

    fn assert_cancellable_roundtrip<E: Cancellable>(mut event: E) {
        assert!(!event.is_cancelled());
        event.set_cancelled(true);
        assert!(event.is_cancelled());
        event.set_cancelled(false);
        assert!(!event.is_cancelled());
    }

    #[test]
    fn inventory_events_cancellable_and_fields() -> SdkResult<()> {
        let player = PlayerId(42);
        let iron = ItemStack::new(MaterialId::minecraft("iron_ingot")?, 4)?;
        let raw_iron = ItemStack::new(MaterialId::minecraft("raw_iron")?, 4)?;
        let sword = ItemStack::new(MaterialId::minecraft("iron_sword")?, 1)?;

        let inv_id = InventoryId(9);
        let holder = Some(InventoryHolder::Player(player));

        assert_cancellable_roundtrip(InventoryOpenEvent {
            player,
            inventory_id: inv_id,
            inventory_kind: InventoryKind::Barrel,
            holder: holder.clone(),
            cancelled: false,
        });

        let close = InventoryCloseEvent {
            player,
            inventory_id: inv_id,
            inventory_kind: InventoryKind::Barrel,
            holder: holder.clone(),
        };
        assert_eq!(close.inventory_kind, InventoryKind::Barrel);
        assert_eq!(close.inventory_id, inv_id);

        assert_cancellable_roundtrip(InventoryClickEvent {
            player,
            inventory_id: inv_id,
            inventory_kind: InventoryKind::Chest(3),
            holder: holder.clone(),
            title: Some(Component::text("Shop")),
            clicked_section: Some(InventorySection::Top),
            slot: 0,
            raw_slot: 0,
            click: ClickType::ShiftLeft,
            action: InventoryAction::MoveToOtherInventory,
            current_item: Some(iron.clone()),
            cursor: None,
            hotbar_button: None,
            cancelled: false,
        });

        let mut new_items = BTreeMap::new();
        new_items.insert(1, iron.clone());
        assert_cancellable_roundtrip(InventoryDragEvent {
            player,
            inventory_id: inv_id,
            inventory_kind: InventoryKind::ShulkerBox,
            holder: holder.clone(),
            old_cursor: iron.clone(),
            cursor: None,
            new_items,
            cancelled: false,
        });

        assert_cancellable_roundtrip(InventoryInteractEvent {
            player,
            inventory_id: inv_id,
            inventory_kind: InventoryKind::Chest(3),
            holder: holder.clone(),
            title: Some(Component::text("Shop")),
            clicked_section: Some(InventorySection::Top),
            slot: 0,
            raw_slot: 0,
            action: InventoryAction::PickupAll,
            cancelled: false,
        });

        let hopper_holder = Some(InventoryHolder::Block {
            world: WorldId::new("minecraft:overworld")?,
            pos: BlockPos::new(0, 64, 0),
        });
        let chest_holder = Some(InventoryHolder::Block {
            world: WorldId::new("minecraft:overworld")?,
            pos: BlockPos::new(0, 64, 1),
        });
        let moved = InventoryMoveItemEvent {
            world: WorldId::new("minecraft:overworld")?,
            source_kind: InventoryKind::Hopper,
            destination_kind: InventoryKind::Chest(3),
            item: iron.clone(),
            source_holder: hopper_holder.clone(),
            destination_holder: chest_holder.clone(),
            source_slot: Some(0),
            destination_slot: Some(4),
            cancelled: false,
        };
        assert_eq!(moved.source_holder, hopper_holder);
        assert_eq!(moved.destination_holder, chest_holder);
        assert_eq!(moved.source_slot, Some(0));
        let mut moved = moved;
        moved.set_cancelled(true);
        assert!(moved.is_cancelled());

        assert_cancellable_roundtrip(CraftItemEvent {
            player,
            recipe_key: NamespacedKey::new("minecraft", "iron_sword")?,
            result: Some(sword.clone()),
            click: ClickType::Left,
            action: InventoryAction::PickupAll,
            cancelled: false,
        });

        assert_cancellable_roundtrip(PrepareItemCraftEvent {
            player,
            recipe_key: Some(NamespacedKey::new("minecraft", "iron_sword")?),
            result: Some(sword.clone()),
            is_repair: false,
            cancelled: false,
        });

        let mut prepare_anvil = PrepareAnvilEvent {
            result: Some(sword),
            repair_cost: 7,
        };
        prepare_anvil.repair_cost = 10;
        assert_eq!(prepare_anvil.repair_cost, 10);

        assert_cancellable_roundtrip(FurnaceSmeltEvent {
            world: WorldId::new("minecraft:overworld")?,
            block: BlockPos::new(10, 64, -5),
            source: raw_iron,
            result: iron,
            cancelled: false,
        });

        let mut host = LiveServerHost::new();
        host.subscribe_cancellable::<InventoryClickEvent>(
            "shop-lock",
            EventPriority::High,
            false,
            |event, _| {
                if event.inventory_kind == InventoryKind::Merchant {
                    event.set_cancelled(true);
                }
            },
        );
        let mut click = InventoryClickEvent {
            player,
            inventory_id: InventoryId(10),
            inventory_kind: InventoryKind::Merchant,
            holder: None,
            title: None,
            clicked_section: Some(InventorySection::Top),
            slot: 2,
            raw_slot: 2,
            click: ClickType::NumberKey,
            action: InventoryAction::HotbarSwap,
            current_item: None,
            cursor: None,
            hotbar_button: Some(0),
            cancelled: false,
        };
        let _ = dispatch_event(&mut host, &mut click);
        assert!(click.is_cancelled());
        Ok(())
    }
}
