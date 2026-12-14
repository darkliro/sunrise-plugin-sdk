use std::collections::{BTreeMap, HashMap};

use crate::admin::ResourcePackRequest;
use crate::attribute::{Attribute, AttributeInstance};
use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::feedback::Title;
use crate::identity::{InventoryId, PlayerId, PlayerRef};
use crate::inventory::{Inventory, InventoryKind, InventoryView};
use crate::item::{ItemStack, MaterialId};
use crate::pdc::PersistentDataContainer;
use crate::potion::{PotionEffect, PotionEffectType};
use crate::spatial::{Location, Vec3};
use crate::world_services::GameMode;

pub trait OfflinePlayer {
    fn id(&self) -> PlayerId;
    fn name(&self) -> Option<&str>;
    fn is_online(&self) -> bool;
    fn is_op(&self) -> bool;
    fn set_op(&mut self, op: bool);
    fn is_banned(&self) -> bool;
    fn is_whitelisted(&self) -> bool;
    fn first_played_ms(&self) -> u64;
    fn last_seen_ms(&self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockOfflinePlayer {
    id: PlayerId,
    name: Option<String>,
    online: bool,
    op: bool,
    banned: bool,
    whitelisted: bool,
    first_played_ms: u64,
    last_seen_ms: u64,
}

impl MockOfflinePlayer {
    pub fn new(id: PlayerId, name: Option<String>) -> Self {
        Self {
            id,
            name,
            online: false,
            op: false,
            banned: false,
            whitelisted: false,
            first_played_ms: 0,
            last_seen_ms: 0,
        }
    }

    pub fn set_name(&mut self, name: Option<String>) {
        self.name = name;
    }

    pub fn set_online(&mut self, online: bool) {
        self.online = online;
    }

    pub fn set_banned(&mut self, banned: bool) {
        self.banned = banned;
    }

    pub fn set_whitelisted(&mut self, whitelisted: bool) {
        self.whitelisted = whitelisted;
    }

    pub fn set_first_played_ms(&mut self, ts_ms: u64) {
        self.first_played_ms = ts_ms;
    }

    pub fn set_last_seen_ms(&mut self, ts_ms: u64) {
        self.last_seen_ms = ts_ms;
    }
}

impl OfflinePlayer for MockOfflinePlayer {
    fn id(&self) -> PlayerId {
        self.id
    }

    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn is_online(&self) -> bool {
        self.online
    }

    fn is_op(&self) -> bool {
        self.op
    }

    fn set_op(&mut self, op: bool) {
        self.op = op;
    }

    fn is_banned(&self) -> bool {
        self.banned
    }

    fn is_whitelisted(&self) -> bool {
        self.whitelisted
    }

    fn first_played_ms(&self) -> u64 {
        self.first_played_ms
    }

    fn last_seen_ms(&self) -> u64 {
        self.last_seen_ms
    }
}

pub trait Player {
    fn id(&self) -> PlayerId;
    fn name(&self) -> &str;
    fn player_ref(&self) -> PlayerRef;
    fn location(&self) -> Location;
    fn teleport(&mut self, dest: Location) -> SdkResult<()>;
    fn game_mode(&self) -> GameMode;
    fn set_game_mode(&mut self, mode: GameMode);
    /// Current health, in half-hearts.
    ///
    /// `f64` matches [`LivingEntity::health`](crate::entity::LivingEntity::health)
    /// so one number type crosses the player/entity boundary. It is also the
    /// only lossless choice: max health is derived from attributes and damage
    /// amounts are already `f64`, so rounding to `f32` at the player edge would
    /// drop the fractional part of an attribute-modified bar.
    fn health(&self) -> f64;
    fn set_health(&mut self, health: f64) -> SdkResult<()>;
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

    /// Opens `inventory` and stores the live view.
    ///
    /// A title set on the inventory with [`Inventory::with_title`] wins; `title` is the fallback
    /// used when the inventory carries none. Refresh an open view through
    /// [`InventoryView::set_title`] instead of rebuilding it.
    fn open_inventory(&mut self, inventory: Inventory, title: Component) -> SdkResult<InventoryId>;
    fn close_inventory(&mut self);
    fn open_view(&self) -> Option<&InventoryView>;
    fn open_view_mut(&mut self) -> Option<&mut InventoryView>;
    fn ender_chest(&self) -> &Inventory;
    fn ender_chest_mut(&mut self) -> &mut Inventory;

    fn has_permission(&self, node: &str) -> bool;
    fn is_op(&self) -> bool;
    fn set_op(&mut self, op: bool);

    fn pdc(&self) -> &PersistentDataContainer;
    fn pdc_mut(&mut self) -> &mut PersistentDataContainer;
    fn potion_effects(&self) -> &[PotionEffect];
    fn add_potion_effect(&mut self, effect: PotionEffect);
    fn remove_potion_effect(&mut self, kind: &PotionEffectType);
    fn attribute(&self, attr: Attribute) -> Option<&AttributeInstance>;
    fn attribute_mut(&mut self, attr: Attribute) -> Option<&mut AttributeInstance>;

    fn velocity(&self) -> Vec3;
    fn set_velocity(&mut self, v: Vec3);
    fn is_sneaking(&self) -> bool;
    fn set_sneaking(&mut self, sneaking: bool);
    fn eye_location(&self) -> Location;
    fn is_vanished(&self) -> bool;
    fn set_vanished(&mut self, vanished: bool);
    fn ip_address(&self) -> Option<&str>;
    fn perform_command(&mut self, cmd: &str) -> SdkResult<bool>;
    fn send_action_bar(&mut self, msg: &Component);
    fn send_title(&mut self, title: &Title);

    /// Selected hotbar slot (0..=8).
    fn held_item_slot(&self) -> u8 {
        0
    }

    fn set_held_item_slot(&mut self, slot: u8) -> SdkResult<()> {
        if slot > 8 {
            return Err(SdkError::InvalidArgument(format!(
                "held item slot {slot} is outside 0..=8"
            )));
        }
        Ok(())
    }

    fn main_hand(&self) -> Option<&ItemStack> {
        self.inventory()
            .get(usize::from(self.held_item_slot()))
            .ok()
            .flatten()
    }

    fn set_main_hand(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        let slot = usize::from(self.held_item_slot());
        self.inventory_mut().set(slot, item)
    }

    fn off_hand(&self) -> Option<&ItemStack> {
        self.inventory().get(40).ok().flatten()
    }

    fn set_off_hand(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        self.inventory_mut().set(40, item)
    }

    fn helmet(&self) -> Option<&ItemStack> {
        self.inventory().get(39).ok().flatten()
    }

    fn set_helmet(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        self.inventory_mut().set(39, item)
    }

    fn chestplate(&self) -> Option<&ItemStack> {
        self.inventory().get(38).ok().flatten()
    }

    fn set_chestplate(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        self.inventory_mut().set(38, item)
    }

    fn leggings(&self) -> Option<&ItemStack> {
        self.inventory().get(37).ok().flatten()
    }

    fn set_leggings(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        self.inventory_mut().set(37, item)
    }

    fn boots(&self) -> Option<&ItemStack> {
        self.inventory().get(36).ok().flatten()
    }

    fn set_boots(&mut self, item: Option<ItemStack>) -> SdkResult<()> {
        self.inventory_mut().set(36, item)
    }

    /// Armour slots in feet, legs, chest, head order.
    fn armor_contents(&self) -> Vec<Option<ItemStack>> {
        (36..=39)
            .map(|slot| self.inventory().get(slot).ok().flatten().cloned())
            .collect()
    }

    fn set_armor_contents(&mut self, contents: Vec<Option<ItemStack>>) -> SdkResult<()> {
        if contents.len() != 4 {
            return Err(SdkError::InvalidArgument(format!(
                "armor contents must have 4 slots, got {}",
                contents.len()
            )));
        }
        for (offset, item) in contents.into_iter().enumerate() {
            self.inventory_mut().set(36 + offset, item)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct MockPlayer {
    id: PlayerId,
    name: String,
    location: Location,
    game_mode: GameMode,
    health: f64,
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
    held_item_slot: u8,
    tab_list_header: Option<Component>,
    tab_list_footer: Option<Component>,
    player_list_name: Option<Component>,
    ping_ms: u32,
    locale: String,
    sent_resource_packs: Vec<ResourcePackRequest>,
    open_view: Option<InventoryView>,
    next_inventory_id: u64,
    ender_chest: Inventory,
    op: bool,
    permissions: BTreeMap<String, bool>,
    pdc: PersistentDataContainer,
    potion_effects: Vec<PotionEffect>,
    attributes: HashMap<Attribute, AttributeInstance>,
    velocity: Vec3,
    sneaking: bool,
    vanished: bool,
    ip_address: Option<String>,
    performed_commands: Vec<String>,
    sent_action_bars: Vec<Component>,
    sent_titles: Vec<Title>,
}

fn default_player_attributes() -> HashMap<Attribute, AttributeInstance> {
    let all = [
        Attribute::MaxHealth,
        Attribute::FollowRange,
        Attribute::KnockbackResistance,
        Attribute::MovementSpeed,
        Attribute::FlyingSpeed,
        Attribute::AttackDamage,
        Attribute::AttackKnockback,
        Attribute::AttackSpeed,
        Attribute::Armor,
        Attribute::ArmorToughness,
        Attribute::Luck,
        Attribute::Scale,
        Attribute::StepHeight,
        Attribute::Gravity,
    ];
    all.into_iter()
        .map(|attr| (attr, AttributeInstance::new(attr)))
        .collect()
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
            held_item_slot: 0,
            tab_list_header: None,
            tab_list_footer: None,
            player_list_name: None,
            ping_ms: 0,
            locale: "en_us".to_owned(),
            sent_resource_packs: Vec::new(),
            open_view: None,
            next_inventory_id: 0,
            ender_chest: Inventory::new(InventoryKind::EnderChest),
            op: false,
            permissions: BTreeMap::new(),
            pdc: PersistentDataContainer::new(),
            potion_effects: Vec::new(),
            attributes: default_player_attributes(),
            velocity: Vec3::default(),
            sneaking: false,
            vanished: false,
            ip_address: None,
            performed_commands: Vec::new(),
            sent_action_bars: Vec::new(),
            sent_titles: Vec::new(),
        }
    }

    pub fn sent_components(&self) -> &[Component] {
        &self.sent_components
    }

    // Inherent accessors keep `Player` and `OfflinePlayer` trait methods unambiguous on `MockPlayer`.
    pub fn id(&self) -> PlayerId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_online(&self) -> bool {
        self.online
    }

    pub fn is_op(&self) -> bool {
        self.op
    }

    pub fn set_op(&mut self, op: bool) {
        self.op = op;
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

    pub fn set_permission(&mut self, node: impl Into<String>, value: bool) {
        self.permissions.insert(node.into(), value);
    }

    pub fn clear_permission(&mut self, node: &str) {
        self.permissions.remove(node);
    }

    pub fn set_ip_address(&mut self, ip: Option<String>) {
        self.ip_address = ip;
    }

    pub fn performed_commands(&self) -> &[String] {
        &self.performed_commands
    }

    pub fn sent_action_bars(&self) -> &[Component] {
        &self.sent_action_bars
    }

    pub fn sent_titles(&self) -> &[Title] {
        &self.sent_titles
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

    fn health(&self) -> f64 {
        self.health
    }

    fn set_health(&mut self, health: f64) -> SdkResult<()> {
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

    fn open_inventory(&mut self, inventory: Inventory, title: Component) -> SdkResult<InventoryId> {
        if !self.online {
            return Err(SdkError::InvalidArgument(
                "cannot open inventory for an offline player".to_owned(),
            ));
        }
        // The inventory's own title is the specific one; the argument is the fallback.
        let title = inventory.title().cloned().unwrap_or(title);
        let (id, top) = if inventory.id() == InventoryId(0) {
            self.next_inventory_id = self.next_inventory_id.saturating_add(1);
            let assigned = InventoryId::new(self.next_inventory_id);
            (assigned, inventory.with_id(assigned))
        } else {
            (inventory.id(), inventory)
        };
        self.open_view = Some(InventoryView {
            viewer: self.id,
            top,
            bottom_kind: InventoryKind::Player,
            title,
        });
        Ok(id)
    }

    fn close_inventory(&mut self) {
        self.open_view = None;
    }

    fn open_view(&self) -> Option<&InventoryView> {
        self.open_view.as_ref()
    }

    fn open_view_mut(&mut self) -> Option<&mut InventoryView> {
        self.open_view.as_mut()
    }

    fn ender_chest(&self) -> &Inventory {
        &self.ender_chest
    }

    fn ender_chest_mut(&mut self) -> &mut Inventory {
        &mut self.ender_chest
    }

    fn has_permission(&self, node: &str) -> bool {
        self.permissions.get(node).copied().unwrap_or(self.op)
    }

    fn is_op(&self) -> bool {
        self.op
    }

    fn set_op(&mut self, op: bool) {
        self.op = op;
    }

    fn pdc(&self) -> &PersistentDataContainer {
        &self.pdc
    }

    fn pdc_mut(&mut self) -> &mut PersistentDataContainer {
        &mut self.pdc
    }

    fn potion_effects(&self) -> &[PotionEffect] {
        &self.potion_effects
    }

    fn add_potion_effect(&mut self, effect: PotionEffect) {
        if let Some(existing) = self
            .potion_effects
            .iter_mut()
            .find(|e| e.effect_type() == effect.effect_type())
        {
            *existing = effect;
        } else {
            self.potion_effects.push(effect);
        }
    }

    fn remove_potion_effect(&mut self, kind: &PotionEffectType) {
        self.potion_effects.retain(|e| e.effect_type() != kind);
    }

    fn attribute(&self, attr: Attribute) -> Option<&AttributeInstance> {
        self.attributes.get(&attr)
    }

    fn attribute_mut(&mut self, attr: Attribute) -> Option<&mut AttributeInstance> {
        self.attributes.get_mut(&attr)
    }

    fn velocity(&self) -> Vec3 {
        self.velocity
    }

    fn set_velocity(&mut self, v: Vec3) {
        self.velocity = v;
    }

    fn is_sneaking(&self) -> bool {
        self.sneaking
    }

    fn set_sneaking(&mut self, sneaking: bool) {
        self.sneaking = sneaking;
    }

    fn eye_location(&self) -> Location {
        let mut loc = self.location.clone();
        loc.y += if self.sneaking { 1.27 } else { 1.62 };
        loc
    }

    fn is_vanished(&self) -> bool {
        self.vanished
    }

    fn set_vanished(&mut self, vanished: bool) {
        self.vanished = vanished;
    }

    fn ip_address(&self) -> Option<&str> {
        self.ip_address.as_deref()
    }

    fn perform_command(&mut self, cmd: &str) -> SdkResult<bool> {
        if !self.online {
            return Err(SdkError::InvalidArgument(
                "cannot perform command for an offline player".to_owned(),
            ));
        }
        if cmd.trim().is_empty() {
            return Err(SdkError::InvalidArgument(
                "command must not be empty".to_owned(),
            ));
        }
        self.performed_commands.push(cmd.to_owned());
        Ok(true)
    }

    fn send_action_bar(&mut self, msg: &Component) {
        self.sent_action_bars.push(msg.clone());
    }

    fn send_title(&mut self, title: &Title) {
        self.sent_titles.push(title.clone());
    }

    fn held_item_slot(&self) -> u8 {
        self.held_item_slot
    }

    fn set_held_item_slot(&mut self, slot: u8) -> SdkResult<()> {
        if slot > 8 {
            return Err(SdkError::InvalidArgument(format!(
                "held item slot {slot} is outside 0..=8"
            )));
        }
        self.held_item_slot = slot;
        Ok(())
    }
}

impl OfflinePlayer for MockPlayer {
    fn id(&self) -> PlayerId {
        self.id
    }

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }

    fn is_online(&self) -> bool {
        self.online
    }

    fn is_op(&self) -> bool {
        self.op
    }

    fn set_op(&mut self, op: bool) {
        self.op = op;
    }

    fn is_banned(&self) -> bool {
        false
    }

    fn is_whitelisted(&self) -> bool {
        false
    }

    fn first_played_ms(&self) -> u64 {
        0
    }

    fn last_seen_ms(&self) -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::WorldId;
    use crate::item::{ItemStack, MaterialId};
    use crate::pdc::{NamespacedKey, PdcValue};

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

        let dest = Location::at(world.clone(), 10.0, 70.0, -5.0);
        player.teleport(dest.clone())?;
        assert_eq!(player.location(), dest);

        player.set_game_mode(GameMode::Creative);
        assert_eq!(player.game_mode(), GameMode::Creative);

        player.set_health(15.5)?;
        assert_eq!(player.health(), 15.5);
        assert!(player.set_health(-1.0).is_err());
        assert!(player.set_health(f64::NAN).is_err());

        player.set_food_level(25);
        assert_eq!(player.food_level(), 20);

        let stone = ItemStack::new(MaterialId::minecraft("stone")?, 16)?;
        player.inventory_mut().set(0, Some(stone.clone()))?;
        assert_eq!(player.inventory().get(0)?, Some(&stone));

        let greeting = Component::text("Welcome!");
        player.send_component(&greeting);
        assert_eq!(player.sent_components(), &[greeting]);

        let reason = Component::text("Goodbye");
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
    fn player_health_is_f64_and_keeps_sub_f32_precision() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(23),
            "Precise",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        let value = 20.0_f64 + 1.0 / 3.0;
        assert_ne!(f64::from(value as f32), value);
        player.set_health(value)?;
        assert_eq!(player.health(), value);

        // The trait reads the same f64 as the inherent player view: one type
        // across `Player` and `LivingEntity`.
        assert_eq!(player.health(), value);
        Ok(())
    }

    #[test]
    fn open_inventory_title_precedence_and_refresh() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(24),
            "Titler",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        let titled = Inventory::new(InventoryKind::Chest(1)).with_title(Component::text("Own"));
        player.open_inventory(titled, Component::text("Fallback"))?;
        let view = player
            .open_view()
            .ok_or_else(|| SdkError::InvalidArgument("expected open view".to_owned()))?;
        assert_eq!(view.title, Component::text("Own"));

        if let Some(view) = player.open_view_mut() {
            view.set_title(Component::text("Refreshed"));
        }
        assert_eq!(
            player.open_view().map(|view| view.title.clone()),
            Some(Component::text("Refreshed"))
        );

        let untitled = Inventory::new(InventoryKind::Chest(1));
        player.open_inventory(untitled, Component::text("Fallback"))?;
        assert_eq!(
            player.open_view().map(|view| view.title.clone()),
            Some(Component::text("Fallback"))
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

    #[test]
    fn mock_offline_player_lifecycle() {
        let id = PlayerId::new(77);
        let mut offline = MockOfflinePlayer::new(id, Some("Alex".to_owned()));

        assert_eq!(offline.id(), id);
        assert_eq!(offline.name(), Some("Alex"));
        assert!(!offline.is_online());
        assert!(!offline.is_op());
        assert!(!offline.is_banned());
        assert!(!offline.is_whitelisted());
        assert_eq!(offline.first_played_ms(), 0);
        assert_eq!(offline.last_seen_ms(), 0);

        offline.set_online(true);
        offline.set_op(true);
        offline.set_banned(true);
        offline.set_whitelisted(true);
        offline.set_first_played_ms(1_700_000_000_000);
        offline.set_last_seen_ms(1_700_000_500_000);
        offline.set_name(None);

        assert_eq!(offline.name(), None);
        assert!(offline.is_online());
        assert!(offline.is_op());
        assert!(offline.is_banned());
        assert!(offline.is_whitelisted());
        assert_eq!(offline.first_played_ms(), 1_700_000_000_000);
        assert_eq!(offline.last_seen_ms(), 1_700_000_500_000);
    }

    #[test]
    fn mock_player_gui_and_ender_chest() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(20),
            "Builder",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        assert!(player.open_view().is_none());
        let chest = Inventory::new(InventoryKind::Chest(3));
        let title = Component::text("Shop");
        let inv_id = player.open_inventory(chest, title.clone())?;
        assert_ne!(inv_id, InventoryId(0));

        let view = player
            .open_view()
            .ok_or_else(|| SdkError::InvalidArgument("expected open view".to_owned()))?;
        assert_eq!(view.viewer, PlayerId::new(20));
        assert_eq!(view.title, title);
        assert_eq!(view.top.id(), inv_id);

        if let Some(view_mut) = player.open_view_mut() {
            view_mut.title = Component::text("Updated Shop");
        }
        assert_eq!(
            player.open_view().map(|v| &v.title),
            Some(&Component::text("Updated Shop"))
        );

        player.close_inventory();
        assert!(player.open_view().is_none());

        let diamond = ItemStack::new(MaterialId::minecraft("diamond")?, 4)?;
        player.ender_chest_mut().set(0, Some(diamond.clone()))?;
        assert_eq!(player.ender_chest().get(0)?, Some(&diamond));
        assert_eq!(player.ender_chest().kind(), InventoryKind::EnderChest);

        player.kick(&Component::text("bye"));
        assert!(
            player
                .open_inventory(Inventory::new(InventoryKind::Hopper), Component::text("x"))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn mock_player_permissions_pdc_potions_and_attributes() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(21),
            "Mage",
            Location::at(world, 0.0, 64.0, 0.0),
        );

        assert!(!player.is_op());
        assert!(!player.has_permission("sunrise.fly"));
        player.set_permission("sunrise.fly", true);
        assert!(player.has_permission("sunrise.fly"));
        player.set_op(true);
        assert!(player.is_op());
        assert!(player.has_permission("sunrise.anything"));
        player.set_permission("sunrise.blocked", false);
        assert!(!player.has_permission("sunrise.blocked"));
        player.clear_permission("sunrise.blocked");
        assert!(player.has_permission("sunrise.blocked"));

        let key = NamespacedKey::new("sunrise", "mana")?;
        player.pdc_mut().set(key.clone(), PdcValue::Int(100));
        assert_eq!(player.pdc().get(&key), Some(&PdcValue::Int(100)));

        let speed1 = PotionEffect::new(PotionEffectType::speed(), 200, 0, false, true, true)?;
        let speed2 = PotionEffect::new(PotionEffectType::speed(), 400, 1, false, true, true)?;
        let regen = PotionEffect::new(PotionEffectType::regeneration(), 100, 0, false, true, true)?;
        player.add_potion_effect(speed1);
        player.add_potion_effect(regen.clone());
        assert_eq!(player.potion_effects().len(), 2);
        player.add_potion_effect(speed2.clone());
        assert_eq!(player.potion_effects().len(), 2);
        assert_eq!(player.potion_effects()[0], speed2);
        player.remove_potion_effect(&PotionEffectType::speed());
        assert_eq!(player.potion_effects(), &[regen]);

        let max_hp = player
            .attribute(Attribute::MaxHealth)
            .ok_or_else(|| SdkError::InvalidArgument("missing MaxHealth".to_owned()))?;
        assert_eq!(
            max_hp.base_value(),
            Attribute::MaxHealth.default_base_value()
        );
        if let Some(inst) = player.attribute_mut(Attribute::MaxHealth) {
            inst.set_base_value(40.0)?;
        }
        assert_eq!(
            player
                .attribute(Attribute::MaxHealth)
                .map(|a| a.base_value()),
            Some(40.0)
        );
        Ok(())
    }

    #[test]
    fn mock_player_physics_vanish_commands_and_feedback() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let mut player = MockPlayer::new(
            PlayerId::new(22),
            "Scout",
            Location::at(world, 10.0, 64.0, -4.0),
        );

        assert_eq!(player.velocity(), Vec3::default());
        let vel = Vec3::new(0.5, 0.42, -0.25);
        player.set_velocity(vel);
        assert_eq!(player.velocity(), vel);

        assert!(!player.is_sneaking());
        assert!((player.eye_location().y - 65.62).abs() < 1e-9);
        player.set_sneaking(true);
        assert!(player.is_sneaking());
        assert!((player.eye_location().y - 65.27).abs() < 1e-9);

        assert!(!player.is_vanished());
        player.set_vanished(true);
        assert!(player.is_vanished());

        assert_eq!(player.ip_address(), None);
        player.set_ip_address(Some("127.0.0.1".to_owned()));
        assert_eq!(player.ip_address(), Some("127.0.0.1"));

        assert!(player.perform_command("spawn")?);
        assert_eq!(player.performed_commands(), &["spawn".to_owned()]);
        assert!(player.perform_command("   ").is_err());

        let bar = Component::text("HP: 20/20");
        player.send_action_bar(&bar);
        assert_eq!(player.sent_action_bars(), &[bar]);

        let title = Title::new(
            Component::text("Victory"),
            Component::text("Well played"),
            10,
            60,
            10,
        );
        player.send_title(&title);
        assert_eq!(player.sent_titles(), &[title]);

        player.kick(&Component::text("offline"));
        assert!(player.perform_command("help").is_err());
        Ok(())
    }
}
