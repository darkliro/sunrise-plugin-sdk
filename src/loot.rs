//! Owner-bound loot generation capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::{PlayerId, WorldId};
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;
use crate::spatial::Location;

pub use crate::capabilities::LootOwner;

pub const DEFAULT_MAX_TABLES_PER_PLUGIN: usize = 64;
pub const DEFAULT_MAX_TABLES_GLOBAL: usize = 256;
pub const DEFAULT_MAX_PENDING_PER_PLUGIN: usize = 128;
pub const DEFAULT_MAX_PENDING_GLOBAL: usize = 1024;
pub const MAX_REQUEST_ROLLS: u32 = 64;
pub const MAX_POOL_ROLLS: u32 = 64;
pub const MAX_POOLS_PER_TABLE: usize = 32;
pub const MAX_ENTRIES_PER_POOL: usize = 128;
pub const MAX_TOTAL_DROPS: usize = 512;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LootHandle(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct LootEntry {
    pub item: ItemStack,
    pub weight: u32,
}

impl LootEntry {
    pub fn new(item: ItemStack, weight: u32) -> Self {
        Self { item, weight }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootPool {
    pub rolls: u32,
    pub entries: Vec<LootEntry>,
}

impl LootPool {
    pub fn new(rolls: u32, entries: Vec<LootEntry>) -> Self {
        Self { rolls, entries }
    }

    pub fn single(entries: Vec<LootEntry>) -> Self {
        Self::new(1, entries)
    }

    pub fn with_entry(mut self, item: ItemStack, weight: u32) -> Self {
        self.entries.push(LootEntry::new(item, weight));
        self
    }

    pub fn total_weight(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| u64::from(entry.weight))
            .sum()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct LootTable {
    pub pools: Vec<LootPool>,
}

impl LootTable {
    pub fn new(pools: Vec<LootPool>) -> Self {
        Self { pools }
    }

    pub fn with_pool(mut self, pool: LootPool) -> Self {
        self.pools.push(pool);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootRequest {
    pub table: NamespacedKey,
    pub world: WorldId,
    pub location: Location,
    pub player: Option<PlayerId>,
    pub seed: u64,
    pub rolls: u32,
}

impl LootRequest {
    pub fn new(table: NamespacedKey, world: WorldId, location: Location) -> Self {
        Self {
            table,
            world,
            location,
            player: None,
            seed: 0,
            rolls: 1,
        }
    }

    pub fn with_player(mut self, player: PlayerId) -> Self {
        self.player = Some(player);
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    pub fn with_rolls(mut self, rolls: u32) -> Self {
        self.rolls = rolls;
        self
    }
}

/// Host-owned loot-table generation and teardown surface.
pub trait LootHost {
    fn generate_loot(&mut self, owner: &LootOwner, request: LootRequest) -> SdkResult<LootHandle>;

    fn take_loot(&mut self, owner: &LootOwner, handle: LootHandle) -> SdkResult<Vec<ItemStack>>;

    fn pending_loot_count(&self, owner: &LootOwner) -> usize;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;

    fn register_table(
        &mut self,
        _owner: &LootOwner,
        _key: NamespacedKey,
        _table: LootTable,
    ) -> SdkResult<()> {
        Err(SdkError::Unsupported(
            "custom loot table registration is not supported by this host".to_owned(),
        ))
    }

    fn unregister_table(&mut self, _owner: &LootOwner, _key: &NamespacedKey) -> SdkResult<bool> {
        Err(SdkError::Unsupported(
            "custom loot table registration is not supported by this host".to_owned(),
        ))
    }

    fn loot_table(&self, _key: &NamespacedKey) -> Option<&LootTable> {
        None
    }
}

struct LootRecord {
    plugin: String,
    request: LootRequest,
    drops: Vec<ItemStack>,
}

struct RegisteredLootTable {
    plugin: String,
    table: LootTable,
}

struct LootRng {
    state: u64,
}

impl LootRng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        if bound <= 1 {
            return 0;
        }
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let value = self.next_u64();
            if value < zone {
                return value % bound;
            }
        }
    }
}

pub struct LootEngine {
    records: BTreeMap<LootHandle, LootRecord>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
    tables: BTreeMap<NamespacedKey, RegisteredLootTable>,
    max_tables_per_plugin: usize,
    max_tables_global: usize,
    max_pending_per_plugin: usize,
    max_pending_global: usize,
}

impl Default for LootEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LootEngine {
    pub fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
            tables: BTreeMap::new(),
            max_tables_per_plugin: DEFAULT_MAX_TABLES_PER_PLUGIN,
            max_tables_global: DEFAULT_MAX_TABLES_GLOBAL,
            max_pending_per_plugin: DEFAULT_MAX_PENDING_PER_PLUGIN,
            max_pending_global: DEFAULT_MAX_PENDING_GLOBAL,
        }
    }

    pub fn with_limits(max_per_plugin: usize, max_global: usize) -> Self {
        Self::new()
            .with_table_limits(max_per_plugin, max_global)
            .with_pending_limits(max_per_plugin, max_global)
    }

    pub fn with_table_limits(mut self, max_per_plugin: usize, max_global: usize) -> Self {
        self.max_tables_per_plugin = max_per_plugin;
        self.max_tables_global = max_global;
        self
    }

    pub fn with_pending_limits(mut self, max_per_plugin: usize, max_global: usize) -> Self {
        self.max_pending_per_plugin = max_per_plugin;
        self.max_pending_global = max_global;
        self
    }

    pub fn request_for(&self, handle: LootHandle) -> Option<&LootRequest> {
        self.records.get(&handle).map(|record| &record.request)
    }

    pub fn register_table(
        &mut self,
        owner: &LootOwner,
        key: NamespacedKey,
        table: LootTable,
    ) -> SdkResult<()> {
        self.register_table_inner(owner, key, table)
    }

    pub fn unregister_table(&mut self, owner: &LootOwner, key: &NamespacedKey) -> SdkResult<bool> {
        self.unregister_table_inner(owner, key)
    }

    pub fn loot_table(&self, key: &NamespacedKey) -> Option<&LootTable> {
        self.tables.get(key).map(|registered| &registered.table)
    }

    pub fn registered_table(&self, key: &NamespacedKey) -> Option<&LootTable> {
        self.loot_table(key)
    }

    #[doc(hidden)]
    #[deprecated(
        since = "8.1.1",
        note = "host-internal teardown; use LootHost::cleanup_plugin"
    )]
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        self.tables
            .retain(|_, registered| registered.plugin != plugin);
        let before = self.records.len();
        self.records.retain(|_, record| record.plugin != plugin);
        before - self.records.len()
    }

    fn register_table_inner(
        &mut self,
        owner: &LootOwner,
        key: NamespacedKey,
        table: LootTable,
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        validate_table(&table)?;
        let plugin = owner.plugin_name();
        if let Some(existing) = self.tables.get(&key) {
            if existing.plugin != plugin {
                return Err(SdkError::PermissionDenied {
                    node: format!("loot.table.{key}"),
                });
            }
            self.tables.insert(
                key,
                RegisteredLootTable {
                    plugin: plugin.to_owned(),
                    table,
                },
            );
            return Ok(());
        }
        let owned = self
            .tables
            .values()
            .filter(|registered| registered.plugin == plugin)
            .count();
        if owned >= self.max_tables_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "loot table quota reached for plugin {plugin}: {owned}/{}",
                self.max_tables_per_plugin
            )));
        }
        let total = self.tables.len();
        if total >= self.max_tables_global {
            return Err(SdkError::InvalidArgument(format!(
                "global loot table quota reached: {total}/{}",
                self.max_tables_global
            )));
        }
        self.tables.insert(
            key,
            RegisteredLootTable {
                plugin: plugin.to_owned(),
                table,
            },
        );
        Ok(())
    }

    fn unregister_table_inner(
        &mut self,
        owner: &LootOwner,
        key: &NamespacedKey,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        let Some(existing) = self.tables.get(key) else {
            return Ok(false);
        };
        if existing.plugin != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!("loot.table.{key}"),
            });
        }
        self.tables.remove(key);
        Ok(true)
    }

    fn ensure_owner(&self, owner: &LootOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }

    fn is_revoked(&self, owner: &LootOwner) -> bool {
        self.revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
    }

    fn plugin_pending(&self, plugin: &str) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin == plugin)
            .count()
    }
}

