//! Owner-bound enchantment capability.

use std::collections::{BTreeMap, BTreeSet};

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::item::{ItemStack, MaterialId};
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;

pub use crate::capabilities::EnchantmentOwner;

pub const MAX_ENCHANTMENTS_PER_PLUGIN: usize = 256;
pub const MAX_ENCHANTMENTS_GLOBAL: usize = 4096;
pub const MAX_CUSTOM_ENCHANTMENTS_PER_PLUGIN: usize = 128;
pub const MAX_CUSTOM_ENCHANTMENTS_GLOBAL: usize = 512;
pub const MAX_ENCHANTMENT_LEVEL: u16 = 255;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EnchantmentHandle(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct EnchantmentRequest {
    pub player: PlayerId,
    pub item: ItemStack,
    pub enchantment: NamespacedKey,
    pub level: u16,
}

impl EnchantmentRequest {
    pub fn new(player: PlayerId, item: ItemStack, enchantment: NamespacedKey, level: u16) -> Self {
        Self {
            player,
            item,
            enchantment,
            level,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEnchantmentSpec {
    key: NamespacedKey,
    max_level: u16,
    applicable_items: BTreeSet<MaterialId>,
}

impl CustomEnchantmentSpec {
    pub fn new(key: NamespacedKey, max_level: u16) -> SdkResult<Self> {
        validate_level_bound(max_level)?;
        Ok(Self {
            key,
            max_level,
            applicable_items: BTreeSet::new(),
        })
    }

    pub fn with_applicable_item(mut self, material: MaterialId) -> Self {
        self.applicable_items.insert(material);
        self
    }

    pub fn with_applicable_items(
        mut self,
        materials: impl IntoIterator<Item = MaterialId>,
    ) -> Self {
        self.applicable_items.extend(materials);
        self
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.key
    }

    pub fn max_level(&self) -> u16 {
        self.max_level
    }

    pub fn applicable_items(&self) -> &BTreeSet<MaterialId> {
        &self.applicable_items
    }

    /// An empty applicability set allows every non-empty item stack.
    pub fn allows(&self, material: &MaterialId) -> bool {
        self.applicable_items.is_empty() || self.applicable_items.contains(material)
    }
}

/// Host-owned enchantment application and teardown surface.
pub trait EnchantmentHost {
    fn apply_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        request: EnchantmentRequest,
    ) -> SdkResult<EnchantmentHandle>;

    fn remove_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        handle: EnchantmentHandle,
    ) -> SdkResult<bool>;

    fn enchanted_item(
        &self,
        owner: &EnchantmentOwner,
        handle: EnchantmentHandle,
    ) -> Option<ItemStack>;

    fn enchantment_count(&self, owner: &EnchantmentOwner) -> usize;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

struct EnchantmentRecord {
    plugin: String,
    item: ItemStack,
}

struct CustomEnchantmentRecord {
    plugin: String,
    spec: CustomEnchantmentSpec,
}

pub struct EnchantmentEngine {
    records: BTreeMap<EnchantmentHandle, EnchantmentRecord>,
    custom: BTreeMap<NamespacedKey, CustomEnchantmentRecord>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
    max_per_plugin: usize,
    max_global: usize,
    max_custom_per_plugin: usize,
    max_custom_global: usize,
}

impl Default for EnchantmentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EnchantmentEngine {
    pub fn new() -> Self {
        Self::with_quota_limits(
            MAX_ENCHANTMENTS_PER_PLUGIN,
            MAX_ENCHANTMENTS_GLOBAL,
            MAX_CUSTOM_ENCHANTMENTS_PER_PLUGIN,
            MAX_CUSTOM_ENCHANTMENTS_GLOBAL,
        )
    }

    pub fn with_limits(max_per_plugin: usize, max_global: usize) -> Self {
        Self::with_quota_limits(
            max_per_plugin,
            max_global,
            MAX_CUSTOM_ENCHANTMENTS_PER_PLUGIN,
            MAX_CUSTOM_ENCHANTMENTS_GLOBAL,
        )
    }

    pub fn with_quota_limits(
        max_per_plugin: usize,
        max_global: usize,
        max_custom_per_plugin: usize,
        max_custom_global: usize,
    ) -> Self {
        Self {
            records: BTreeMap::new(),
            custom: BTreeMap::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
            max_per_plugin,
            max_global,
            max_custom_per_plugin,
            max_custom_global,
        }
    }

    pub fn register_custom_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        spec: CustomEnchantmentSpec,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        validate_level_bound(spec.max_level)?;
        let plugin = owner.plugin_name();
        if let Some(existing) = self.custom.get(&spec.key) {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment {} is already registered by plugin {}",
                spec.key, existing.plugin
            )));
        }
        let owned = self
            .custom
            .values()
            .filter(|record| record.plugin == plugin)
            .count();
        if owned >= self.max_custom_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "custom enchantment quota reached for plugin {plugin}: {owned}/{}",
                self.max_custom_per_plugin
            )));
        }
        let total = self.custom.len();
        if total >= self.max_custom_global {
            return Err(SdkError::InvalidArgument(format!(
                "global custom enchantment quota reached: {total}/{}",
                self.max_custom_global
            )));
        }
        let key = spec.key.clone();
        self.custom.insert(
            key,
            CustomEnchantmentRecord {
                plugin: plugin.to_owned(),
                spec,
            },
        );
        Ok(())
    }

    pub fn unregister_custom_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        key: &NamespacedKey,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        let Some(record) = self.custom.get(key) else {
            return Ok(false);
        };
        if record.plugin != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: "enchantment.register".to_owned(),
            });
        }
        self.custom.remove(key);
        Ok(true)
    }

    pub fn custom_enchantment(&self, key: &NamespacedKey) -> Option<&CustomEnchantmentSpec> {
        self.custom.get(key).map(|record| &record.spec)
    }

    pub fn custom_enchantment_count(&self, owner: &EnchantmentOwner) -> usize {
        if self.is_revoked(owner) {
            return 0;
        }
        self.custom
            .values()
            .filter(|record| record.plugin == owner.plugin_name())
            .count()
    }

    #[doc(hidden)]
    #[deprecated(
        since = "8.1.1",
        note = "host-internal teardown; use EnchantmentHost::cleanup_plugin"
    )]
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before_records = self.records.len();
        self.records.retain(|_, record| record.plugin != plugin);
        let before_custom = self.custom.len();
        self.custom.retain(|_, record| record.plugin != plugin);
        // Teardown removes both live applications and plugin-owned custom definitions.
        (before_records - self.records.len()) + (before_custom - self.custom.len())
    }

    fn is_revoked(&self, owner: &EnchantmentOwner) -> bool {
        self.revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
    }

    fn ensure_owner(&self, owner: &EnchantmentOwner) -> SdkResult<()> {
        if self.is_revoked(owner) {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn plugin_count(&self, plugin: &str) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin == plugin)
            .count()
    }

    fn validate_request(
        &self,
        owner: &EnchantmentOwner,
        request: &EnchantmentRequest,
    ) -> SdkResult<()> {
        if self
            .custom
            .get(&request.enchantment)
            .is_some_and(|record| record.plugin != owner.plugin_name())
        {
            return Err(SdkError::PermissionDenied {
                node: "enchantment.apply".to_owned(),
            });
        }
        if request.item.is_empty() {
            return Err(SdkError::InvalidArgument(
                "cannot enchant an empty item stack".to_owned(),
            ));
        }
        if request.level == 0 || request.level > MAX_ENCHANTMENT_LEVEL {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment level {} out of bounds (1..={MAX_ENCHANTMENT_LEVEL})",
                request.level
            )));
        }
        if let Some(record) = self.custom.get(&request.enchantment) {
            if request.level > record.spec.max_level {
                return Err(SdkError::InvalidArgument(format!(
                    "enchantment {} level {} exceeds max level {}",
                    request.enchantment, request.level, record.spec.max_level
                )));
            }
            if !record.spec.allows(&request.item.material) {
                return Err(SdkError::InvalidArgument(format!(
                    "enchantment {} cannot be applied to {}",
                    request.enchantment, request.item.material
                )));
            }
            return Ok(());
        }
        if request.enchantment.namespace() != "minecraft" {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment {} is not registered",
                request.enchantment
            )));
        }
        let Some(max_level) = vanilla_max_level(&request.enchantment) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown enchantment {}",
                request.enchantment
            )));
        };
        if request.level > max_level {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment {} level {} exceeds max level {max_level}",
                request.enchantment, request.level
            )));
        }
        if !vanilla_applies(&request.enchantment, &request.item.material) {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment {} cannot be applied to {}",
                request.enchantment, request.item.material
            )));
        }
        Ok(())
    }
}

