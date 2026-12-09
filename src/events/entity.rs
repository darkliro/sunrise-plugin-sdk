use crate::combat::{DamageCause, DamageSource};
use crate::entity::{EntityId, SpawnReason};
use crate::event::Cancellable;
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::potion::{PotionEffect, PotionEffectType};
use crate::spatial::{BlockPos, Location, Vec3};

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RegainReason {
    Regen,
    Satiated,
    Eating,
    EnderCrystal,
    Magic,
    MagicRegen,
    WitherSpawn,
    Wither,
    Custom,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TargetReason {
    TargetDied,
    ClosestPlayer,
    TargetAttackedEntity,
    ForgotTarget,
    OwnerAttackedTarget,
    RandomTarget,
    Custom,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PotionEffectAction {
    Added,
    Changed,
    Cleared,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntitySpawnEvent {
    pub entity_id: EntityId,
    pub entity_type: NamespacedKey,
    pub location: Location,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CreatureSpawnEvent {
    pub entity_id: EntityId,
    pub entity_type: NamespacedKey,
    pub location: Location,
    pub spawn_reason: SpawnReason,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityDeathEvent {
    pub entity_id: EntityId,
    pub entity_type: NamespacedKey,
    pub drops: Vec<ItemStack>,
    pub dropped_exp: u32,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityDamageEvent {
    pub entity_id: EntityId,
    pub damage: f64,
    pub final_damage: f64,
    pub cause: DamageCause,
    pub source: DamageSource,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityDamageByEntityEvent {
    pub entity_id: EntityId,
    pub damager_id: EntityId,
    pub damage: f64,
    pub final_damage: f64,
    pub cause: DamageCause,
    pub source: DamageSource,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityDamageByBlockEvent {
    pub entity_id: EntityId,
    pub damager_block: Option<BlockPos>,
    pub damage: f64,
    pub final_damage: f64,
    pub cause: DamageCause,
    pub source: DamageSource,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityRegainHealthEvent {
    pub entity_id: EntityId,
    pub amount: f64,
    pub reason: RegainReason,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityTargetEvent {
    pub entity_id: EntityId,
    pub target: Option<EntityId>,
    pub reason: TargetReason,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityTeleportEvent {
    pub entity_id: EntityId,
    pub from: Location,
    pub to: Option<Location>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityExplodeEvent {
    pub entity_id: EntityId,
    pub location: Location,
    pub blocks: Vec<BlockPos>,
    pub yield_ratio: f32,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityCombustEvent {
    pub entity_id: EntityId,
    pub duration_ticks: u32,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityPotionEffectEvent {
    pub entity_id: EntityId,
    pub old_effect: Option<PotionEffect>,
    pub new_effect: Option<PotionEffect>,
    pub effect_type: PotionEffectType,
    pub action: PotionEffectAction,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityPickupItemEvent {
    pub entity_id: EntityId,
    pub item_entity_id: EntityId,
    pub item: ItemStack,
    pub remaining: u8,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProjectileLaunchEvent {
    pub entity_id: EntityId,
    pub shooter: Option<EntityId>,
    pub velocity: Vec3,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProjectileHitEvent {
    pub entity_id: EntityId,
    pub hit_entity: Option<EntityId>,
    pub hit_block: Option<BlockPos>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FoodLevelChangeEvent {
    pub entity_id: EntityId,
    pub food_level: i32,
    pub item: Option<ItemStack>,
    pub cancelled: bool,
}

impl_cancellable!(
    EntitySpawnEvent,
    CreatureSpawnEvent,
    EntityDeathEvent,
    EntityDamageEvent,
    EntityDamageByEntityEvent,
    EntityDamageByBlockEvent,
    EntityRegainHealthEvent,
    EntityTargetEvent,
    EntityTeleportEvent,
    EntityExplodeEvent,
    EntityCombustEvent,
    EntityPotionEffectEvent,
    EntityPickupItemEvent,
    ProjectileLaunchEvent,
    ProjectileHitEvent,
    FoodLevelChangeEvent,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event};
    use crate::live_host::LiveServerHost;
    use crate::identity::WorldId;
    use crate::item::MaterialId;

    fn assert_cancellable_roundtrip<E: Cancellable>(mut event: E) {
        assert!(!event.is_cancelled());
        event.set_cancelled(true);
        assert!(event.is_cancelled());
        event.set_cancelled(false);
        assert!(!event.is_cancelled());
    }

    #[test]
    fn entity_damage_and_spawn_events_cancellable() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let loc = Location::new(world, 1.0, 64.0, 2.0, 0.0, 0.0);
        let source = DamageSource::new(
            NamespacedKey::new("minecraft", "player_attack")?,
            Some(EntityId(2)),
            Some(EntityId(2)),
            Some(loc.clone()),
        )?;

        assert_cancellable_roundtrip(EntitySpawnEvent {
            entity_id: EntityId(1),
            entity_type: NamespacedKey::new("minecraft", "zombie")?,
            location: loc.clone(),
            cancelled: false,
        });
        assert_cancellable_roundtrip(CreatureSpawnEvent {
            entity_id: EntityId(1),
            entity_type: NamespacedKey::new("minecraft", "skeleton")?,
            location: loc.clone(),
            spawn_reason: SpawnReason::Natural,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityDeathEvent {
            entity_id: EntityId(1),
            entity_type: NamespacedKey::new("minecraft", "zombie")?,
            drops: vec![ItemStack::new(MaterialId::minecraft("rotten_flesh")?, 2)?],
            dropped_exp: 5,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityDamageEvent {
            entity_id: EntityId(1),
            damage: 6.0,
            final_damage: 4.5,
            cause: DamageCause::EntityAttack,
            source: source.clone(),
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityDamageByEntityEvent {
            entity_id: EntityId(1),
            damager_id: EntityId(2),
            damage: 6.0,
            final_damage: 4.5,
            cause: DamageCause::EntityAttack,
            source: source.clone(),
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityDamageByBlockEvent {
            entity_id: EntityId(1),
            damager_block: Some(BlockPos::new(1, 63, 2)),
            damage: 2.0,
            final_damage: 2.0,
            cause: DamageCause::Contact,
            source,
            cancelled: false,
        });
        Ok(())
    }

    #[test]
    fn entity_lifecycle_and_combat_events_dispatch_on_bus() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let loc = Location::new(world, 0.0, 70.0, 0.0, 0.0, 0.0);

        assert_cancellable_roundtrip(EntityRegainHealthEvent {
            entity_id: EntityId(1),
            amount: 2.0,
            reason: RegainReason::Regen,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityTargetEvent {
            entity_id: EntityId(1),
            target: Some(EntityId(2)),
            reason: TargetReason::ClosestPlayer,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityTeleportEvent {
            entity_id: EntityId(1),
            from: loc.clone(),
            to: Some(loc.clone()),
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityExplodeEvent {
            entity_id: EntityId(3),
            location: loc,
            blocks: vec![BlockPos::new(0, 69, 0)],
            yield_ratio: 0.3,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityCombustEvent {
            entity_id: EntityId(1),
            duration_ticks: 100,
            cancelled: false,
        });

        let effect_type = PotionEffectType::new(NamespacedKey::new("minecraft", "speed")?);
        let effect = PotionEffect::new(effect_type.clone(), 200, 1, false, true, true)?;
        assert_cancellable_roundtrip(EntityPotionEffectEvent {
            entity_id: EntityId(1),
            old_effect: None,
            new_effect: Some(effect),
            effect_type,
            action: PotionEffectAction::Added,
            cancelled: false,
        });
        assert_cancellable_roundtrip(EntityPickupItemEvent {
            entity_id: EntityId(1),
            item_entity_id: EntityId(9),
            item: ItemStack::new(MaterialId::minecraft("diamond")?, 1)?,
            remaining: 0,
            cancelled: false,
        });
        assert_cancellable_roundtrip(ProjectileLaunchEvent {
            entity_id: EntityId(10),
            shooter: Some(EntityId(1)),
            velocity: Vec3::new(0.0, 0.5, 1.0),
            cancelled: false,
        });
        assert_cancellable_roundtrip(ProjectileHitEvent {
            entity_id: EntityId(10),
            hit_entity: None,
            hit_block: Some(BlockPos::new(4, 64, 4)),
            cancelled: false,
        });

        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable::<FoodLevelChangeEvent>(
            "hunger-guard",
            EventPriority::Normal,
            false,
            |event, _| {
                if event.food_level < 10 {
                    event.set_cancelled(true);
                }
            },
        );
        let mut food_event = FoodLevelChangeEvent {
            entity_id: EntityId(1),
            food_level: 8,
            item: Some(ItemStack::new(MaterialId::minecraft("bread")?, 1)?),
            cancelled: false,
        };
        let _ = dispatch_event(&mut host, &mut food_event);
        assert!(food_event.is_cancelled());
        Ok(())
    }
}
