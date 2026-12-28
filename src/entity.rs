use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use crate::attribute::{Attribute, AttributeInstance};
use crate::component::Component;
use crate::error::SdkResult;
use crate::identity::PlayerId;
use crate::item::ItemStack;
use crate::pdc::{NamespacedKey, PersistentDataContainer};
use crate::potion::{PotionEffect, PotionEffectType};
use crate::spatial::{Location, Vec3};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityId(pub u64);

impl EntityId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

// A player is an entity on the host, but its stable identity is a 128-bit uuid
// while `EntityId` is the host's 64-bit runtime handle. There is deliberately no
// `From<PlayerId> for EntityId`: every arithmetic conversion would either
// truncate the uuid or invent a runtime id the host never issued. `EntityRef`
// keeps both identities intact and leaves the `Player -> EntityId` lookup where
// it belongs, at the host adapter boundary.

/// An entity target that is either a runtime id or a player uuid.
///
/// [`EntityRef::Entity`] carries the host's runtime [`EntityId`];
/// [`EntityRef::Player`] carries the stable 128-bit [`PlayerId`]. A host resolves
/// a player target to its current runtime entity when the call reaches the
/// adapter, so no bits are lost on the way in.
///
/// Use [`EntityRef::entity_id`] only when you know the target is a runtime id;
/// it returns `None` for players rather than guessing.
///
/// ```
/// use sunrise_plugin_sdk::entity::{EntityId, EntityRef};
/// use sunrise_plugin_sdk::identity::PlayerId;
///
/// let entity = EntityRef::from(EntityId::new(42));
/// let player = EntityRef::from(PlayerId::new(7));
///
/// assert_eq!(entity.entity_id(), Some(EntityId::new(42)));
/// assert_eq!(entity.player_id(), None);
/// assert_eq!(player.entity_id(), None);
/// assert_eq!(player.player_id(), Some(PlayerId::new(7)));
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EntityRef {
    Entity(EntityId),
    Player(PlayerId),
}

impl EntityRef {
    pub const fn entity(id: EntityId) -> Self {
        Self::Entity(id)
    }

    pub const fn player(id: PlayerId) -> Self {
        Self::Player(id)
    }

    /// The runtime id, or `None` when this target is a player.
    pub const fn entity_id(self) -> Option<EntityId> {
        match self {
            Self::Entity(id) => Some(id),
            Self::Player(_) => None,
        }
    }

    /// The player uuid, or `None` when this target is a runtime id.
    pub const fn player_id(self) -> Option<PlayerId> {
        match self {
            Self::Entity(_) => None,
            Self::Player(id) => Some(id),
        }
    }

    /// The 128-bit uuid of a player target.
    ///
    /// A runtime [`EntityId`] answers `None`: the SDK cannot recover an entity's
    /// uuid from the host's numeric handle.
    pub const fn uuid(self) -> Option<EntityUuid> {
        match self {
            Self::Entity(_) => None,
            Self::Player(id) => Some(EntityUuid::new(id.as_u128())),
        }
    }
}

impl From<EntityId> for EntityRef {
    fn from(id: EntityId) -> Self {
        Self::Entity(id)
    }
}

