use crate::entity::EntityId;
use crate::event::Cancellable;
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::spatial::{BlockPos, Location};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VehicleEnterEvent {
    pub vehicle: EntityId,
    pub entered: EntityId,
    cancelled: bool,
}

impl VehicleEnterEvent {
    pub fn new(vehicle: EntityId, entered: EntityId) -> Self {
        Self {
            vehicle,
            entered,
            cancelled: false,
        }
    }
}

impl Cancellable for VehicleEnterEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VehicleExitEvent {
    pub vehicle: EntityId,
    pub exited: EntityId,
    cancelled: bool,
}

impl VehicleExitEvent {
    pub fn new(vehicle: EntityId, exited: EntityId) -> Self {
        Self {
            vehicle,
            exited,
            cancelled: false,
        }
    }
}

impl Cancellable for VehicleExitEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VehicleDestroyEvent {
    pub vehicle: EntityId,
    pub attacker: Option<EntityId>,
    cancelled: bool,
}

impl VehicleDestroyEvent {
    pub fn new(vehicle: EntityId, attacker: Option<EntityId>) -> Self {
        Self {
            vehicle,
            attacker,
            cancelled: false,
        }
    }
}

impl Cancellable for VehicleDestroyEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VehicleMoveEvent {
    pub vehicle: EntityId,
    pub from: Location,
    pub to: Location,
}