impl EnchantmentHost for EnchantmentEngine {
    fn apply_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        request: EnchantmentRequest,
    ) -> SdkResult<EnchantmentHandle> {
        self.ensure_owner(owner)?;
        self.validate_request(owner, &request)?;
        let plugin = owner.plugin_name();
        let owned = self.plugin_count(plugin);
        if owned >= self.max_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "enchantment quota reached for plugin {plugin}: {owned}/{}",
                self.max_per_plugin
            )));
        }
        let total = self.records.len();
        if total >= self.max_global {
            return Err(SdkError::InvalidArgument(format!(
                "global enchantment quota reached: {total}/{}",
                self.max_global
            )));
        }
        let raw = self.next_handle;
        self.next_handle = raw
            .checked_add(1)
            .ok_or_else(|| SdkError::PluginError("enchantment handle exhausted".to_owned()))?;
        let handle = EnchantmentHandle(raw);
        let item = request
            .item
            .with_enchantment(request.enchantment, request.level);
        self.records.insert(
            handle,
            EnchantmentRecord {
                plugin: plugin.to_owned(),
                item,
            },
        );
        Ok(handle)
    }

    fn remove_enchantment(
        &mut self,
        owner: &EnchantmentOwner,
        handle: EnchantmentHandle,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        if let Some(record) = self.records.get(&handle) {
            if record.plugin != owner.plugin_name() {
                return Err(SdkError::PermissionDenied {
                    node: "enchantment.handle".to_owned(),
                });
            }
            self.records.remove(&handle);
            return Ok(true);
        }
        Ok(false)
    }

    fn enchanted_item(
        &self,
        owner: &EnchantmentOwner,
        handle: EnchantmentHandle,
    ) -> Option<ItemStack> {
        if self.is_revoked(owner) {
            return None;
        }
        self.records
            .get(&handle)
            .filter(|record| record.plugin == owner.plugin_name())
            .map(|record| record.item.clone())
    }

    fn enchantment_count(&self, owner: &EnchantmentOwner) -> usize {
        if self.is_revoked(owner) {
            return 0;
        }
        self.plugin_count(owner.plugin_name())
    }

    #[allow(deprecated)]
    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }
}

