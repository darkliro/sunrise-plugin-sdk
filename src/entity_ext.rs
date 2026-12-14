//! Extended entity surfaces layered over [`crate::entity::Entity`].

use crate::entity::{Entity, EntityId};

/// A projectile entity that records who launched it.
pub trait Projectile: Entity {
    fn shooter(&self) -> Option<EntityId>;
}