impl VehicleMoveEvent {
    pub fn new(vehicle: EntityId, from: Location, to: Location) -> Self {
        Self { vehicle, from, to }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HangingBreakCause {
    Entity,
    Explosion,
    Obstruction,
    Physics,
    Default,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HangingBreakEvent {
    pub entity: EntityId,
    pub location: Location,
    pub cause: HangingBreakCause,
    pub remover: Option<EntityId>,
    cancelled: bool,
}

impl HangingBreakEvent {
    pub fn new(
        entity: EntityId,
        location: Location,
        cause: HangingBreakCause,
        remover: Option<EntityId>,
    ) -> Self {
        Self {
            entity,
            location,
            cause,
            remover,
            cancelled: false,
        }
    }
}

impl Cancellable for HangingBreakEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HangingPlaceEvent {
    pub entity: EntityId,
    pub player: Option<PlayerId>,
    pub block: BlockPos,
    pub world: WorldId,
    cancelled: bool,
}

impl HangingPlaceEvent {
    pub fn new(
        entity: EntityId,
        player: Option<PlayerId>,
        block: BlockPos,
        world: WorldId,
    ) -> Self {
        Self {
            entity,
            player,
            block,
            world,
            cancelled: false,
        }
    }
}

impl Cancellable for HangingPlaceEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EnchantmentOffer {
    pub enchantment: NamespacedKey,
    pub level: u32,
    pub cost: u32,
}

impl EnchantmentOffer {
    pub fn new(enchantment: NamespacedKey, level: u32, cost: u32) -> Self {
        Self {
            enchantment,
            level,
            cost,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EnchantItemEvent {
    pub enchanter: PlayerId,
    pub item: ItemStack,
    pub enchant_block: BlockPos,
    pub world: WorldId,
    pub exp_level_cost: u32,
    pub enchants_to_add: Vec<(NamespacedKey, u32)>,
    pub button_index: u8,
    cancelled: bool,
}

impl EnchantItemEvent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        enchanter: PlayerId,
        item: ItemStack,
        enchant_block: BlockPos,
        world: WorldId,
        exp_level_cost: u32,
        enchants_to_add: Vec<(NamespacedKey, u32)>,
        button_index: u8,
    ) -> Self {
        Self {
            enchanter,
            item,
            enchant_block,
            world,
            exp_level_cost,
            enchants_to_add,
            button_index,
            cancelled: false,
        }
    }
}

impl Cancellable for EnchantItemEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PrepareItemEnchantEvent {
    pub enchanter: PlayerId,
    pub item: ItemStack,
    pub enchant_block: BlockPos,
    pub world: WorldId,
    pub enchantment_bonus: u32,
    pub offers: [Option<EnchantmentOffer>; 3],
    cancelled: bool,
}

impl PrepareItemEnchantEvent {
    pub fn new(
        enchanter: PlayerId,
        item: ItemStack,
        enchant_block: BlockPos,
        world: WorldId,
        enchantment_bonus: u32,
        offers: [Option<EnchantmentOffer>; 3],
    ) -> Self {
        Self {
            enchanter,
            item,
            enchant_block,
            world,
            enchantment_bonus,
            offers,
            cancelled: false,
        }
    }
}

impl Cancellable for PrepareItemEnchantEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RaidTriggerEvent {
    pub world: WorldId,
    pub player: PlayerId,
    pub location: Location,
    cancelled: bool,
}

impl RaidTriggerEvent {
    pub fn new(world: WorldId, player: PlayerId, location: Location) -> Self {
        Self {
            world,
            player,
            location,
            cancelled: false,
        }
    }
}

impl Cancellable for RaidTriggerEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RaidFinishEvent {
    pub world: WorldId,
    pub winners: Vec<PlayerId>,
    pub location: Location,
}

impl RaidFinishEvent {
    pub fn new(world: WorldId, winners: Vec<PlayerId>, location: Location) -> Self {
        Self {
            world,
            winners,
            location,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventPriority, dispatch_event};
    use crate::live_host::LiveServerHost;
    use crate::item::MaterialId;

    fn world(name: &str) -> WorldId {
        match WorldId::new(name) {
            Ok(id) => id,
            Err(err) => panic!("valid world id: {err}"),
        }
    }

    fn key(ns: &str, k: &str) -> NamespacedKey {
        match NamespacedKey::new(ns, k) {
            Ok(val) => val,
            Err(err) => panic!("valid namespaced key: {err}"),
        }
    }

    fn sword() -> ItemStack {
        let mat = MaterialId::new(key("minecraft", "diamond_sword"));
        match ItemStack::new(mat, 1) {
            Ok(stack) => stack,
            Err(err) => panic!("valid item stack: {err}"),
        }
    }

    #[test]
    fn vehicle_and_hanging_events_dispatch_and_cancel() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut VehicleEnterEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut VehicleExitEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut VehicleDestroyEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut HangingBreakEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut HangingPlaceEvent, _| {
                e.set_cancelled(true);
            },
        );

        let mut enter = VehicleEnterEvent::new(EntityId(1), EntityId(2));
        let _ = dispatch_event(&mut host, &mut enter);
        assert!(enter.is_cancelled());

        let mut exit = VehicleExitEvent::new(EntityId(1), EntityId(2));
        let _ = dispatch_event(&mut host, &mut exit);
        assert!(exit.is_cancelled());

        let mut destroy = VehicleDestroyEvent::new(EntityId(1), Some(EntityId(3)));
        let _ = dispatch_event(&mut host, &mut destroy);
        assert!(destroy.is_cancelled());

        let from = Location::new(world("overworld"), 0.0, 64.0, 0.0, 0.0, 0.0);
        let to = Location::new(world("overworld"), 1.0, 64.0, 0.0, 0.0, 0.0);
        let moved = VehicleMoveEvent::new(EntityId(1), from.clone(), to.clone());
        assert_eq!(moved.from, from);
        assert_eq!(moved.to, to);

        let mut hbreak = HangingBreakEvent::new(
            EntityId(10),
            from,
            HangingBreakCause::Entity,
            Some(EntityId(2)),
        );
        let _ = dispatch_event(&mut host, &mut hbreak);
        assert!(hbreak.is_cancelled());

        let mut hplace = HangingPlaceEvent::new(
            EntityId(11),
            Some(PlayerId(5)),
            BlockPos::new(1, 65, 1),
            world("overworld"),
        );
        let _ = dispatch_event(&mut host, &mut hplace);
        assert!(hplace.is_cancelled());
    }

    #[test]
    fn enchant_and_raid_events_dispatch_and_cancel() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut EnchantItemEvent, _| {
                e.exp_level_cost = 15;
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut PrepareItemEnchantEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "m",
            EventPriority::Normal,
            false,
            |e: &mut RaidTriggerEvent, _| {
                e.set_cancelled(true);
            },
        );

        let sharpness = key("minecraft", "sharpness");
        let mut enchant = EnchantItemEvent::new(
            PlayerId(1),
            sword(),
            BlockPos::new(4, 64, 4),
            world("overworld"),
            30,
            vec![(sharpness.clone(), 5)],
            2,
        );
        let _ = dispatch_event(&mut host, &mut enchant);
        assert_eq!(enchant.exp_level_cost, 15);
        assert!(enchant.is_cancelled());

        let offer = EnchantmentOffer::new(sharpness, 3, 20);
        let mut prepare = PrepareItemEnchantEvent::new(
            PlayerId(1),
            sword(),
            BlockPos::new(4, 64, 4),
            world("overworld"),
            15,
            [Some(offer), None, None],
        );
        let _ = dispatch_event(&mut host, &mut prepare);
        assert!(prepare.is_cancelled());

        let loc = Location::new(world("overworld"), 100.0, 64.0, -50.0, 0.0, 0.0);
        let mut trigger = RaidTriggerEvent::new(world("overworld"), PlayerId(1), loc.clone());
        let _ = dispatch_event(&mut host, &mut trigger);
        assert!(trigger.is_cancelled());

        let finish = RaidFinishEvent::new(world("overworld"), vec![PlayerId(1)], loc);
        assert_eq!(finish.winners, vec![PlayerId(1)]);
    }
}
