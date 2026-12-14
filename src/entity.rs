use std::fmt;
use std::str::FromStr;

use crate::component::Component;
use crate::error::SdkResult;
use crate::identity::PlayerId;
use crate::pdc::{NamespacedKey, PersistentDataContainer};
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
            Self::Saddle => false,
        }
    }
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
}

pub trait LivingEntity: Entity {
    fn health(&self) -> f64;
    fn max_health(&self) -> f64;
    fn damage(&mut self, amount: f64) -> SdkResult<()>;
    fn ai_enabled(&self) -> bool;
    fn set_ai_enabled(&mut self, enabled: bool);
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
}