impl LootHost for LootEngine {
    fn generate_loot(&mut self, owner: &LootOwner, request: LootRequest) -> SdkResult<LootHandle> {
        self.ensure_owner(owner)?;
        if request.rolls == 0 {
            return Err(SdkError::InvalidArgument(
                "loot request must roll at least once".to_owned(),
            ));
        }
        if request.rolls > MAX_REQUEST_ROLLS {
            return Err(SdkError::InvalidArgument(format!(
                "loot request rolls {} exceed maximum {MAX_REQUEST_ROLLS}",
                request.rolls
            )));
        }
        let plugin = owner.plugin_name();
        let owned = self.plugin_pending(plugin);
        if owned >= self.max_pending_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "pending loot quota reached for plugin {plugin}: {owned}/{}",
                self.max_pending_per_plugin
            )));
        }
        let total = self.records.len();
        if total >= self.max_pending_global {
            return Err(SdkError::InvalidArgument(format!(
                "global pending loot quota reached: {total}/{}",
                self.max_pending_global
            )));
        }
        let drops = match self.tables.get(&request.table) {
            Some(registered) => {
                if registered.plugin != plugin {
                    return Err(SdkError::PermissionDenied {
                        node: format!("loot.table.{}", request.table),
                    });
                }
                roll_table(&registered.table, request.seed, request.rolls)
            }
            None => {
                return Err(SdkError::InvalidArgument(format!(
                    "unknown loot table {}",
                    request.table
                )));
            }
        };
        let handle = LootHandle(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.records.insert(
            handle,
            LootRecord {
                plugin: plugin.to_owned(),
                request,
                drops,
            },
        );
        Ok(handle)
    }

    fn take_loot(&mut self, owner: &LootOwner, handle: LootHandle) -> SdkResult<Vec<ItemStack>> {
        self.ensure_owner(owner)?;
        let Some(record) = self.records.get(&handle) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown loot handle {}",
                handle.0
            )));
        };
        if record.plugin != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: "loot.handle".to_owned(),
            });
        }
        Ok(self
            .records
            .remove(&handle)
            .map(|record| record.drops)
            .unwrap_or_default())
    }

    fn pending_loot_count(&self, owner: &LootOwner) -> usize {
        if self.is_revoked(owner) {
            return 0;
        }
        self.plugin_pending(owner.plugin_name())
    }

    #[allow(deprecated)]
    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }

    fn register_table(
        &mut self,
        owner: &LootOwner,
        key: NamespacedKey,
        table: LootTable,
    ) -> SdkResult<()> {
        self.register_table_inner(owner, key, table)
    }

    fn unregister_table(&mut self, owner: &LootOwner, key: &NamespacedKey) -> SdkResult<bool> {
        self.unregister_table_inner(owner, key)
    }

    fn loot_table(&self, key: &NamespacedKey) -> Option<&LootTable> {
        self.tables.get(key).map(|registered| &registered.table)
    }
}

