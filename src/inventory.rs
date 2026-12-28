use crate::component::Component;
use crate::entity::EntityId;
use crate::error::{SdkError, SdkResult};
use crate::identity::{InventoryId, PlayerId, WorldId};
use crate::item::{ItemStack, MAX_STACK_SIZE, MaterialId};
use crate::spatial::BlockPos;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
    Custom { size: u16 },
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
            Self::Custom { size } => usize::from(size),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
#[non_exhaustive]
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum InventoryHolder {
    Player(PlayerId),
    Block { world: WorldId, pos: BlockPos },
    Entity(EntityId),
    Custom { plugin: String, tag: String },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum InventorySection {
    Top,
    Bottom,
    Outside,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawInventory"))]
pub struct Inventory {
    #[cfg_attr(feature = "serde", serde(default))]
    id: InventoryId,
    kind: InventoryKind,
    title: Option<Component>,
    #[cfg_attr(feature = "serde", serde(default))]
    holder: Option<InventoryHolder>,
    slots: Vec<Option<ItemStack>>,
}

impl Inventory {
    pub fn new(kind: InventoryKind) -> Self {
        Self {
            id: InventoryId(0),
            kind,
            title: None,
            holder: None,
            slots: vec![None; kind.size()],
        }
    }

    pub fn with_id(mut self, id: InventoryId) -> Self {
        self.id = id;
        self
    }

    pub fn with_title(mut self, title: Component) -> Self {
        self.title = Some(title);
        self
    }

    pub fn with_holder(mut self, holder: InventoryHolder) -> Self {
        self.holder = Some(holder);
        self
    }

    pub fn id(&self) -> InventoryId {
        self.id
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

    pub fn holder(&self) -> Option<&InventoryHolder> {
        self.holder.as_ref()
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

    /// A snapshot of every slot, in slot order.
    ///
    /// Same value semantics as [`Inventory::get`]: the returned stacks are clones, so mutating
    /// them does not touch this inventory. Use [`Inventory::set_contents`] to write them back.
    pub fn get_contents(&self) -> Vec<Option<ItemStack>> {
        self.slots.clone()
    }

    /// Replaces every slot from a snapshot, in slot order.
    ///
    /// This is a plain in-memory setter, not a host write-back: it mutates this value exactly
    /// like a loop of [`Inventory::set`]. The write-back boundary stays
    /// [`ContainerWorld::with_container`](crate::world::ContainerWorld::with_container), which
    /// hands out the live inventory; calling `set_contents` inside that callback updates the
    /// container, calling it on a detached value does not. A length mismatch is an error and
    /// leaves the inventory unchanged, so a page write cannot silently resize a container.
    pub fn set_contents(&mut self, contents: Vec<Option<ItemStack>>) -> SdkResult<()> {
        if contents.len() != self.slots.len() {
            return Err(SdkError::InvalidArgument(format!(
                "inventory contents must have {} slots, got {}",
                self.slots.len(),
                contents.len()
            )));
        }
        self.slots = contents;
        Ok(())
    }

    pub fn add_item(&mut self, mut item: ItemStack, max_stack: u8) -> Option<ItemStack> {
        if item.is_empty() {
            return None;
        }
        let limit = max_stack.min(item.max_stack_size()).min(MAX_STACK_SIZE);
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

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventoryView {
    pub viewer: PlayerId,
    pub top: Inventory,
    pub bottom_kind: InventoryKind,
    pub title: Component,
}

impl InventoryView {
    /// Replaces the view's title without rebuilding the view or mutating the public field.
    ///
    /// A refresh (menu page change, scoreboard title) uses this; `Player::open_inventory` is still
    /// the place that decides the initial title.
    pub fn set_title(&mut self, title: Component) {
        self.title = title;
    }

    pub fn top_size(&self) -> usize {
        self.top.size()
    }

    pub fn is_top_slot(&self, raw_slot: i32) -> bool {
        raw_slot >= 0 && (raw_slot as usize) < self.top.size()
    }

    pub fn convert_slot(&self, raw_slot: i32) -> Option<(InventorySection, usize)> {
        if raw_slot < 0 {
            return Some((InventorySection::Outside, 0));
        }
        let slot = raw_slot as usize;
        let top_size = self.top_size();
        if slot < top_size {
            return Some((InventorySection::Top, slot));
        }
        let bottom_offset = slot - top_size;
        if bottom_offset < 27 {
            return Some((InventorySection::Bottom, 9 + bottom_offset));
        }
        if bottom_offset < 36 {
            return Some((InventorySection::Bottom, bottom_offset - 27));
        }
        None
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawInventory {
    #[serde(default)]
    id: InventoryId,
    kind: InventoryKind,
    title: Option<Component>,
    #[serde(default)]
    holder: Option<InventoryHolder>,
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
            id: raw.id,
            kind: raw.kind,
            title: raw.title,
            holder: raw.holder,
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

    #[test]
    fn inventory_id_holder_and_view_slot_conversion() -> SdkResult<()> {
        let holder = InventoryHolder::Block {
            world: WorldId::new("overworld")?,
            pos: BlockPos::new(1, 64, -2),
        };
        let inv = Inventory::new(InventoryKind::Chest(3))
            .with_id(InventoryId(7))
            .with_holder(holder.clone());
        assert_eq!(inv.id(), InventoryId(7));
        assert_eq!(inv.holder(), Some(&holder));

        let view = InventoryView {
            viewer: PlayerId(1),
            top: inv,
            bottom_kind: InventoryKind::Player,
            title: Component::text("Chest"),
        };
        assert_eq!(view.top_size(), 27);
        assert!(view.is_top_slot(0));
        assert!(view.is_top_slot(26));
        assert!(!view.is_top_slot(-1));
        assert!(!view.is_top_slot(27));

        assert_eq!(
            view.convert_slot(-999),
            Some((InventorySection::Outside, 0))
        );
        assert_eq!(view.convert_slot(0), Some((InventorySection::Top, 0)));
        assert_eq!(view.convert_slot(26), Some((InventorySection::Top, 26)));
        assert_eq!(view.convert_slot(27), Some((InventorySection::Bottom, 9)));
        assert_eq!(view.convert_slot(53), Some((InventorySection::Bottom, 35)));
        assert_eq!(view.convert_slot(54), Some((InventorySection::Bottom, 0)));
        assert_eq!(view.convert_slot(62), Some((InventorySection::Bottom, 8)));
        assert_eq!(view.convert_slot(63), None);
        Ok(())
    }

    #[test]
    fn add_item_respects_item_max_stack_size_component() -> SdkResult<()> {
        let mut inv = Inventory::new(InventoryKind::Beacon);
        let mut stack = ItemStack::new(MaterialId::minecraft("ender_pearl")?, 20)?;
        stack.components.set_max_stack_size(16)?;

        let leftover = inv.add_item(stack, 64);
        assert_eq!(inv.get(0)?.map(|s| s.amount), Some(16));
        assert_eq!(leftover.as_ref().map(|s| s.amount), Some(4));
        Ok(())
    }

    #[test]
    fn get_and_set_contents_round_trip_a_page() -> SdkResult<()> {
        let mut inv = Inventory::new(InventoryKind::Chest(3));
        let diamond = ItemStack::new(MaterialId::minecraft("diamond")?, 7)?;
        let stone = ItemStack::new(MaterialId::minecraft("stone")?, 64)?;
        inv.set(0, Some(diamond.clone()))?;
        inv.set(26, Some(stone.clone()))?;

        let contents = inv.get_contents();
        assert_eq!(contents.len(), 27);
        assert_eq!(contents[0], Some(diamond.clone()));
        assert_eq!(contents[26], Some(stone.clone()));
        assert_eq!(contents[1], None);

        // Snapshot semantics: mutating the copy does not touch the inventory.
        let mut copy = contents.clone();
        copy[0] = None;
        assert_eq!(inv.get(0)?, Some(&diamond));

        let mut fresh = Inventory::new(InventoryKind::Chest(3));
        fresh.set_contents(contents)?;
        assert_eq!(fresh.size(), 27);
        assert_eq!(fresh.get(0)?, Some(&diamond));
        assert_eq!(fresh.get(26)?, Some(&stone));
        Ok(())
    }

    #[test]
    fn set_contents_rejects_a_resize_and_leaves_the_inventory_alone() -> SdkResult<()> {
        let mut inv = Inventory::new(InventoryKind::Chest(1));
        let stone = ItemStack::new(MaterialId::minecraft("stone")?, 1)?;
        inv.set(0, Some(stone.clone()))?;

        let before = inv.get_contents();
        let err = inv.set_contents(vec![None; 27]);
        assert!(matches!(err, Err(SdkError::InvalidArgument(_))));
        assert_eq!(inv.get_contents(), before);
        assert_eq!(inv.size(), 9);

        let mut nine = vec![None; 9];
        nine[0] = Some(stone);
        inv.set_contents(nine)?;
        assert_eq!(inv.get_contents().len(), 9);
        assert_eq!(inv.get(0)?.map(|stack| stack.amount), Some(1));
        Ok(())
    }

    #[test]
    fn inventory_view_set_title_refreshes_in_place() {
        let mut view = InventoryView {
            viewer: PlayerId(1),
            top: Inventory::new(InventoryKind::Chest(1)),
            bottom_kind: InventoryKind::Player,
            title: Component::text("Page 1"),
        };
        view.set_title(Component::text("Page 2"));
        assert_eq!(view.title, Component::text("Page 2"));
    }
}