impl From<PlayerId> for EntityRef {
    fn from(id: PlayerId) -> Self {
        Self::Player(id)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<u64> for EntityId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<EntityId> for u64 {
    fn from(id: EntityId) -> Self {
        id.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct EntityUuid(pub u128);

impl EntityUuid {
    pub const fn new(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(u128::from_be_bytes(bytes))
    }

    pub const fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    pub fn parse_str(input: &str) -> SdkResult<Self> {
        PlayerId::parse_str(input).map(|id| Self(id.as_u128()))
    }
}

impl fmt::Display for EntityUuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        PlayerId::new(self.0).fmt(f)
    }
}

impl FromStr for EntityUuid {
    type Err = crate::error::SdkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_str(s)
    }
}

impl From<u128> for EntityUuid {
    fn from(raw: u128) -> Self {
        Self(raw)
    }
}

impl From<EntityUuid> for u128 {
    fn from(id: EntityUuid) -> Self {
        id.0
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for EntityUuid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for EntityUuid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_str(&raw).map_err(serde::de::Error::custom)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EquipmentSlotGroup {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

impl EquipmentSlotGroup {
    pub const fn matches(self, slot: EquipmentSlot) -> bool {
        match self {
            Self::Any => true,
            Self::MainHand => matches!(slot, EquipmentSlot::Hand),
            Self::OffHand => matches!(slot, EquipmentSlot::OffHand),
            Self::Hand => matches!(slot, EquipmentSlot::Hand | EquipmentSlot::OffHand),
            Self::Feet => matches!(slot, EquipmentSlot::Feet),
            Self::Legs => matches!(slot, EquipmentSlot::Legs),
            Self::Chest => matches!(slot, EquipmentSlot::Chest),
            Self::Head => matches!(slot, EquipmentSlot::Head),
            Self::Armor => matches!(
                slot,
                EquipmentSlot::Feet
                    | EquipmentSlot::Legs
                    | EquipmentSlot::Chest
                    | EquipmentSlot::Head
            ),
            Self::Body => matches!(slot, EquipmentSlot::Body),
            // No `EquipmentSlot::Saddle` exists in this version: a saddle is a
            // mount slot, not a living entity's equipment slot. Use [`MountSlot`].
            Self::Saddle => false,
        }
    }
}

/// A mount's own slots, which are not part of a living entity's equipment.
///
/// Kept separate from [`EquipmentSlot`] because the wire codec in
/// `block_data` enumerates that enum exhaustively; adding a saddle there would
/// change the codec in a file this capability does not own.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MountSlot {
    Saddle,
    Armor,
}

/// An equipment map, for mocks and for hosts that materialise a snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Equipment {
    slots: HashMap<EquipmentSlot, ItemStack>,
}

impl Equipment {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, slot: EquipmentSlot) -> Option<&ItemStack> {
        self.slots.get(&slot)
    }

