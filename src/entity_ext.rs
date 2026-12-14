//! Extended entity surfaces layered over [`crate::entity::Entity`].

use crate::entity::{Entity, EntityId};

/// A projectile entity that records who launched it.
pub trait Projectile: Entity {
    fn shooter(&self) -> Option<EntityId>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Component;
    use crate::entity::{Equipment, EquipmentHolder, EquipmentSlot, EntityUuid};
    use crate::error::SdkResult;
    use crate::identity::{PlayerId, WorldId};
    use crate::item::{ItemStack, MaterialId};
    use crate::pdc::{NamespacedKey, PersistentDataContainer};
    use crate::player::{MockPlayer, Player};
    use crate::spatial::{Location, Vec3};
    use crate::world::{MockWorld, World};

    fn item(name: &str, amount: u8) -> SdkResult<ItemStack> {
        ItemStack::new(MaterialId::minecraft(name)?, amount)
    }

    fn location() -> SdkResult<Location> {
        Ok(Location::new(WorldId::new("world")?, 1.0, 64.0, 2.0, 0.0, 0.0))
    }

    #[test]
    fn mock_world_entity_metadata_flags_round_trip() -> SdkResult<()> {
        let mut world = MockWorld::new(WorldId::new("world")?);
        let id = World::spawn_entity(
            &mut world,
            NamespacedKey::minecraft("zombie")?,
            location()?,
        )?;
        assert!(world.with_entity(id, &mut |entity| {
            assert!(!entity.is_glowing());
            assert!(!entity.is_invulnerable());
            assert!(!entity.is_silent());
            assert!(entity.has_gravity());
            assert!(entity.is_persistent());
            assert!(entity.is_custom_name_visible());
            entity.set_glowing(true);
            entity.set_invulnerable(true);
            entity.set_silent(true);
            entity.set_gravity(false);
            entity.set_custom_name_visible(false);
            entity.set_persistent(false);
        }));
        assert!(world.with_entity(id, &mut |entity| {
            assert!(entity.is_glowing());
            assert!(entity.is_invulnerable());
            assert!(entity.is_silent());
            assert!(!entity.has_gravity());
            assert!(!entity.is_custom_name_visible());
            assert!(!entity.is_persistent());
            entity.set_glowing(false);
            entity.set_invulnerable(false);
            entity.set_silent(false);
            entity.set_gravity(true);
            entity.set_custom_name_visible(true);
            entity.set_persistent(true);
        }));
        assert!(world.with_entity(id, &mut |entity| {
            assert!(!entity.is_glowing());
            assert!(entity.has_gravity());
            assert!(entity.is_persistent());
        }));
        assert!(!world.with_player_entity(PlayerId::new(7), &mut |_entity| {
            panic!("unrelated player must not resolve to a mob");
        }));
        Ok(())
    }

    #[test]
    fn player_hand_and_armor_helpers_round_trip() -> SdkResult<()> {
        let mut player = MockPlayer::new(
            PlayerId::new(7),
            "alice",
            location()?,
        );
        let sword = item("diamond_sword", 1)?;
        let shield = item("shield", 1)?;
        let boots = item("diamond_boots", 1)?;
        let leggings = item("diamond_leggings", 1)?;
        let chestplate = item("diamond_chestplate", 1)?;
        let helmet = item("diamond_helmet", 1)?;

        player.set_held_item_slot(4)?;
        assert_eq!(player.held_item_slot(), 4);
        assert!(player.set_held_item_slot(9).is_err());
        player.set_main_hand(Some(sword.clone()))?;
        assert_eq!(player.main_hand(), Some(&sword));
        assert_eq!(player.inventory().get(4)?, Some(&sword));

        player.set_off_hand(Some(shield.clone()))?;
        assert_eq!(player.off_hand(), Some(&shield));

        player.set_helmet(Some(helmet.clone()))?;
        player.set_chestplate(Some(chestplate.clone()))?;
        player.set_leggings(Some(leggings.clone()))?;
        player.set_boots(Some(boots.clone()))?;
        assert_eq!(player.helmet(), Some(&helmet));
        assert_eq!(player.chestplate(), Some(&chestplate));
        assert_eq!(player.leggings(), Some(&leggings));
        assert_eq!(player.boots(), Some(&boots));
        assert_eq!(
            player.armor_contents(),
            vec![
                Some(boots.clone()),
                Some(leggings.clone()),
                Some(chestplate.clone()),
                Some(helmet.clone()),
            ]
        );

        let replacement = vec![
            None,
            Some(leggings.clone()),
            None,
            Some(helmet.clone()),
        ];
        player.set_armor_contents(replacement.clone())?;
        assert_eq!(player.armor_contents(), replacement);
        assert!(player.set_armor_contents(vec![None; 3]).is_err());

        player.set_main_hand(None)?;
        assert!(player.main_hand().is_none());
        Ok(())
    }

