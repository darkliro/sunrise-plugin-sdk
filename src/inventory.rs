use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::item::{ItemStack, MAX_STACK_SIZE, MaterialId};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum InventoryKind {
    Chest(u8),
    Hopper,
    Dispenser,
    Anvil,
    Player,
    Furnace,
    BlastFurnace,
    Smoker,
    Workbench,
    Enchanting,
    Brewing,
    Beacon,
    ShulkerBox,
    Barrel,
    Loom,
    Cartography,
    Grindstone,
    Stonecutter,
    Smithing,
    Crafter,
    Merchant,
    EnderChest,
    Dropper,
    Lectern,
}

impl InventoryKind {
    pub fn size(self) -> usize {
        match self {
            Self::Chest(rows) => rows.clamp(1, 6) as usize * 9,
            Self::Hopper | Self::Brewing => 5,
            Self::Dispenser | Self::Dropper | Self::Crafter => 9,
            Self::Anvil
            | Self::Furnace
            | Self::BlastFurnace
            | Self::Smoker
            | Self::Cartography
            | Self::Grindstone
            | Self::Merchant => 3,
            Self::Player => 41,
            Self::Workbench => 10,
            Self::Enchanting | Self::Stonecutter => 2,
            Self::Beacon | Self::Lectern => 1,
            Self::ShulkerBox | Self::Barrel | Self::EnderChest => 27,
            Self::Loom | Self::Smithing => 4,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ClickType {
    Left,
    ShiftLeft,
    Right,
    ShiftRight,
    WindowBorderLeft,
    WindowBorderRight,
    Middle,
    NumberKey,
    DoubleClick,
    Drop,
    ControlDrop,
    SwapOffhand,
    Creative,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum InventoryAction {
    PickupAll,
    PickupSome,
    PickupHalf,
    PickupOne,
    PlaceAll,
    PlaceSome,
    PlaceOne,
    SwapWithCursor,
    DropAllCursor,
    DropOneCursor,
    DropAllSlot,
    DropOneSlot,
    MoveToOtherInventory,
    HotbarSwap,
    CloneStack,
    CollectToCursor,
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawInventory"))]
pub struct Inventory {
    kind: InventoryKind,
    title: Option<Component>,
    slots: Vec<Option<ItemStack>>,
}

impl Inventory {
    pub fn new(kind: InventoryKind) -> Self {
        Self {
            kind,
            title: None,
            slots: vec![None; kind.size()],
        }
    }

    pub fn with_title(mut self, title: Component) -> Self {
        self.title = Some(title);
        self
    }

    pub fn size(&self) -> usize {
        self.slots.len()
    }

    pub fn kind(&self) -> InventoryKind {
        self.kind
    }

    pub fn title(&self) -> Option<&Component> {
        self.title.as_ref()
    }

    pub fn get(&self, slot: usize) -> SdkResult<Option<&ItemStack>> {
        self.slots
            .get(slot)
            .map(Option::as_ref)
            .ok_or(SdkError::SlotOutOfBounds {
                slot,
                size: self.slots.len(),
            })
    }

    pub fn set(&mut self, slot: usize, item: Option<ItemStack>) -> SdkResult<()> {
        let size = self.slots.len();
        let target = self
            .slots
            .get_mut(slot)
            .ok_or(SdkError::SlotOutOfBounds { slot, size })?;
        *target = item;
        Ok(())
    }

    pub fn add_item(&mut self, mut item: ItemStack, max_stack: u8) -> Option<ItemStack> {
        if item.is_empty() {
            return None;
        }
        let limit = max_stack.min(MAX_STACK_SIZE);
        if limit == 0 {
            return Some(item);
        }

        for existing in self.slots.iter_mut().flatten() {
            if existing.is_empty() || !existing.can_stack_with(&item) || existing.amount >= limit {
                continue;
            }
            let space = limit - existing.amount;
            let transfer = space.min(item.amount);
            existing.amount += transfer;
            item.amount -= transfer;
            if item.is_empty() {
                return None;
            }
        }

        for slot in &mut self.slots {
            if slot.as_ref().is_some_and(|stack| !stack.is_empty()) {
                continue;
            }
            let transfer = limit.min(item.amount);
            let mut placed = item.clone();
            placed.amount = transfer;
            *slot = Some(placed);
            item.amount -= transfer;
            if item.is_empty() {
                return None;
            }
        }

        if item.is_empty() { None } else { Some(item) }
    }

    pub fn remove_item(&mut self, material: &MaterialId, count: u32) -> u32 {
        if count == 0 {
            return 0;
        }
        let mut remaining = count;
        let mut removed = 0_u32;

        for slot in &mut self.slots {
            if remaining == 0 {
                break;
            }
            let Some(stack) = slot else {
                continue;
            };
            if &stack.material != material || stack.is_empty() {
                continue;
            }
            let take = remaining.min(u32::from(stack.amount));
            stack.amount -= take as u8;
            remaining -= take;
            removed += take;
            if stack.is_empty() {
                *slot = None;
            }
        }

        removed
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawInventory {
    kind: InventoryKind,
    title: Option<Component>,
    slots: Vec<Option<ItemStack>>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawInventory> for Inventory {
    type Error = SdkError;

    fn try_from(raw: RawInventory) -> Result<Self, Self::Error> {
        let expected = raw.kind.size();
        if raw.slots.len() != expected {
            return Err(SdkError::InvalidArgument(format!(
                "inventory slots length {} does not match kind size {}",
                raw.slots.len(),
                expected
            )));
        }
        Ok(Self {
            kind: raw.kind,
            title: raw.title,
            slots: raw.slots,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_kind_sizes_and_clamping() {
        assert_eq!(InventoryKind::Chest(0).size(), 9);
        assert_eq!(InventoryKind::Chest(1).size(), 9);
        assert_eq!(InventoryKind::Chest(3).size(), 27);
        assert_eq!(InventoryKind::Chest(6).size(), 54);
        assert_eq!(InventoryKind::Chest(9).size(), 54);
        assert_eq!(InventoryKind::Hopper.size(), 5);
        assert_eq!(InventoryKind::Dispenser.size(), 9);
        assert_eq!(InventoryKind::Anvil.size(), 3);
        assert_eq!(InventoryKind::Player.size(), 41);
    }

    #[test]
    fn extended_inventory_kind_sizes_and_click_enums() {
        assert_eq!(InventoryKind::Furnace.size(), 3);
        assert_eq!(InventoryKind::BlastFurnace.size(), 3);
        assert_eq!(InventoryKind::Smoker.size(), 3);
        assert_eq!(InventoryKind::Workbench.size(), 10);
        assert_eq!(InventoryKind::Enchanting.size(), 2);
        assert_eq!(InventoryKind::Brewing.size(), 5);
        assert_eq!(InventoryKind::Beacon.size(), 1);
        assert_eq!(InventoryKind::ShulkerBox.size(), 27);
        assert_eq!(InventoryKind::Barrel.size(), 27);
        assert_eq!(InventoryKind::Loom.size(), 4);
        assert_eq!(InventoryKind::Cartography.size(), 3);
        assert_eq!(InventoryKind::Grindstone.size(), 3);
        assert_eq!(InventoryKind::Stonecutter.size(), 2);
        assert_eq!(InventoryKind::Smithing.size(), 4);
        assert_eq!(InventoryKind::Crafter.size(), 9);
        assert_eq!(InventoryKind::Merchant.size(), 3);
        assert_eq!(InventoryKind::EnderChest.size(), 27);
        assert_eq!(InventoryKind::Dropper.size(), 9);
        assert_eq!(InventoryKind::Lectern.size(), 1);

        assert_ne!(ClickType::Left, ClickType::ShiftLeft);
        assert_ne!(ClickType::SwapOffhand, ClickType::Creative);
        assert_ne!(InventoryAction::PickupAll, InventoryAction::Nothing);
        assert_ne!(
            InventoryAction::MoveToOtherInventory,
            InventoryAction::CollectToCursor
        );
    }

    #[test]
    fn inventory_accessors_and_bounds() -> SdkResult<()> {
        let title = Component::text("Loot");
        let mut inv = Inventory::new(InventoryKind::Anvil).with_title(title.clone());
        assert_eq!(inv.kind(), InventoryKind::Anvil);
        assert_eq!(inv.size(), 3);
        assert_eq!(inv.title(), Some(&title));
        assert_eq!(inv.get(0)?, None);

        let apple = ItemStack::new(MaterialId::minecraft("apple")?, 5)?;
        inv.set(2, Some(apple.clone()))?;
        assert_eq!(inv.get(2)?, Some(&apple));

        assert_eq!(
            inv.get(3),
            Err(SdkError::SlotOutOfBounds { slot: 3, size: 3 })
        );
        assert_eq!(
            inv.set(3, None),
            Err(SdkError::SlotOutOfBounds { slot: 3, size: 3 })
        );
        Ok(())
    }

    #[test]
    fn add_item_stacks_then_fills_empty_and_returns_leftover() -> SdkResult<()> {
        let mut inv = Inventory::new(InventoryKind::Anvil);
        let pearl = MaterialId::minecraft("ender_pearl")?;
        let named_pearl =
            ItemStack::new(pearl.clone(), 10)?.with_display_name(Component::text("Warp"));

        inv.set(0, Some(named_pearl))?;
        inv.set(1, Some(ItemStack::new(pearl.clone(), 12)?))?;

        let leftover = inv.add_item(ItemStack::new(pearl.clone(), 25)?, 16);
        assert_eq!(leftover.as_ref().map(|s| s.amount), Some(5));
        assert_eq!(inv.get(0)?.map(|s| s.amount), Some(10));
        assert_eq!(inv.get(1)?.map(|s| s.amount), Some(16));
        assert_eq!(inv.get(2)?.map(|s| s.amount), Some(16));

        let empty_result = inv.add_item(ItemStack::new(pearl.clone(), 0)?, 16);
        assert_eq!(empty_result, None);

        let zero_max = inv.add_item(ItemStack::new(pearl, 3)?, 0);
        assert_eq!(zero_max.as_ref().map(|s| s.amount), Some(3));
        Ok(())
    }

    #[test]
    fn remove_item_across_multiple_slots() -> SdkResult<()> {
        let mut inv = Inventory::new(InventoryKind::Hopper);
        let stone = MaterialId::minecraft("stone")?;
        let dirt = MaterialId::minecraft("dirt")?;

        inv.set(0, Some(ItemStack::new(stone.clone(), 10)?))?;
        inv.set(1, Some(ItemStack::new(dirt.clone(), 20)?))?;
        inv.set(2, Some(ItemStack::new(stone.clone(), 15)?))?;

        let removed = inv.remove_item(&stone, 18);
        assert_eq!(removed, 18);
        assert_eq!(inv.get(0)?, None);
        assert_eq!(inv.get(1)?.map(|s| s.amount), Some(20));
        assert_eq!(inv.get(2)?.map(|s| s.amount), Some(7));

        let removed_rest = inv.remove_item(&stone, 100);
        assert_eq!(removed_rest, 7);
        assert_eq!(inv.get(2)?, None);

        assert_eq!(inv.remove_item(&dirt, 0), 0);
        Ok(())
    }
}
