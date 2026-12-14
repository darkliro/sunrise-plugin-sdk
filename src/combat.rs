use crate::entity::EntityId;
use crate::error::{SdkError, SdkResult};
use crate::pdc::NamespacedKey;
use crate::spatial::Location;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DamageCause {
    Contact,
    EntityAttack,
    EntitySweepAttack,
    Projectile,
    Suffocation,
    Fall,
    Fire,
    FireTick,
    Melting,
    Lava,
    Drowning,
    BlockExplosion,
    EntityExplosion,
    Void,
    Lightning,
    Suicide,
    Starvation,
    Poison,
    Magic,
    Wither,
    FallingBlock,
    Thorns,
    DragonBreath,
    Custom,
    FlyIntoWall,
    HotFloor,
    Cramming,
    Dryout,
    Freeze,
    SonicBoom,
    MaceSmash,
    Kill,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawDamageSource"))]
pub struct DamageSource {
    damage_type: NamespacedKey,
    causing_entity: Option<EntityId>,
    direct_entity: Option<EntityId>,
    damage_location: Option<Location>,
}

fn validate_location(loc: &Location) -> SdkResult<()> {
    if loc.x.is_finite()
        && loc.y.is_finite()
        && loc.z.is_finite()
        && loc.yaw.is_finite()
        && loc.pitch.is_finite()
    {
        Ok(())
    } else {
        Err(SdkError::InvalidArgument(
            "damage_location coordinates and rotation must be finite".to_owned(),
        ))
    }
}

impl DamageSource {
    pub fn new(
        damage_type: NamespacedKey,
        causing_entity: Option<EntityId>,
        direct_entity: Option<EntityId>,
        damage_location: Option<Location>,
    ) -> SdkResult<Self> {
        if let Some(ref loc) = damage_location {
            validate_location(loc)?;
        }
        Ok(Self {
            damage_type,
            causing_entity,
            direct_entity,
            damage_location,
        })
    }

    pub fn damage_type(&self) -> &NamespacedKey {
        &self.damage_type
    }

    pub const fn causing_entity(&self) -> Option<EntityId> {
        self.causing_entity
    }

    pub const fn direct_entity(&self) -> Option<EntityId> {
        self.direct_entity
    }

    pub fn damage_location(&self) -> Option<&Location> {
        self.damage_location.as_ref()
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawDamageSource {
    damage_type: NamespacedKey,
    causing_entity: Option<EntityId>,
    direct_entity: Option<EntityId>,
    damage_location: Option<Location>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawDamageSource> for DamageSource {
    type Error = SdkError;

    fn try_from(raw: RawDamageSource) -> Result<Self, Self::Error> {
        Self::new(
            raw.damage_type,
            raw.causing_entity,
            raw.direct_entity,
            raw.damage_location,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::WorldId;

    #[test]
    fn damage_source_valid_construction() -> SdkResult<()> {
        let loc = Location::new(WorldId::new("world")?, 10.0, 64.0, -5.5, 90.0, 0.0);
        let src = DamageSource::new(
            NamespacedKey::minecraft("player_attack")?,
            Some(EntityId::new(1)),
            Some(EntityId::new(2)),
            Some(loc.clone()),
        )?;

        assert_eq!(src.damage_type().to_string(), "minecraft:player_attack");
        assert_eq!(src.causing_entity(), Some(EntityId::new(1)));
        assert_eq!(src.direct_entity(), Some(EntityId::new(2)));
        assert_eq!(src.damage_location(), Some(&loc));
        Ok(())
    }

    #[test]
    fn damage_source_none_location_is_valid() -> SdkResult<()> {
        let src = DamageSource::new(NamespacedKey::minecraft("generic")?, None, None, None)?;
        assert_eq!(src.damage_location(), None);
        assert_eq!(src.causing_entity(), None);
        assert_eq!(src.direct_entity(), None);
        Ok(())
    }

    #[test]
    fn damage_source_rejects_non_finite_location() -> SdkResult<()> {
        let world = WorldId::new("world")?;
        let key = NamespacedKey::minecraft("fall")?;

        let bad_locations = [
            Location::new(world.clone(), f64::NAN, 0.0, 0.0, 0.0, 0.0),
            Location::new(world.clone(), 0.0, f64::INFINITY, 0.0, 0.0, 0.0),
            Location::new(world.clone(), 0.0, 0.0, f64::NEG_INFINITY, 0.0, 0.0),
            Location::new(world.clone(), 0.0, 0.0, 0.0, f32::NAN, 0.0),
            Location::new(world, 0.0, 0.0, 0.0, 0.0, f32::INFINITY),
        ];

        for loc in bad_locations {
            let err = DamageSource::new(key.clone(), None, None, Some(loc));
            assert!(matches!(err, Err(SdkError::InvalidArgument(_))));
        }
        Ok(())
    }

    #[test]
    fn damage_cause_variants_distinct() {
        assert_ne!(DamageCause::MaceSmash, DamageCause::SonicBoom);
        assert_ne!(DamageCause::Kill, DamageCause::Void);
        assert_ne!(DamageCause::EntityAttack, DamageCause::EntitySweepAttack);
    }
}
