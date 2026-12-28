use crate::entity::EntityId;
use crate::event::Cancellable;
use crate::identity::{PlayerId, WorldId};
use crate::spatial::{BlockPos, Vec3};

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

/// Who caused a combat or knockback action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ActionSource {
    Player(PlayerId),
    Entity(EntityId),
    Block {
        world: WorldId,
        pos: BlockPos,
    },
    Plugin(String),
    Server,
    #[default]
    Unknown,
}

impl ActionSource {
    pub const fn new() -> Self {
        Self::Unknown
    }

    pub const fn player(player: PlayerId) -> Self {
        Self::Player(player)
    }

    pub const fn entity(entity: EntityId) -> Self {
        Self::Entity(entity)
    }

    pub fn block(world: WorldId, pos: BlockPos) -> Self {
        Self::Block { world, pos }
    }

    pub fn plugin(name: impl Into<String>) -> Self {
        Self::Plugin(name.into())
    }
}

/// Knockback applied to an entity.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct KnockbackEvent {
    pub entity_id: EntityId,
    pub attacker: Option<EntityId>,
    pub source: ActionSource,
    pub velocity: Vec3,
    pub cancelled: bool,
}

impl KnockbackEvent {
    pub fn new(entity_id: EntityId, velocity: Vec3) -> Self {
        Self {
            entity_id,
            attacker: None,
            source: ActionSource::Unknown,
            velocity,
            cancelled: false,
        }
    }

    pub fn with_attacker(mut self, attacker: EntityId) -> Self {
        self.attacker = Some(attacker);
        self
    }

    pub fn with_source(mut self, source: ActionSource) -> Self {
        self.source = source;
        self
    }
}

/// Knockback applied to an entity by an explosion.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ExplosionKnockbackEvent {
    pub entity_id: EntityId,
    pub explosion: Option<EntityId>,
    pub source: ActionSource,
    pub velocity: Vec3,
    pub cancelled: bool,
}

impl ExplosionKnockbackEvent {
    pub fn new(entity_id: EntityId, velocity: Vec3) -> Self {
        Self {
            entity_id,
            explosion: None,
            source: ActionSource::Unknown,
            velocity,
            cancelled: false,
        }
    }

    pub fn with_explosion(mut self, explosion: EntityId) -> Self {
        self.explosion = Some(explosion);
        self
    }
}

/// A player's velocity being modified by the host.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PlayerVelocityEvent {
    pub player: PlayerId,
    pub velocity: Vec3,
    pub cancelled: bool,
}

impl PlayerVelocityEvent {
    pub fn new(player: PlayerId, velocity: Vec3) -> Self {
        Self {
            player,
            velocity,
            cancelled: false,
        }
    }
}

/// A critical hit roll before damage is applied.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct CriticalHitEvent {
    pub attacker: EntityId,
    pub target: Option<EntityId>,
    pub base_damage: f64,
    pub damage_multiplier: f64,
    pub critical: bool,
    pub source: ActionSource,
    pub cancelled: bool,
}

impl CriticalHitEvent {
    pub fn new(attacker: EntityId, base_damage: f64) -> Self {
        Self {
            attacker,
            target: None,
            base_damage,
            damage_multiplier: 1.5,
            critical: true,
            source: ActionSource::Unknown,
            cancelled: false,
        }
    }

    pub fn with_target(mut self, target: EntityId) -> Self {
        self.target = Some(target);
        self
    }

    pub fn with_damage_multiplier(mut self, damage_multiplier: f64) -> Self {
        self.damage_multiplier = damage_multiplier;
        self
    }
}

/// A sweep attack before its area damage is applied.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct SweepAttackEvent {
    pub player: PlayerId,
    pub targets: Vec<EntityId>,
    pub damage: f64,
    pub source: ActionSource,
    pub cancelled: bool,
}

impl SweepAttackEvent {
    pub fn new(player: PlayerId, damage: f64) -> Self {
        Self {
            player,
            targets: Vec::new(),
            damage,
            source: ActionSource::Player(player),
            cancelled: false,
        }
    }

    pub fn with_targets(mut self, targets: Vec<EntityId>) -> Self {
        self.targets = targets;
        self
    }
}

impl_cancellable!(
    KnockbackEvent,
    ExplosionKnockbackEvent,
    PlayerVelocityEvent,
    CriticalHitEvent,
    SweepAttackEvent,
);