    /// Replaces the item in `slot`; `None` clears it.
    pub fn set(&mut self, slot: EquipmentSlot, item: Option<ItemStack>) {
        match item {
            Some(item) => {
                self.slots.insert(slot, item);
            }
            None => {
                self.slots.remove(&slot);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (EquipmentSlot, ItemStack)> + '_ {
        self.slots.iter().map(|(slot, item)| (*slot, item.clone()))
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// Host capability for armour and hand slots.
///
/// This is not a default `false` method on [`Entity`]: a host that cannot expose
/// equipment does not implement the trait, so the omission is visible in the
/// type system. `with_equipment` is scoped for the same reason as
/// [`World::with_block_entity`](crate::world::World::with_block_entity): a live
/// adapter cannot hand out a borrowed slot from `&self`.
///
/// The callback is `&mut dyn FnMut`, so it cannot move an owned value out of its
/// captures; use `Option::take` or clone (see `docs/STRUCTURAL_LIMITS.md`).
pub trait EquipmentHolder: Entity {
    /// Runs `f` with the item in `slot` (`None` when empty), returning `false`
    /// without calling `f` when the entity has no such slot.
    fn with_equipment(
        &mut self,
        slot: EquipmentSlot,
        f: &mut dyn FnMut(Option<&ItemStack>),
    ) -> bool;

    /// Replaces the item in `slot` (`None` clears it).
    ///
    /// Returns [`SdkError::Unsupported`](crate::error::SdkError::Unsupported)
    /// without writing when the entity has no such slot.
    fn set_equipment(&mut self, slot: EquipmentSlot, item: Option<ItemStack>) -> SdkResult<()>;
}

/// Host capability for a mount's saddle and armour slots.
pub trait MountEquipmentHolder: Entity {
    /// Same scoped contract as [`EquipmentHolder::with_equipment`].
    fn with_mount_equipment(
        &mut self,
        slot: MountSlot,
        f: &mut dyn FnMut(Option<&ItemStack>),
    ) -> bool;

    /// Same contract as [`EquipmentHolder::set_equipment`].
    fn set_mount_equipment(&mut self, slot: MountSlot, item: Option<ItemStack>) -> SdkResult<()>;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SpawnReason {
    Natural,
    Spawner,
    Egg,
    Breeding,
    Command,
    Plugin,
    Custom,
    Raid,
    TrialSpawner,
    Reinforcements,
    Lightning,
    BuildSnowman,
    BuildIronGolem,
    BuildWither,
    Cure,
    Default,
}

pub trait Entity {
    fn entity_id(&self) -> EntityId;
    fn entity_uuid(&self) -> EntityUuid;
    fn kind(&self) -> &NamespacedKey;
    fn location(&self) -> Location;
    fn velocity(&self) -> Vec3;
    fn set_velocity(&mut self, velocity: Vec3) -> SdkResult<()>;
    fn teleport(&mut self, dest: Location) -> SdkResult<()>;
    fn is_dead(&self) -> bool;
    fn remove(&mut self);
    fn is_on_ground(&self) -> bool;
    fn fire_ticks(&self) -> i32;
    fn freeze_ticks(&self) -> i32;
    fn custom_name(&self) -> Option<&Component>;
    fn pdc(&self) -> &PersistentDataContainer;

    /// The entity's writable persistent data container.
    ///
    /// Mirrors [`Player::pdc_mut`](crate::player::Player::pdc_mut): the entity
    /// view is already a mutable live borrow, so writes go straight to the
    /// entity. Hosts that cannot expose a writable container must return an
    /// empty container and document that they drop writes, or keep the entity
    /// behind a capability that does.
    fn pdc_mut(&mut self) -> &mut PersistentDataContainer;

    /// Runs `f` with the writable container, using [`Entity::pdc_mut`].
    ///
    /// Scoped callers that cannot hold a borrow (a live adapter mid-tick) can
    /// override this and keep the write inside the closure.
    fn with_pdc(&mut self, f: &mut dyn FnMut(&mut PersistentDataContainer)) {
        f(self.pdc_mut());
    }

    /// Opaque host-native persistent data stored on this entity, when the host persists one.
    ///
    /// `None` means the entity carries no such data, or the host does not persist entity data.
    fn persistent_data(&self) -> Option<&[u8]> {
        None
    }

    /// Replaces the entity's opaque persistent data, with `None` clearing it.
    ///
    /// The `bool` is an applied flag, not a capability flag: a host returns `true` only after the
    /// write reaches its durable entity store and [`Entity::persistent_data`] reads `data` back.
    /// Returning `true` for a write the host dropped, or that a later read cannot observe, is a
    /// contract violation. Hosts without entity persistence keep the default `false`.
    fn set_persistent_data(&mut self, _data: Option<Vec<u8>>) -> bool {
        false
    }

    fn is_glowing(&self) -> bool {
        false
    }

    fn set_glowing(&mut self, _glowing: bool) {}

    fn is_invulnerable(&self) -> bool {
        false
    }

    fn set_invulnerable(&mut self, _invulnerable: bool) {}

    fn is_silent(&self) -> bool {
        false
    }

    fn set_silent(&mut self, _silent: bool) {}

    fn has_gravity(&self) -> bool {
        true
    }

    fn set_gravity(&mut self, _gravity: bool) {}

    fn is_custom_name_visible(&self) -> bool {
        self.custom_name().is_some()
    }

    fn set_custom_name_visible(&mut self, _visible: bool) {}

    fn is_persistent(&self) -> bool {
        true
    }

    fn set_persistent(&mut self, _persistent: bool) {}

    fn scoreboard_tags(&self) -> &[String] {
        &[]
    }

    fn is_tamed(&self) -> bool {
        false
    }

    fn owner_uuid(&self) -> Option<EntityUuid> {
        None
    }

    fn dropped_item(&self) -> Option<&ItemStack> {
        None
    }
}

pub trait LivingEntity: Entity {
    fn health(&self) -> f64;
    fn max_health(&self) -> f64;
    fn damage(&mut self, amount: f64) -> SdkResult<()>;
    fn ai_enabled(&self) -> bool;
    fn set_ai_enabled(&mut self, enabled: bool);

    fn attribute(&self, _attr: Attribute) -> Option<&AttributeInstance> {
        None
    }

    fn attribute_mut(&mut self, _attr: Attribute) -> Option<&mut AttributeInstance> {
        None
    }

    fn potion_effects(&self) -> &[PotionEffect] {
        &[]
    }

    fn add_potion_effect(&mut self, _effect: PotionEffect) {}

    fn remove_potion_effect(&mut self, _kind: &PotionEffectType) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkError;
    use crate::identity::WorldId;

    const SAMPLE_RAW: u128 = 0x550e8400_e29b_41d4_a716_446655440000;
    const SAMPLE_HYPHENATED: &str = "550e8400-e29b-41d4-a716-446655440000";
    const SAMPLE_COMPACT: &str = "550e8400e29b41d4a716446655440000";

    #[test]
    fn entity_id_basics() {
        let id = EntityId::new(42);
        assert_eq!(id.as_u64(), 42);
        assert_eq!(EntityId::from(42), id);
        assert_eq!(u64::from(id), 42);
        assert_eq!(id.to_string(), "42");
        assert!(EntityId::new(1) < EntityId::new(2));
    }

    #[test]
    fn entity_uuid_round_trip_and_invalid() -> SdkResult<()> {
        let uuid = EntityUuid::parse_str(SAMPLE_HYPHENATED)?;
        assert_eq!(uuid, EntityUuid::new(SAMPLE_RAW));
        assert_eq!(EntityUuid::parse_str(SAMPLE_COMPACT)?, uuid);
        assert_eq!(uuid.to_string(), SAMPLE_HYPHENATED);
        assert_eq!(EntityUuid::from_bytes(uuid.to_bytes()), uuid);
        assert_eq!(
            EntityUuid::parse_str("not-a-uuid"),
            Err(SdkError::InvalidUuid("not-a-uuid".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn equipment_slot_group_matches() {
        let all_slots = [
            EquipmentSlot::Hand,
            EquipmentSlot::OffHand,
            EquipmentSlot::Feet,
            EquipmentSlot::Legs,
            EquipmentSlot::Chest,
            EquipmentSlot::Head,
            EquipmentSlot::Body,
        ];

        for slot in all_slots {
            assert!(EquipmentSlotGroup::Any.matches(slot));
            assert!(!EquipmentSlotGroup::Saddle.matches(slot));
        }

        assert!(EquipmentSlotGroup::MainHand.matches(EquipmentSlot::Hand));
        assert!(!EquipmentSlotGroup::MainHand.matches(EquipmentSlot::OffHand));
        assert!(EquipmentSlotGroup::OffHand.matches(EquipmentSlot::OffHand));
        assert!(EquipmentSlotGroup::Hand.matches(EquipmentSlot::Hand));
        assert!(EquipmentSlotGroup::Hand.matches(EquipmentSlot::OffHand));
        assert!(!EquipmentSlotGroup::Hand.matches(EquipmentSlot::Head));

        assert!(EquipmentSlotGroup::Armor.matches(EquipmentSlot::Feet));
        assert!(EquipmentSlotGroup::Armor.matches(EquipmentSlot::Legs));
        assert!(EquipmentSlotGroup::Armor.matches(EquipmentSlot::Chest));
        assert!(EquipmentSlotGroup::Armor.matches(EquipmentSlot::Head));
        assert!(!EquipmentSlotGroup::Armor.matches(EquipmentSlot::Hand));
        assert!(!EquipmentSlotGroup::Armor.matches(EquipmentSlot::Body));

        assert!(EquipmentSlotGroup::Body.matches(EquipmentSlot::Body));
        assert!(!EquipmentSlotGroup::Body.matches(EquipmentSlot::Chest));
    }

    struct DummyMob {
        id: EntityId,
        uuid: EntityUuid,
        kind: NamespacedKey,
        location: Location,
        velocity: Vec3,
        dead: bool,
        health: f64,
        max_health: f64,
        ai: bool,
        pdc: PersistentDataContainer,
        equipment: Equipment,
        mount: HashMap<MountSlot, ItemStack>,
    }

    impl Entity for DummyMob {
        fn entity_id(&self) -> EntityId {
            self.id
        }
        fn entity_uuid(&self) -> EntityUuid {
            self.uuid
        }
        fn kind(&self) -> &NamespacedKey {
            &self.kind
        }
        fn location(&self) -> Location {
            self.location.clone()
        }
        fn velocity(&self) -> Vec3 {
            self.velocity
        }
        fn set_velocity(&mut self, velocity: Vec3) -> SdkResult<()> {
            self.velocity = velocity;
            Ok(())
        }
        fn teleport(&mut self, dest: Location) -> SdkResult<()> {
            self.location = dest;
            Ok(())
        }
        fn is_dead(&self) -> bool {
            self.dead
        }
        fn remove(&mut self) {
            self.dead = true;
        }
        fn is_on_ground(&self) -> bool {
            true
        }
        fn fire_ticks(&self) -> i32 {
            0
        }
        fn freeze_ticks(&self) -> i32 {
            0
        }
        fn custom_name(&self) -> Option<&Component> {
            None
        }
        fn pdc(&self) -> &PersistentDataContainer {
            &self.pdc
        }
        fn pdc_mut(&mut self) -> &mut PersistentDataContainer {
            &mut self.pdc
        }
    }

    impl EquipmentHolder for DummyMob {
        fn with_equipment(
            &mut self,
            slot: EquipmentSlot,
            f: &mut dyn FnMut(Option<&ItemStack>),
        ) -> bool {
            f(self.equipment.get(slot));
            true
        }

        fn set_equipment(&mut self, slot: EquipmentSlot, item: Option<ItemStack>) -> SdkResult<()> {
            self.equipment.set(slot, item);
            Ok(())
        }
    }

    impl MountEquipmentHolder for DummyMob {
        fn with_mount_equipment(
            &mut self,
            slot: MountSlot,
            f: &mut dyn FnMut(Option<&ItemStack>),
        ) -> bool {
            // Pretend this mob has a saddle slot only, so the false path is covered.
            if slot == MountSlot::Armor {
                return false;
            }
            f(self.mount.get(&slot));
            true
        }

        fn set_mount_equipment(
            &mut self,
            slot: MountSlot,
            item: Option<ItemStack>,
        ) -> SdkResult<()> {
            if slot == MountSlot::Armor {
                return Err(SdkError::Unsupported(
                    "this mount has no armour slot".to_owned(),
                ));
            }
            match item {
                Some(item) => {
                    self.mount.insert(slot, item);
                }
                None => {
                    self.mount.remove(&slot);
                }
            }
            Ok(())
        }
    }

    impl LivingEntity for DummyMob {
        fn health(&self) -> f64 {
            self.health
        }
        fn max_health(&self) -> f64 {
            self.max_health
        }
        fn damage(&mut self, amount: f64) -> SdkResult<()> {
            if !amount.is_finite() || amount < 0.0 {
                return Err(SdkError::InvalidArgument(format!(
                    "invalid damage amount: {amount}"
                )));
            }
            self.health = (self.health - amount).max(0.0);
            if self.health == 0.0 {
                self.dead = true;
            }
            Ok(())
        }
        fn ai_enabled(&self) -> bool {
            self.ai
        }
        fn set_ai_enabled(&mut self, enabled: bool) {
            self.ai = enabled;
        }
    }

    fn dummy_mob() -> SdkResult<DummyMob> {
        Ok(DummyMob {
            id: EntityId::new(7),
            uuid: EntityUuid::new(SAMPLE_RAW),
            kind: NamespacedKey::minecraft("zombie")?,
            location: Location::new(WorldId::new("world")?, 1.0, 64.0, 2.0, 0.0, 0.0),
            velocity: Vec3::default(),
            dead: false,
            health: 20.0,
            max_health: 20.0,
            ai: true,
            pdc: PersistentDataContainer::new(),
            equipment: Equipment::new(),
            mount: HashMap::new(),
        })
    }

    #[test]
    fn persistent_data_default_never_claims_success() -> SdkResult<()> {
        let mut mob = dummy_mob()?;

        assert_eq!(mob.persistent_data(), None);
        assert!(!mob.set_persistent_data(Some(vec![1, 2, 3])));
        assert_eq!(mob.persistent_data(), None);
        Ok(())
    }

    #[test]
    fn living_entity_trait_works() -> SdkResult<()> {
        let mut mob = dummy_mob()?;

        assert_eq!(mob.entity_id(), EntityId::new(7));
        assert_eq!(mob.kind().to_string(), "minecraft:zombie");
        assert!(mob.ai_enabled());
        mob.set_ai_enabled(false);
        assert!(!mob.ai_enabled());
        mob.damage(5.0)?;
        assert_eq!(mob.health(), 15.0);
        assert!(!mob.is_dead());
        mob.remove();
        assert!(mob.is_dead());
        Ok(())
    }

    #[test]
    fn entity_ref_keeps_both_id_representations() {
        let runtime = EntityId::new(42);
        let player = PlayerId::new(SAMPLE_RAW);

        let target = EntityRef::from(runtime);
        assert_eq!(target, EntityRef::Entity(runtime));
        assert_eq!(target.entity_id(), Some(runtime));
        assert_eq!(target.player_id(), None);
        assert_eq!(target.uuid(), None);

        let target = EntityRef::from(player);
        assert_eq!(target, EntityRef::Player(player));
        assert_eq!(target.entity_id(), None);
        assert_eq!(target.player_id(), Some(player));
        assert_eq!(target.uuid(), Some(EntityUuid::new(SAMPLE_RAW)));

        // Constructors are the same path as `From`.
        assert_eq!(EntityRef::entity(runtime), runtime.into());
        assert_eq!(EntityRef::player(player), player.into());

        // A runtime id is not a player uuid, and a player uuid is not truncated
        // into a runtime id: the two stay distinguishable after the trip.
        assert_ne!(
            EntityRef::Entity(EntityId::new(SAMPLE_RAW as u64)),
            EntityRef::Player(player)
        );
    }

    #[test]
    fn entity_pdc_mut_writes_through_both_paths() -> SdkResult<()> {
        use crate::pdc::PdcValue;

        let mut mob = dummy_mob()?;
        let key = NamespacedKey::new("sunrise", "owner")?;

        mob.pdc_mut()
            .set(key.clone(), PdcValue::String("alice".to_owned()));
        assert_eq!(
            mob.pdc().get(&key),
            Some(&PdcValue::String("alice".to_owned()))
        );

        mob.with_pdc(&mut |pdc| {
            pdc.set(key.clone(), PdcValue::String("bob".to_owned()));
        });
        assert_eq!(
            mob.pdc().get(&key),
            Some(&PdcValue::String("bob".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn equipment_holder_covers_armour_hand_and_mount_slots() -> SdkResult<()> {
        use crate::item::MaterialId;

        let mut mob = dummy_mob()?;
        let sword = ItemStack::new(MaterialId::minecraft("diamond_sword")?, 1)?;
        let helmet = ItemStack::new(MaterialId::minecraft("diamond_helmet")?, 1)?;
        let saddle = ItemStack::new(MaterialId::minecraft("saddle")?, 1)?;

        assert!(mob.with_equipment(EquipmentSlot::Hand, &mut |item| {
            assert!(item.is_none());
        }));
        mob.set_equipment(EquipmentSlot::Hand, Some(sword.clone()))?;
        mob.set_equipment(EquipmentSlot::Head, Some(helmet.clone()))?;
        let mut seen = None;
        assert!(mob.with_equipment(EquipmentSlot::Hand, &mut |item| {
            seen = item.cloned();
        }));
        assert_eq!(seen, Some(sword));
        let mut seen = None;
        assert!(mob.with_equipment(EquipmentSlot::Head, &mut |item| {
            seen = item.cloned();
        }));
        assert_eq!(seen, Some(helmet));

        mob.set_equipment(EquipmentSlot::Hand, None)?;
        assert!(mob.with_equipment(EquipmentSlot::Hand, &mut |item| {
            assert!(item.is_none());
        }));

        // Mount slots are their own capability, and an unsupported slot is
        // refused instead of silently written.
        assert!(!mob.with_mount_equipment(MountSlot::Armor, &mut |_item| {
            panic!("unsupported mount slot must not invoke the closure");
        }));
        assert!(mob.set_mount_equipment(MountSlot::Armor, None).is_err());
        mob.set_mount_equipment(MountSlot::Saddle, Some(saddle.clone()))?;
        let mut seen = None;
        assert!(mob.with_mount_equipment(MountSlot::Saddle, &mut |item| {
            seen = item.cloned();
        }));
        assert_eq!(seen, Some(saddle));
        mob.set_mount_equipment(MountSlot::Saddle, None)?;
        assert!(mob.with_mount_equipment(MountSlot::Saddle, &mut |item| {
            assert!(item.is_none());
        }));
        Ok(())
    }
}