    struct TestProjectile {
        id: EntityId,
        shooter: Option<EntityId>,
        kind: NamespacedKey,
        location: Location,
        equipment: Equipment,
        pdc: PersistentDataContainer,
        dead: bool,
    }

    impl Entity for TestProjectile {
        fn entity_id(&self) -> EntityId {
            self.id
        }

        fn entity_uuid(&self) -> EntityUuid {
            EntityUuid::new(u128::from(self.id.as_u64()))
        }

        fn kind(&self) -> &NamespacedKey {
            &self.kind
        }

        fn location(&self) -> Location {
            self.location.clone()
        }

        fn velocity(&self) -> Vec3 {
            Vec3::default()
        }

        fn set_velocity(&mut self, _velocity: Vec3) -> SdkResult<()> {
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
            false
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

    impl EquipmentHolder for TestProjectile {
        fn with_equipment(
            &mut self,
            slot: EquipmentSlot,
            f: &mut dyn FnMut(Option<&ItemStack>),
        ) -> bool {
            f(self.equipment.get(slot));
            true
        }

        fn set_equipment(
            &mut self,
            slot: EquipmentSlot,
            item: Option<ItemStack>,
        ) -> SdkResult<()> {
            self.equipment.set(slot, item);
            Ok(())
        }
    }

    impl Projectile for TestProjectile {
        fn shooter(&self) -> Option<EntityId> {
            self.shooter
        }
    }

    #[test]
    fn projectile_shooter_and_equipment_slots_round_trip() -> SdkResult<()> {
        let shooter = EntityId::new(17);
        let arrow_id = EntityId::new(23);
        let mut projectile = TestProjectile {
            id: arrow_id,
            shooter: Some(shooter),
            kind: NamespacedKey::minecraft("arrow")?,
            location: location()?,
            equipment: Equipment::new(),
            pdc: PersistentDataContainer::new(),
            dead: false,
        };
        assert_eq!(projectile.entity_id(), arrow_id);
        assert_eq!(projectile.shooter(), Some(shooter));
        assert!(!projectile.is_dead());
        assert!(projectile.has_gravity());
        assert!(projectile.is_persistent());
        assert!(!projectile.is_glowing());

        let bow = item("bow", 1)?;
        let helmet = item("iron_helmet", 1)?;
        assert!(projectile.with_equipment(EquipmentSlot::Hand, &mut |slot| {
            assert!(slot.is_none());
        }));
        projectile.set_equipment(EquipmentSlot::Hand, Some(bow.clone()))?;
        projectile.set_equipment(EquipmentSlot::Head, Some(helmet.clone()))?;
        let mut seen_hand = None;
        assert!(projectile.with_equipment(EquipmentSlot::Hand, &mut |slot| {
            seen_hand = slot.cloned();
        }));
        let mut seen_head = None;
        assert!(projectile.with_equipment(EquipmentSlot::Head, &mut |slot| {
            seen_head = slot.cloned();
        }));
        assert_eq!(seen_hand, Some(bow));
        assert_eq!(seen_head, Some(helmet));
        projectile.set_equipment(EquipmentSlot::Head, None)?;
        assert!(projectile.with_equipment(EquipmentSlot::Head, &mut |slot| {
            assert!(slot.is_none());
        }));

        projectile.remove();
        assert!(projectile.is_dead());
        Ok(())
    }
}
