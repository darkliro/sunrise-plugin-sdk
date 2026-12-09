use std::collections::BTreeMap;

use crate::admin::ResourcePackRequest;
use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::identity::{PlayerId, PlayerRef};
use crate::inventory::{Inventory, InventoryKind};
use crate::item::MaterialId;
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

    fn exp_level(&self) -> u32;
    fn set_exp_level(&mut self, level: u32);
    fn exp_progress(&self) -> f32;
    fn set_exp_progress(&mut self, progress: f32) -> SdkResult<()>;
    fn total_experience(&self) -> u32;
    fn set_total_experience(&mut self, total: u32);

    fn get_cooldown(&self, material: &MaterialId) -> u32;
    fn set_cooldown(&mut self, material: MaterialId, ticks: u32);
    fn has_cooldown(&self, material: &MaterialId) -> bool;

    fn allow_flight(&self) -> bool;
    fn set_allow_flight(&mut self, allow: bool);
    fn is_flying(&self) -> bool;
    fn set_flying(&mut self, flying: bool);
    fn fly_speed(&self) -> f32;
    fn set_fly_speed(&mut self, speed: f32) -> SdkResult<()>;
    fn walk_speed(&self) -> f32;
    fn set_walk_speed(&mut self, speed: f32) -> SdkResult<()>;

    fn tab_list_header(&self) -> Option<&Component>;
    fn tab_list_footer(&self) -> Option<&Component>;
    fn set_tab_list_header_footer(&mut self, header: Option<Component>, footer: Option<Component>);
    fn player_list_name(&self) -> Option<&Component>;
    fn set_player_list_name(&mut self, name: Option<Component>);
    fn ping_ms(&self) -> u32;
    fn locale(&self) -> &str;
    fn send_resource_pack(&mut self, req: ResourcePackRequest);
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
    exp_level: u32,
    exp_progress: f32,
    total_experience: u32,
    cooldowns: BTreeMap<MaterialId, u32>,
    allow_flight: bool,
    flying: bool,
    fly_speed: f32,
    walk_speed: f32,
    tab_list_header: Option<Component>,
    tab_list_footer: Option<Component>,
    player_list_name: Option<Component>,
    ping_ms: u32,
    locale: String,
    sent_resource_packs: Vec<ResourcePackRequest>,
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
            exp_level: 0,
            exp_progress: 0.0,
            total_experience: 0,
            cooldowns: BTreeMap::new(),
            allow_flight: false,
            flying: false,
            fly_speed: 0.1,
            walk_speed: 0.2,
            tab_list_header: None,
            tab_list_footer: None,
            player_list_name: None,
            ping_ms: 0,
            locale: "en_us".to_owned(),
            sent_resource_packs: Vec::new(),
        }
    }

    pub fn sent_components(&self) -> &[Component] {
        &self.sent_components
    }

    pub fn kick_reason(&self) -> Option<&Component> {
        self.kick_reason.as_ref()
    }

    pub fn sent_resource_packs(&self) -> &[ResourcePackRequest] {
        &self.sent_resource_packs
    }

    pub fn set_ping_ms(&mut self, ping_ms: u32) {
        self.ping_ms = ping_ms;
    }

    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.locale = locale.into();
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

    fn exp_level(&self) -> u32 {
        self.exp_level
    }

    fn set_exp_level(&mut self, level: u32) {
        self.exp_level = level;
    }

    fn exp_progress(&self) -> f32 {
        self.exp_progress
    }

    fn set_exp_progress(&mut self, progress: f32) -> SdkResult<()> {
        if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
            return Err(SdkError::InvalidArgument(format!(
                "invalid exp progress value: {progress}"
            )));
        }
        self.exp_progress = progress;
        Ok(())
    }

    fn total_experience(&self) -> u32 {
        self.total_experience
    }

    fn set_total_experience(&mut self, total: u32) {
        self.total_experience = total;
    }

    fn get_cooldown(&self, material: &MaterialId) -> u32 {
        self.cooldowns.get(material).copied().unwrap_or(0)
    }

    fn set_cooldown(&mut self, material: MaterialId, ticks: u32) {
        if ticks == 0 {
            self.cooldowns.remove(&material);
        } else {
            self.cooldowns.insert(material, ticks);
        }
    }

    fn has_cooldown(&self, material: &MaterialId) -> bool {
        self.get_cooldown(material) > 0
    }

    fn allow_flight(&self) -> bool {
        self.allow_flight
    }

    fn set_allow_flight(&mut self, allow: bool) {
        self.allow_flight = allow;
    }

    fn is_flying(&self) -> bool {
        self.flying
    }

    fn set_flying(&mut self, flying: bool) {
        self.flying = flying;
    }

    fn fly_speed(&self) -> f32 {
        self.fly_speed
    }

    fn set_fly_speed(&mut self, speed: f32) -> SdkResult<()> {
        if !speed.is_finite() || !(-1.0..=1.0).contains(&speed) {
            return Err(SdkError::InvalidArgument(format!(
                "invalid fly speed value: {speed}"
            )));
        }
        self.fly_speed = speed;
        Ok(())
    }

    fn walk_speed(&self) -> f32 {
        self.walk_speed
    }

    fn set_walk_speed(&mut self, speed: f32) -> SdkResult<()> {
        if !speed.is_finite() || !(-1.0..=1.0).contains(&speed) {
            return Err(SdkError::InvalidArgument(format!(
                "invalid walk speed value: {speed}"
            )));
        }
        self.walk_speed = speed;
        Ok(())
    }

    fn tab_list_header(&self) -> Option<&Component> {
        self.tab_list_header.as_ref()
    }

    fn tab_list_footer(&self) -> Option<&Component> {
        self.tab_list_footer.as_ref()
    }

    fn set_tab_list_header_footer(&mut self, header: Option<Component>, footer: Option<Component>) {
        self.tab_list_header = header;
        self.tab_list_footer = footer;
    }

    fn player_list_name(&self) -> Option<&Component> {
        self.player_list_name.as_ref()
    }

    fn set_player_list_name(&mut self, name: Option<Component>) {
        self.player_list_name = name;
    }

    fn ping_ms(&self) -> u32 {
        self.ping_ms
    }

    fn locale(&self) -> &str {
        &self.locale
    }

    fn send_resource_pack(&mut self, req: ResourcePackRequest) {
        self.sent_resource_packs.push(req);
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

    #[test]
    fn mock_player_experience_and_cooldowns() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(11),
            "Notch",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        assert_eq!(player.exp_level(), 0);
        assert_eq!(player.exp_progress(), 0.0);
        assert_eq!(player.total_experience(), 0);

        player.set_exp_level(30);
        assert_eq!(player.exp_level(), 30);
        player.set_exp_progress(0.75)?;
        assert_eq!(player.exp_progress(), 0.75);
        player.set_total_experience(1395);
        assert_eq!(player.total_experience(), 1395);

        assert!(player.set_exp_progress(-0.01).is_err());
        assert!(player.set_exp_progress(1.01).is_err());
        assert!(player.set_exp_progress(f32::NAN).is_err());
        assert!(player.set_exp_progress(f32::INFINITY).is_err());

        let pearl = MaterialId::minecraft("ender_pearl")?;
        assert_eq!(player.get_cooldown(&pearl), 0);
        assert!(!player.has_cooldown(&pearl));

        player.set_cooldown(pearl.clone(), 20);
        assert_eq!(player.get_cooldown(&pearl), 20);
        assert!(player.has_cooldown(&pearl));

        player.set_cooldown(pearl.clone(), 0);
        assert_eq!(player.get_cooldown(&pearl), 0);
        assert!(!player.has_cooldown(&pearl));
        Ok(())
    }

    #[test]
    fn mock_player_flight_and_speeds() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(12),
            "Jeb",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        assert!(!player.allow_flight());
        assert!(!player.is_flying());
        assert_eq!(player.fly_speed(), 0.1);
        assert_eq!(player.walk_speed(), 0.2);

        player.set_allow_flight(true);
        player.set_flying(true);
        assert!(player.allow_flight());
        assert!(player.is_flying());

        player.set_fly_speed(0.5)?;
        assert_eq!(player.fly_speed(), 0.5);
        player.set_fly_speed(-1.0)?;
        assert_eq!(player.fly_speed(), -1.0);
        assert!(player.set_fly_speed(-1.1).is_err());
        assert!(player.set_fly_speed(1.1).is_err());
        assert!(player.set_fly_speed(f32::NAN).is_err());
        assert!(player.set_fly_speed(f32::NEG_INFINITY).is_err());

        player.set_walk_speed(0.4)?;
        assert_eq!(player.walk_speed(), 0.4);
        player.set_walk_speed(1.0)?;
        assert_eq!(player.walk_speed(), 1.0);
        assert!(player.set_walk_speed(-1.1).is_err());
        assert!(player.set_walk_speed(1.1).is_err());
        assert!(player.set_walk_speed(f32::NAN).is_err());
        assert!(player.set_walk_speed(f32::INFINITY).is_err());
        Ok(())
    }

    #[test]
    fn mock_player_tab_list_client_info_and_resource_packs() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(13),
            "Dinnerbone",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        assert!(player.tab_list_header().is_none());
        assert!(player.tab_list_footer().is_none());
        assert!(player.player_list_name().is_none());
        assert_eq!(player.ping_ms(), 0);
        assert_eq!(player.locale(), "en_us");
        assert!(player.sent_resource_packs().is_empty());

        let header = Component::text("Sunrise Network");
        let footer = Component::text("play.sunrise.gg");
        player.set_tab_list_header_footer(Some(header.clone()), Some(footer.clone()));
        assert_eq!(player.tab_list_header(), Some(&header));
        assert_eq!(player.tab_list_footer(), Some(&footer));

        let list_name = Component::text("[Admin] Dinnerbone");
        player.set_player_list_name(Some(list_name.clone()));
        assert_eq!(player.player_list_name(), Some(&list_name));
        player.set_player_list_name(None);
        assert!(player.player_list_name().is_none());

        player.set_ping_ms(42);
        assert_eq!(player.ping_ms(), 42);
        player.set_locale("fr_fr");
        assert_eq!(player.locale(), "fr_fr");

        let pack = ResourcePackRequest {
            id: 99,
            url: "https://example.com/pack.zip".to_owned(),
            hash: Some("abcdef1234567890".to_owned()),
            required: true,
            prompt: Some(Component::text("Accept server pack")),
        };
        player.send_resource_pack(pack.clone());
        assert_eq!(player.sent_resource_packs(), &[pack]);
        Ok(())
    }
}
