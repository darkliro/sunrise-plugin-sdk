use std::collections::BTreeMap;

use crate::event::Cancellable;
use crate::identity::PlayerId;
use crate::inventory::{ClickType, InventoryAction, InventoryKind};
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
    pub inventory_kind: InventoryKind,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryCloseEvent {
    pub player: PlayerId,
    pub inventory_kind: InventoryKind,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryClickEvent {
    pub player: PlayerId,
    pub inventory_kind: InventoryKind,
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
    pub inventory_kind: InventoryKind,
    pub old_cursor: ItemStack,
    pub cursor: Option<ItemStack>,
    pub new_items: BTreeMap<i32, ItemStack>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryMoveItemEvent {
    pub source_kind: InventoryKind,
    pub destination_kind: InventoryKind,
    pub item: ItemStack,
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
    pub recipe_key: Option<NamespacedKey>,
    pub result: Option<ItemStack>,
    pub is_repair: bool,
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
    pub block: BlockPos,
    pub source: ItemStack,
    pub result: ItemStack,
    pub cancelled: bool,
}

impl_cancellable!(
    InventoryOpenEvent,
    InventoryClickEvent,
    InventoryDragEvent,
    InventoryMoveItemEvent,
    CraftItemEvent,
    FurnaceSmeltEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event};
    use crate::live_host::LiveServerHost;
    use crate::item::MaterialId;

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

        assert_cancellable_roundtrip(InventoryOpenEvent {
            player,
            inventory_kind: InventoryKind::Barrel,
            cancelled: false,
        });

        let close = InventoryCloseEvent {
            player,
            inventory_kind: InventoryKind::Barrel,
        };
        assert_eq!(close.inventory_kind, InventoryKind::Barrel);

        assert_cancellable_roundtrip(InventoryClickEvent {
            player,
            inventory_kind: InventoryKind::Chest(3),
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
            inventory_kind: InventoryKind::ShulkerBox,
            old_cursor: iron.clone(),
            cursor: None,
            new_items,
            cancelled: false,
        });

        assert_cancellable_roundtrip(InventoryMoveItemEvent {
            source_kind: InventoryKind::Hopper,
            destination_kind: InventoryKind::Chest(3),
            item: iron.clone(),
            cancelled: false,
        });

        assert_cancellable_roundtrip(CraftItemEvent {
            player,
            recipe_key: NamespacedKey::new("minecraft", "iron_sword")?,
            result: Some(sword.clone()),
            click: ClickType::Left,
            action: InventoryAction::PickupAll,
            cancelled: false,
        });

        let prepare_craft = PrepareItemCraftEvent {
            recipe_key: Some(NamespacedKey::new("minecraft", "iron_sword")?),
            result: Some(sword.clone()),
            is_repair: false,
        };
        assert!(!prepare_craft.is_repair);

        let mut prepare_anvil = PrepareAnvilEvent {
            result: Some(sword),
            repair_cost: 7,
        };
        prepare_anvil.repair_cost = 10;
        assert_eq!(prepare_anvil.repair_cost, 10);

        assert_cancellable_roundtrip(FurnaceSmeltEvent {
            block: BlockPos::new(10, 64, -5),
            source: raw_iron,
            result: iron,
            cancelled: false,
        });

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable::<InventoryClickEvent>(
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
            inventory_kind: InventoryKind::Merchant,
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
