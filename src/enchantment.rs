//! Owner-bound enchantment capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;

pub use crate::capabilities::EnchantmentOwner;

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

pub struct EnchantmentEngine {
    records: BTreeMap<EnchantmentHandle, EnchantmentRecord>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for EnchantmentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EnchantmentEngine {
    pub fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.records.len();
        self.records.retain(|_, record| record.plugin != plugin);
        before - self.records.len()
    }

    fn ensure_owner(&self, owner: &EnchantmentOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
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
        let item = request
            .item
            .with_enchantment(request.enchantment, request.level);
        let handle = EnchantmentHandle(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.records.insert(
            handle,
            EnchantmentRecord {
                plugin: owner.plugin_name().to_owned(),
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
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return None;
        }
        self.records
            .get(&handle)
            .filter(|record| record.plugin == owner.plugin_name())
            .map(|record| record.item.clone())
    }

    fn enchantment_count(&self, owner: &EnchantmentOwner) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin == owner.plugin_name())
            .count()
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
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
        assert_eq!(engine.cleanup_plugin_direct("forge"), 0);
        Ok(())
    }
}