fn validate_table(table: &LootTable) -> SdkResult<()> {
    if table.pools.is_empty() {
        return Err(SdkError::InvalidArgument(
            "loot table must have at least one pool".to_owned(),
        ));
    }
    if table.pools.len() > MAX_POOLS_PER_TABLE {
        return Err(SdkError::InvalidArgument(format!(
            "loot table has {} pools; maximum is {MAX_POOLS_PER_TABLE}",
            table.pools.len()
        )));
    }
    for (index, pool) in table.pools.iter().enumerate() {
        if pool.rolls == 0 {
            return Err(SdkError::InvalidArgument(format!(
                "loot pool {index} must roll at least once"
            )));
        }
        if pool.rolls > MAX_POOL_ROLLS {
            return Err(SdkError::InvalidArgument(format!(
                "loot pool {index} rolls {}; maximum is {MAX_POOL_ROLLS}",
                pool.rolls
            )));
        }
        if pool.entries.is_empty() {
            return Err(SdkError::InvalidArgument(format!(
                "loot pool {index} must have at least one entry"
            )));
        }
        if pool.entries.len() > MAX_ENTRIES_PER_POOL {
            return Err(SdkError::InvalidArgument(format!(
                "loot pool {index} has {} entries; maximum is {MAX_ENTRIES_PER_POOL}",
                pool.entries.len()
            )));
        }
        if pool.total_weight() == 0 {
            return Err(SdkError::InvalidArgument(format!(
                "loot pool {index} has zero total weight"
            )));
        }
    }
    Ok(())
}

