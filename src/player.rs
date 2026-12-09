use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::identity::{PlayerId, PlayerRef};
use crate::inventory::{Inventory, InventoryKind};
use crate::spatial::Location;
use crate::world_services::GameMode;

pub trait Player {
    fn id(&self) -> PlayerId;
    fn name(&self) -> &str;
    fn player_ref(&self) -> PlayerRef;
    fn location(&self) -> Location;
    fn teleport(&mut self, dest: Location) -> SdkResult<()>;
    fn game_mode(&self) -> GameMode;
    fn set_game_mode(&mut self, mode: GameMode);
    fn health(&self) -> f32;
    fn set_health(&mut self, health: f32) -> SdkResult<()>;
    fn food_level(&self) -> u8;
    fn set_food_level(&mut self, level: u8);
    fn inventory(&self) -> &Inventory;
    fn inventory_mut(&mut self) -> &mut Inventory;
    fn send_component(&mut self, msg: &Component);
    fn kick(&mut self, reason: &Component);
    fn is_online(&self) -> bool;
}

#[derive(Clone, Debug)]
pub struct MockPlayer {
    id: PlayerId,
    name: String,
    location: Location,
    game_mode: GameMode,
    health: f32,
    food_level: u8,
    inventory: Inventory,
    sent_components: Vec<Component>,
    kick_reason: Option<Component>,
    online: bool,
}

impl MockPlayer {
    pub fn new(id: PlayerId, name: impl Into<String>, location: Location) -> Self {
        Self {
            id,
            name: name.into(),
            location,
            game_mode: GameMode::Survival,
            health: 20.0,
            food_level: 20,
            inventory: Inventory::new(InventoryKind::Player),
            sent_components: Vec::new(),
            kick_reason: None,
            online: true,
        }
    }

    pub fn sent_components(&self) -> &[Component] {
        &self.sent_components
    }

    pub fn kick_reason(&self) -> Option<&Component> {
        self.kick_reason.as_ref()
    }
}

impl Player for MockPlayer {
    fn id(&self) -> PlayerId {
        self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn player_ref(&self) -> PlayerRef {
        PlayerRef::new(self.id, self.name.clone())
    }

    fn location(&self) -> Location {
        self.location.clone()
    }

    fn teleport(&mut self, dest: Location) -> SdkResult<()> {
        if !self.online {
            return Err(SdkError::InvalidArgument(
                "cannot teleport an offline player".to_owned(),
            ));
        }
        self.location = dest;
        Ok(())
    }

    fn game_mode(&self) -> GameMode {
        self.game_mode
    }

    fn set_game_mode(&mut self, mode: GameMode) {
        self.game_mode = mode;
    }

    fn health(&self) -> f32 {
        self.health
    }

    fn set_health(&mut self, health: f32) -> SdkResult<()> {
        if !health.is_finite() || health < 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "invalid health value: {health}"
            )));
        }
        self.health = health;
        Ok(())
    }

    fn food_level(&self) -> u8 {
        self.food_level
    }

    fn set_food_level(&mut self, level: u8) {
        self.food_level = level.min(20);
    }

    fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    fn inventory_mut(&mut self) -> &mut Inventory {
        &mut self.inventory
    }

    fn send_component(&mut self, msg: &Component) {
        self.sent_components.push(msg.clone());
    }

    fn kick(&mut self, reason: &Component) {
        self.kick_reason = Some(reason.clone());
        self.online = false;
    }

    fn is_online(&self) -> bool {
        self.online
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::WorldId;
    use crate::item::{ItemStack, MaterialId};

    #[test]
    fn mock_player_state_and_mutations() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let id = PlayerId::new(42);
        let mut player = MockPlayer::new(id, "Steve", Location::at(world.clone(), 0.0, 64.0, 0.0));

        assert_eq!(player.id(), id);
        assert_eq!(player.name(), "Steve");
        assert_eq!(player.player_ref(), PlayerRef::new(id, "Steve"));
        assert_eq!(player.game_mode(), GameMode::Survival);
        assert_eq!(player.health(), 20.0);
        assert_eq!(player.food_level(), 20);
        assert!(player.is_online());

        let dest = Location::new(world, 10.0, 72.0, -5.0, 90.0, 0.0);
        player.teleport(dest.clone())?;
        assert_eq!(player.location(), dest);

        player.set_game_mode(GameMode::Creative);
        assert_eq!(player.game_mode(), GameMode::Creative);

        player.set_health(12.5)?;
        assert_eq!(player.health(), 12.5);
        assert!(player.set_health(-1.0).is_err());
        assert!(player.set_health(f32::NAN).is_err());

        player.set_food_level(15);
        assert_eq!(player.food_level(), 15);
        player.set_food_level(99);
        assert_eq!(player.food_level(), 20);

        let apple = ItemStack::new(MaterialId::minecraft("apple")?, 4)?;
        player.inventory_mut().set(0, Some(apple.clone()))?;
        assert_eq!(player.inventory().get(0)?, Some(&apple));
        Ok(())
    }

    #[test]
    fn mock_player_messages_and_kick() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(7),
            "Alex",
            Location::at(world.clone(), 0.0, 64.0, 0.0),
        );

        let welcome = Component::text("Welcome!");
        player.send_component(&welcome);
        assert_eq!(player.sent_components(), &[welcome]);
        assert!(player.kick_reason().is_none());

        let reason = Component::text("Server restarting");
        player.kick(&reason);
        assert!(!player.is_online());
        assert_eq!(player.kick_reason(), Some(&reason));
        assert!(
            player
                .teleport(Location::at(world, 1.0, 64.0, 1.0))
                .is_err()
        );
        Ok(())
    }
}