fn validate_level_bound(max_level: u16) -> SdkResult<()> {
    if max_level == 0 || max_level > MAX_ENCHANTMENT_LEVEL {
        return Err(SdkError::InvalidArgument(format!(
            "enchantment max level {max_level} out of bounds (1..={MAX_ENCHANTMENT_LEVEL})"
        )));
    }
    Ok(())
}

fn vanilla_max_level(key: &NamespacedKey) -> Option<u16> {
    if key.namespace() != "minecraft" {
        return None;
    }
    Some(match key.key() {
        "protection"
        | "fire_protection"
        | "feather_falling"
        | "projectile_protection"
        | "blast_protection"
        | "piercing"
        | "breach" => 4,
        "respiration" | "thorns" | "looting" | "unbreaking" | "fortune" | "swift_sneak"
        | "depth_strider" | "lure" | "loyalty" | "riptide" | "quick_charge" | "soul_speed"
        | "wind_burst" | "sweeping_edge" => 3,
        "sharpness" | "smite" | "efficiency" | "power" | "impaling" | "density" => 5,
        "knockback" | "fire_aspect" | "punch" => 2,
        "aqua_affinity" | "silk_touch" | "flame" | "infinity" | "mending" | "vanishing_curse"
        | "channeling" | "multishot" => 1,
        _ => return None,
    })
}