fn roll_table(table: &LootTable, seed: u64, rolls: u32) -> Vec<ItemStack> {
    let mut rng = LootRng::new(seed);
    let mut drops = Vec::new();
    'outer: for _ in 0..rolls {
        for pool in &table.pools {
            for _ in 0..pool.rolls {
                if drops.len() >= MAX_TOTAL_DROPS {
                    break 'outer;
                }
                if let Some(entry) = pick_weighted(pool, &mut rng) {
                    drops.push(entry.item.clone());
                }
            }
        }
    }
    drops
}

fn pick_weighted<'a>(pool: &'a LootPool, rng: &mut LootRng) -> Option<&'a LootEntry> {
    let total = pool.total_weight();
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for entry in &pool.entries {
        let weight = u64::from(entry.weight);
        if roll < weight {
            return Some(entry);
        }
        roll -= weight;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::item::MaterialId;

    fn request(key: &NamespacedKey, seed: u64) -> SdkResult<LootRequest> {
        let world = WorldId::new("overworld")?;
        let location = Location::at(world.clone(), 0.0, 64.0, 0.0);
        Ok(LootRequest::new(key.clone(), world, location).with_seed(seed))
    }

    fn simple_table(item: ItemStack) -> LootTable {
        LootTable::new(vec![LootPool::single(vec![LootEntry::new(item, 1)])])
    }

    #[test]
    #[allow(deprecated)]
    fn generate_take_and_cleanup_are_owner_bound() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let intruder = LootOwner::new("rogue");
        let key = NamespacedKey::minecraft("chests/simple_dungeon")?;
        let item = ItemStack::new(MaterialId::minecraft("diamond")?, 1)?;
        let mut engine = LootEngine::new();
        engine.register_table(&owner, key.clone(), simple_table(item.clone()))?;
        let handle = engine.generate_loot(&owner, request(&key, 1)?)?;
        assert_eq!(engine.pending_loot_count(&owner), 1);
        assert!(matches!(
            engine.take_loot(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert_eq!(engine.take_loot(&owner, handle)?, vec![item]);
        let second = engine.generate_loot(&owner, request(&key, 2)?)?;
        let _ = second;
        assert_eq!(engine.cleanup_plugin_direct("lootbox"), 1);
        assert_eq!(engine.pending_loot_count(&owner), 0);
        Ok(())
    }

    #[test]
    #[allow(deprecated)]
    fn stale_owner_is_revoked_after_cleanup() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let key = NamespacedKey::minecraft("loot/test")?;
        let item = ItemStack::new(MaterialId::minecraft("diamond")?, 1)?;
        let mut engine = LootEngine::new();
        engine.register_table(&owner, key.clone(), simple_table(item))?;
        let handle = engine.generate_loot(&owner, request(&key, 7)?)?;
        assert_eq!(engine.cleanup_plugin_direct("lootbox"), 1);
        assert!(matches!(
            engine.generate_loot(&owner, request(&key, 7)?),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.take_loot(&owner, handle),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert_eq!(engine.pending_loot_count(&owner), 0);
        Ok(())
    }

    #[test]
    fn custom_tables_are_owner_bound_and_cleanup_removes_them() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let intruder = LootOwner::new("rogue");
        let key = NamespacedKey::minecraft("custom/crate")?;
        let item = ItemStack::new(MaterialId::minecraft("diamond")?, 1)?;
        let mut engine = LootEngine::new();
        engine.register_table(&owner, key.clone(), simple_table(item.clone()))?;
        assert!(engine.loot_table(&key).is_some());
        assert!(matches!(
            engine.register_table(&intruder, key.clone(), simple_table(item.clone())),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.unregister_table(&intruder, &key),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.generate_loot(&intruder, request(&key, 1)?),
            Err(SdkError::PermissionDenied { .. })
        ));
        let handle = engine.generate_loot(&owner, request(&key, 1)?)?;
        let drops = engine.take_loot(&owner, handle)?;
        assert_eq!(drops, vec![item]);
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "lootbox"),
            0
        );
        assert!(engine.loot_table(&key).is_none());
        Ok(())
    }

    #[test]
    fn weighted_pools_are_deterministic_and_skip_zero_weight() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let key = NamespacedKey::minecraft("custom/pool")?;
        let gem = ItemStack::new(MaterialId::minecraft("diamond")?, 1)?;
        let junk = ItemStack::new(MaterialId::minecraft("stick")?, 1)?;
        let table = LootTable::new(vec![
            LootPool::new(
                3,
                vec![
                    LootEntry::new(gem.clone(), 5),
                    LootEntry::new(junk.clone(), 1),
                ],
            ),
            LootPool::single(vec![
                LootEntry::new(gem.clone(), 1),
                LootEntry::new(junk.clone(), 0),
            ]),
        ]);
        let mut engine = LootEngine::new();
        engine.register_table(&owner, key.clone(), table)?;
        let req = request(&key, 42)?.with_rolls(2);
        let first_handle = engine.generate_loot(&owner, req.clone())?;
        let first = engine.take_loot(&owner, first_handle)?;
        let second_handle = engine.generate_loot(&owner, req)?;
        let second = engine.take_loot(&owner, second_handle)?;
        assert_eq!(first, second);
        assert_eq!(first.len(), 8);
        let forced_only_gem = LootTable::new(vec![LootPool::single(vec![
            LootEntry::new(gem.clone(), 1),
            LootEntry::new(junk, 0),
        ])]);
        let zero_key = NamespacedKey::minecraft("custom/zero")?;
        engine.register_table(&owner, zero_key.clone(), forced_only_gem)?;
        let handle = engine.generate_loot(&owner, request(&zero_key, 9)?.with_rolls(20))?;
        let drops = engine.take_loot(&owner, handle)?;
        assert_eq!(drops.len(), 20);
        assert!(drops.iter().all(|drop| drop == &gem));
        Ok(())
    }

    #[test]
    #[allow(deprecated)]
    fn table_and_pending_quotas_are_enforced_per_plugin_and_globally() -> SdkResult<()> {
        let a = LootOwner::new("plugin-a");
        let b = LootOwner::new("plugin-b");
        let c = LootOwner::new("plugin-c");
        let item = ItemStack::new(MaterialId::minecraft("emerald")?, 1)?;
        let mut engine = LootEngine::new()
            .with_table_limits(1, 2)
            .with_pending_limits(1, 2);
        let k1 = NamespacedKey::minecraft("a/one")?;
        let k2 = NamespacedKey::minecraft("b/one")?;
        let k3 = NamespacedKey::minecraft("c/one")?;
        engine.register_table(&a, k1.clone(), simple_table(item.clone()))?;
        assert!(matches!(
            engine.register_table(
                &a,
                NamespacedKey::minecraft("a/two")?,
                simple_table(item.clone())
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.register_table(&b, k2.clone(), simple_table(item))?;
        assert!(matches!(
            engine.register_table(
                &c,
                k3.clone(),
                simple_table(ItemStack::new(MaterialId::minecraft("dirt")?, 1)?)
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        let first = engine.generate_loot(&a, request(&k1, 1)?)?;
        assert!(matches!(
            engine.generate_loot(&a, request(&k1, 1)?),
            Err(SdkError::InvalidArgument(_))
        ));
        let _ = engine.generate_loot(&b, request(&k2, 1)?)?;
        assert!(matches!(
            engine.generate_loot(&c, request(&k3, 1)?),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.cleanup_plugin_direct("plugin-a"), 1);
        assert!(engine.loot_table(&k1).is_none());
        assert!(engine.loot_table(&k2).is_some());
        assert!(engine.take_loot(&a, first).is_err());
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "plugin-b"),
            1
        );
        assert!(engine.loot_table(&k2).is_none());
        Ok(())
    }

    #[test]
    fn rolls_pools_entries_and_total_drops_are_capped() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let item = ItemStack::new(MaterialId::minecraft("diamond")?, 1)?;
        let mut engine = LootEngine::new();
        let key = NamespacedKey::minecraft("custom/capped")?;
        engine.register_table(&owner, key.clone(), simple_table(item.clone()))?;
        assert!(matches!(
            engine.generate_loot(&owner, request(&key, 1)?.with_rolls(MAX_REQUEST_ROLLS + 1)),
            Err(SdkError::InvalidArgument(_))
        ));
        let handle =
            engine.generate_loot(&owner, request(&key, 1)?.with_rolls(MAX_REQUEST_ROLLS))?;
        assert_eq!(
            engine.take_loot(&owner, handle)?.len(),
            MAX_REQUEST_ROLLS as usize
        );

        let bad_pool_key = NamespacedKey::minecraft("custom/bad-pool")?;
        let bad_pool = LootTable::new(vec![LootPool::new(
            MAX_POOL_ROLLS + 1,
            vec![LootEntry::new(item.clone(), 1)],
        )]);
        assert!(matches!(
            engine.register_table(&owner, bad_pool_key, bad_pool),
            Err(SdkError::InvalidArgument(_))
        ));
        let bad_entries_key = NamespacedKey::minecraft("custom/bad-entries")?;
        let bad_entries = LootTable::new(vec![LootPool::single(
            (0..=MAX_ENTRIES_PER_POOL)
                .map(|_| LootEntry::new(item.clone(), 1))
                .collect(),
        )]);
        assert!(matches!(
            engine.register_table(&owner, bad_entries_key, bad_entries),
            Err(SdkError::InvalidArgument(_))
        ));
        let bad_pools_key = NamespacedKey::minecraft("custom/bad-pools")?;
        let bad_pools = LootTable::new(
            (0..=MAX_POOLS_PER_TABLE)
                .map(|_| LootPool::single(vec![LootEntry::new(item.clone(), 1)]))
                .collect(),
        );
        assert!(matches!(
            engine.register_table(&owner, bad_pools_key, bad_pools),
            Err(SdkError::InvalidArgument(_))
        ));

        let big_pool = LootPool::new(MAX_POOL_ROLLS, vec![LootEntry::new(item, 1)]);
        let big_table =
            LootTable::new((0..MAX_POOLS_PER_TABLE).map(|_| big_pool.clone()).collect());
        let big_key = NamespacedKey::minecraft("custom/big")?;
        engine.register_table(&owner, big_key.clone(), big_table)?;
        let handle =
            engine.generate_loot(&owner, request(&big_key, 3)?.with_rolls(MAX_REQUEST_ROLLS))?;
        assert_eq!(engine.take_loot(&owner, handle)?.len(), MAX_TOTAL_DROPS);
        Ok(())
    }

    #[test]
    fn unknown_table_is_rejected() -> SdkResult<()> {
        let owner = LootOwner::new("lootbox");
        let key = NamespacedKey::minecraft("custom/missing")?;
        let mut engine = LootEngine::new();
        assert!(matches!(
            engine.generate_loot(&owner, request(&key, 1)?),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.pending_loot_count(&owner), 0);
        Ok(())
    }
}