fn vanilla_applies(key: &NamespacedKey, material: &MaterialId) -> bool {
    if material.key().namespace() != "minecraft" {
        return false;
    }
    let item = material.key().key();
    let sword = item.ends_with("_sword");
    let axe = item.ends_with("_axe");
    let tool = item.ends_with("_pickaxe")
        || item.ends_with("_shovel")
        || axe
        || item.ends_with("_hoe")
        || item == "shears"
        || item == "flint_and_steel"
        || item == "brush";
    let weapon = sword || axe || item == "trident" || item == "mace";
    let bow = item == "bow" || item == "crossbow";
    let armor = item.ends_with("_helmet")
        || item.ends_with("_chestplate")
        || item.ends_with("_leggings")
        || item.ends_with("_boots")
        || item == "elytra";
    let durable = armor
        || tool
        || weapon
        || bow
        || item == "shield"
        || item == "fishing_rod"
        || item == "flint_and_steel"
        || item == "brush";
    match key.key() {
        "sharpness" | "smite" | "knockback" | "fire_aspect" | "looting" => weapon,
        "power" | "punch" | "flame" | "infinity" => bow,
        "protection" | "fire_protection" | "feather_falling" | "respiration" | "aqua_affinity"
        | "thorns" | "swift_sneak" => armor,
        "efficiency" | "silk_touch" | "fortune" => tool,
        "unbreaking" | "mending" | "vanishing_curse" => durable,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;

    #[test]
    fn apply_remove_and_cleanup_are_owner_bound() -> SdkResult<()> {
        let owner = EnchantmentOwner::new("forge");
        let intruder = EnchantmentOwner::new("rogue");
        let player = PlayerId(1);
        let item = ItemStack::new(crate::item::MaterialId::minecraft("diamond_sword")?, 1)?;
        let key = NamespacedKey::minecraft("sharpness")?;
        let mut engine = EnchantmentEngine::new();
        let handle =
            engine.apply_enchantment(&owner, EnchantmentRequest::new(player, item, key, 5))?;
        assert_eq!(engine.enchantment_count(&owner), 1);
        assert!(matches!(
            engine.remove_enchantment(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(engine.enchanted_item(&owner, handle).is_some());
        assert!(engine.remove_enchantment(&owner, handle)?);
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "forge"), 0);
        Ok(())
    }

    #[test]
    fn custom_enchantment_application_rejects_foreign_owner() -> SdkResult<()> {
        let owner_a = EnchantmentOwner::new("owner-a");
        let owner_b = EnchantmentOwner::new("owner-b");
        let key = NamespacedKey::new("owner-a", "soulfire")?;
        let spec = CustomEnchantmentSpec::new(key.clone(), 3)?
            .with_applicable_item(MaterialId::DIAMOND_SWORD);
        let mut engine = EnchantmentEngine::new();
        engine.register_custom_enchantment(&owner_a, spec)?;
        let sword = ItemStack::new(MaterialId::DIAMOND_SWORD, 1)?;
        let result = engine.apply_enchantment(
            &owner_b,
            EnchantmentRequest::new(PlayerId(1), sword, key, 1),
        );
        assert!(matches!(result, Err(SdkError::PermissionDenied { .. })));
        assert_eq!(engine.enchantment_count(&owner_b), 0);
        Ok(())
    }

    #[test]
    fn custom_registration_level_bounds_and_applicability_are_enforced() -> SdkResult<()> {
        let owner = EnchantmentOwner::new("custom-forge");
        let intruder = EnchantmentOwner::new("custom-rogue");
        let key = NamespacedKey::new("custom-forge", "soulfire")?;
        let spec = CustomEnchantmentSpec::new(key.clone(), 3)?
            .with_applicable_item(MaterialId::DIAMOND_SWORD);
        let mut engine = EnchantmentEngine::new();
        engine.register_custom_enchantment(&owner, spec.clone())?;
        assert_eq!(engine.custom_enchantment_count(&owner), 1);
        assert!(engine.custom_enchantment(&key).is_some());
        assert!(matches!(
            engine.register_custom_enchantment(&owner, spec.clone()),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.register_custom_enchantment(&intruder, spec),
            Err(SdkError::InvalidArgument(_))
        ));
        let sword = ItemStack::new(MaterialId::DIAMOND_SWORD, 1)?;
        let chest = ItemStack::new(MaterialId::DIAMOND_CHESTPLATE, 1)?;
        let handle = engine.apply_enchantment(
            &owner,
            EnchantmentRequest::new(PlayerId(1), sword.clone(), key.clone(), 3),
        )?;
        assert!(handle.0 == 0);
        assert!(matches!(
            engine.apply_enchantment(
                &owner,
                EnchantmentRequest::new(PlayerId(1), sword.clone(), key.clone(), 4),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.apply_enchantment(
                &owner,
                EnchantmentRequest::new(PlayerId(1), chest, key.clone(), 1),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.unregister_custom_enchantment(&intruder, &key),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(engine.unregister_custom_enchantment(&owner, &key)?);
        assert!(engine.custom_enchantment(&key).is_none());
        assert!(matches!(
            engine.apply_enchantment(&owner, EnchantmentRequest::new(PlayerId(1), sword, key, 1),),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn vanilla_level_bounds_and_quotas_are_enforced() -> SdkResult<()> {
        let owner_a = EnchantmentOwner::new("quota-a");
        let owner_b = EnchantmentOwner::new("quota-b");
        let owner_c = EnchantmentOwner::new("quota-c");
        let sword = ItemStack::new(MaterialId::DIAMOND_SWORD, 1)?;
        let sharpness = NamespacedKey::minecraft("sharpness")?;
        let mut engine = EnchantmentEngine::with_quota_limits(1, 2, 1, 2);
        assert!(matches!(
            engine.apply_enchantment(
                &owner_a,
                EnchantmentRequest::new(PlayerId(1), sword.clone(), sharpness.clone(), 0),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.apply_enchantment(
                &owner_a,
                EnchantmentRequest::new(PlayerId(1), sword.clone(), sharpness.clone(), 6),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.apply_enchantment(
                &owner_a,
                EnchantmentRequest::new(
                    PlayerId(1),
                    ItemStack::new(MaterialId::STONE, 1)?,
                    sharpness.clone(),
                    1,
                ),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.apply_enchantment(
            &owner_a,
            EnchantmentRequest::new(PlayerId(1), sword.clone(), sharpness.clone(), 5),
        )?;
        assert!(matches!(
            engine.apply_enchantment(
                &owner_a,
                EnchantmentRequest::new(PlayerId(1), sword.clone(), sharpness.clone(), 5),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.apply_enchantment(
            &owner_b,
            EnchantmentRequest::new(PlayerId(2), sword.clone(), sharpness.clone(), 5),
        )?;
        assert!(matches!(
            engine.apply_enchantment(
                &owner_c,
                EnchantmentRequest::new(PlayerId(3), sword, sharpness, 5),
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        let key_a = NamespacedKey::new("quota-a", "one")?;
        let key_b = NamespacedKey::new("quota-a", "two")?;
        let key_c = NamespacedKey::new("quota-b", "three")?;
        let key_d = NamespacedKey::new("quota-c", "four")?;
        engine.register_custom_enchantment(&owner_a, CustomEnchantmentSpec::new(key_a, 1)?)?;
        assert!(matches!(
            engine.register_custom_enchantment(&owner_a, CustomEnchantmentSpec::new(key_b, 1)?,),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.register_custom_enchantment(&owner_b, CustomEnchantmentSpec::new(key_c, 1)?)?;
        assert!(matches!(
            engine.register_custom_enchantment(&owner_c, CustomEnchantmentSpec::new(key_d, 1)?,),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn cleanup_revokes_stale_owner_and_drops_custom_registrations() -> SdkResult<()> {
        let owner = EnchantmentOwner::new("revoker");
        let key = NamespacedKey::new("revoker", "soulfire")?;
        let sword = ItemStack::new(MaterialId::DIAMOND_SWORD, 1)?;
        let mut engine = EnchantmentEngine::new();
        engine.register_custom_enchantment(
            &owner,
            CustomEnchantmentSpec::new(key.clone(), 2)?
                .with_applicable_item(MaterialId::DIAMOND_SWORD),
        )?;
        let handle = engine.apply_enchantment(
            &owner,
            EnchantmentRequest::new(PlayerId(1), sword.clone(), key.clone(), 2),
        )?;
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "revoker"),
            2
        );
        assert_eq!(engine.enchantment_count(&owner), 0);
        assert_eq!(engine.custom_enchantment_count(&owner), 0);
        assert!(engine.custom_enchantment(&key).is_none());
        assert!(engine.enchanted_item(&owner, handle).is_none());
        assert!(matches!(
            engine.apply_enchantment(
                &owner,
                EnchantmentRequest::new(PlayerId(1), sword, key.clone(), 1),
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = EnchantmentOwner::new("revoker");
        engine.register_custom_enchantment(&fresh, CustomEnchantmentSpec::new(key.clone(), 2)?)?;
        assert!(engine.custom_enchantment(&key).is_some());
        Ok(())
    }
}
