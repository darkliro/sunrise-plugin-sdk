//! Chunk, world lifecycle, ticket and generation capability.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::{PlayerId, WorldId};
use crate::plugin::owner_generation_ceiling;
use crate::server::DEFAULT_WORLD_ID;
use crate::spatial::{ChunkPos, Location};
use crate::world::{MockWorld, World, WorldUuid};

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged chunk ticket token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::chunk_world::ChunkTicketOwner;
    /// let _ = ChunkTicketOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::chunk_world::ChunkTicketOwner;
    /// let _ = ChunkTicketOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: ChunkTicketOwner) {}
    /// ```
    ChunkTicketOwner
);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChunkTicketId(pub u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PregenJobId(pub u64);

/// Optional knobs for creating a fresh world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorldCreateOptions {
    pub generator: Option<String>,
    pub seed: Option<i64>,
    pub uuid: Option<WorldUuid>,
}

impl WorldCreateOptions {
    pub fn new() -> Self {
        Self::default()
    }
}

/// One bounded non-blocking pre-generation job.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PregenRequest {
    pub world: WorldId,
    pub min: ChunkPos,
    pub max: ChunkPos,
}

impl PregenRequest {
    pub fn new(world: WorldId, min: ChunkPos, max: ChunkPos) -> SdkResult<Self> {
        if min.x > max.x || min.z > max.z {
            return Err(SdkError::InvalidArgument(format!(
                "pregen chunk bounds must be ordered: {min:?} is not before {max:?}"
            )));
        }
        Ok(Self { world, min, max })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PregenStatus {
    Queued,
    Running { processed: u64, total: u64 },
    Completed,
    Cancelled,
    Failed(String),
}

/// Default per-plugin chunk ticket quota.
pub const DEFAULT_MAX_TICKETS_PER_PLUGIN: usize = 256;
/// Default global chunk ticket cap.
pub const DEFAULT_GLOBAL_TICKET_CAP: usize = 4096;
/// Default hard chunk generation budget per tick, independent of plugin task budgets.
pub const DEFAULT_CHUNK_GEN_TICK_BUDGET: u32 = 8;
/// Default cap on queued and running pregen jobs.
pub const DEFAULT_MAX_QUEUED_PREGEN_JOBS: usize = 8;
/// Default cap on loaded chunks kept in memory per world.
pub const DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD: usize = 1024;

/// Host tuning knobs for [`ChunkWorldEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChunkWorldConfig {
    pub max_tickets_per_plugin: usize,
    pub global_ticket_cap: usize,
    pub chunk_gen_tick_budget: u32,
    pub max_queued_pregen_jobs: usize,
    pub max_loaded_chunks_per_world: usize,
}

impl Default for ChunkWorldConfig {
    fn default() -> Self {
        Self {
            max_tickets_per_plugin: DEFAULT_MAX_TICKETS_PER_PLUGIN,
            global_ticket_cap: DEFAULT_GLOBAL_TICKET_CAP,
            chunk_gen_tick_budget: DEFAULT_CHUNK_GEN_TICK_BUDGET,
            max_queued_pregen_jobs: DEFAULT_MAX_QUEUED_PREGEN_JOBS,
            max_loaded_chunks_per_world: DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD,
        }
    }
}

impl ChunkWorldConfig {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Result of one [`ChunkWorldEngine::tick_pregen`] step.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PregenTickReport {
    pub budget: u32,
    pub processed: u32,
    pub preempted: bool,
    pub player_loads: u32,
    pub stalled_by_memory_cap: bool,
    pub completed_jobs: Vec<PregenJobId>,
}

/// Host-owned chunk, world lifecycle, ticket and pre-generation surface.
pub trait ChunkWorldHost {
    fn create_world(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        options: WorldCreateOptions,
    ) -> SdkResult<WorldUuid>;

    fn load_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<WorldUuid>;

    fn unload_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool>;

    fn delete_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool>;

    fn world_uuid(&self, world_id: &WorldId) -> Option<WorldUuid>;

    fn world_id_by_uuid(&self, uuid: &WorldUuid) -> Option<WorldId>;

    fn with_world_by_uuid(&mut self, uuid: &WorldUuid, f: &mut dyn FnMut(&mut dyn World)) -> bool;

    fn add_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        chunk: ChunkPos,
    ) -> SdkResult<ChunkTicketId>;

    fn remove_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        ticket: ChunkTicketId,
    ) -> SdkResult<()>;

    fn ticket_count(&self, owner: &ChunkTicketOwner) -> usize;

    fn is_chunk_generated(&self, world_id: &WorldId, chunk: ChunkPos) -> bool;

    fn loaded_chunks(&self, world_id: &WorldId) -> Vec<ChunkPos>;

    fn start_pregen(
        &mut self,
        owner: &ChunkTicketOwner,
        request: PregenRequest,
    ) -> SdkResult<PregenJobId>;

    fn cancel_pregen(&mut self, owner: &ChunkTicketOwner, job: PregenJobId) -> SdkResult<()>;

    fn pregen_status(&self, job: PregenJobId) -> Option<PregenStatus>;

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

#[derive(Clone, Debug)]
struct WorldSlot {
    world: MockWorld,
    generator: Option<String>,
    seed: Option<i64>,
    generated: BTreeSet<(i32, i32)>,
}

#[derive(Clone, Debug)]
struct ChunkTicketEntry {
    plugin: String,
    generation: u64,
    world: WorldId,
    chunk: ChunkPos,
}

#[derive(Clone, Debug)]
struct PregenJob {
    plugin: String,
    generation: u64,
    world: WorldId,
    min: ChunkPos,
    width: u64,
    total: u64,
    processed: u64,
    status: PregenStatus,
}

/// In-memory reference [`ChunkWorldHost`] with ticket quotas, world lifecycle and pregen ticks.
pub struct ChunkWorldEngine {
    config: ChunkWorldConfig,
    worlds: BTreeMap<WorldId, WorldSlot>,
    stored: BTreeMap<WorldId, WorldSlot>,
    chunk_tickets: BTreeMap<ChunkTicketId, ChunkTicketEntry>,
    next_ticket_id: u64,
    revoked_before: BTreeMap<String, u64>,
    loaded_order: BTreeMap<WorldId, BTreeMap<(i32, i32), u64>>,
    next_load_seq: u64,
    pregen_jobs: BTreeMap<PregenJobId, PregenJob>,
    pregen_queue: VecDeque<PregenJobId>,
    next_pregen_id: u64,
    players: BTreeMap<PlayerId, Location>,
    pending_player_loads: u32,
    evacuated_total: u64,
}

impl Default for ChunkWorldEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkWorldEngine {
    pub fn new() -> Self {
        Self::with_config(ChunkWorldConfig::default())
    }

    pub fn with_config(config: ChunkWorldConfig) -> Self {
        Self {
            config,
            worlds: BTreeMap::new(),
            stored: BTreeMap::new(),
            chunk_tickets: BTreeMap::new(),
            next_ticket_id: 1,
            revoked_before: BTreeMap::new(),
            loaded_order: BTreeMap::new(),
            next_load_seq: 1,
            pregen_jobs: BTreeMap::new(),
            pregen_queue: VecDeque::new(),
            next_pregen_id: 1,
            players: BTreeMap::new(),
            pending_player_loads: 0,
            evacuated_total: 0,
        }
    }

    pub fn config(&self) -> &ChunkWorldConfig {
        &self.config
    }

    pub fn world_ids(&self) -> Vec<WorldId> {
        self.worlds.keys().cloned().collect()
    }

    pub fn stored_world_ids(&self) -> Vec<WorldId> {
        self.stored.keys().cloned().collect()
    }

    pub fn is_world_loaded(&self, world_id: &WorldId) -> bool {
        self.worlds.contains_key(world_id)
    }

    pub fn world_generator(&self, world_id: &WorldId) -> Option<&str> {
        self.worlds
            .get(world_id)
            .or_else(|| self.stored.get(world_id))
            .and_then(|slot| slot.generator.as_deref())
    }

    pub fn world_seed(&self, world_id: &WorldId) -> Option<i64> {
        self.worlds
            .get(world_id)
            .or_else(|| self.stored.get(world_id))
            .and_then(|slot| slot.seed)
    }

    pub fn with_world(&mut self, world_id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        let Some(slot) = self.worlds.get_mut(world_id) else {
            return false;
        };
        f(&mut slot.world);
        true
    }

    /// Attaches an already materialized world as both loaded and persisted.
    pub fn insert_world(&mut self, world: MockWorld) -> SdkResult<()> {
        let world_id = world.id().clone();
        if self.worlds.contains_key(&world_id) || self.stored.contains_key(&world_id) {
            return Err(SdkError::InvalidArgument(format!(
                "world already exists: {world_id}"
            )));
        }
        let uuid = world.uuid();
        if self.uuid_in_use(&uuid) {
            return Err(SdkError::InvalidArgument(format!(
                "world uuid already in use: {uuid}"
            )));
        }
        let mut generated = BTreeSet::new();
        for chunk in world.loaded_chunks() {
            generated.insert((chunk.x, chunk.z));
            self.note_loaded_order(&world_id, chunk);
        }
        self.worlds.insert(
            world_id,
            WorldSlot {
                world,
                generator: None,
                seed: None,
                generated,
            },
        );
        Ok(())
    }

    pub fn add_player(&mut self, player: PlayerId, location: Location) {
        self.players.insert(player, location);
    }

    pub fn remove_player(&mut self, player: PlayerId) -> Option<Location> {
        self.players.remove(&player)
    }

    pub fn player_location(&self, player: PlayerId) -> Option<&Location> {
        self.players.get(&player)
    }

    pub fn players_in_world(&self, world_id: &WorldId) -> Vec<PlayerId> {
        self.players
            .iter()
            .filter(|(_, location)| &location.world == world_id)
            .map(|(player, _)| *player)
            .collect()
    }

    pub fn evacuated_player_count(&self) -> u64 {
        self.evacuated_total
    }

    /// Revokes every chunk ticket owned by `plugin` across all generations by name.
    pub fn revoke_tickets(&mut self, plugin: &str) -> usize {
        let ids: Vec<ChunkTicketId> = self
            .chunk_tickets
            .iter()
            .filter(|(_, entry)| entry.plugin == plugin)
            .map(|(id, _)| *id)
            .collect();
        let count = ids.len();
        for id in ids {
            self.remove_ticket_internal(id);
        }
        count
    }

    /// Player-driven chunk load; it preempts all pregen work for the next tick.
    pub fn load_chunk_for_player(&mut self, world_id: &WorldId, chunk: ChunkPos) -> SdkResult<()> {
        if !self.worlds.contains_key(world_id) {
            return Err(SdkError::InvalidArgument(format!(
                "chunk world {world_id} is not loaded"
            )));
        }
        self.load_chunk_in_world(world_id, chunk)?;
        self.pending_player_loads = self.pending_player_loads.saturating_add(1);
        Ok(())
    }

    /// Runs one bounded pregen tick; any pending player load strictly preempts it.
    pub fn tick_pregen(&mut self) -> PregenTickReport {
        let budget = self.config.chunk_gen_tick_budget;
        let player_loads = std::mem::take(&mut self.pending_player_loads);
        let preempted = player_loads > 0;
        let mut processed = 0u32;
        let mut stalled = false;
        let mut completed = Vec::new();
        if preempted {
            return PregenTickReport {
                budget,
                processed,
                preempted,
                player_loads,
                stalled_by_memory_cap: stalled,
                completed_jobs: completed,
            };
        }
        while processed < budget {
            while let Some(front) = self.pregen_queue.front().copied() {
                let active = self.pregen_jobs.get(&front).is_some_and(|job| {
                    matches!(
                        &job.status,
                        PregenStatus::Queued | PregenStatus::Running { .. }
                    )
                });
                if active {
                    break;
                }
                self.pregen_queue.pop_front();
            }
            let Some(job_id) = self.pregen_queue.front().copied() else {
                break;
            };
            let Some(job) = self.pregen_jobs.get(&job_id) else {
                self.pregen_queue.pop_front();
                continue;
            };
            let world_id = job.world.clone();
            let width = job.width;
            let index = job.processed;
            if !self.worlds.contains_key(&world_id) {
                if let Some(job) = self.pregen_jobs.get_mut(&job_id) {
                    job.status = PregenStatus::Failed(format!("world {world_id} is not loaded"));
                }
                self.pregen_queue.pop_front();
                continue;
            }
            let loaded = self
                .worlds
                .get(&world_id)
                .map(|slot| slot.world.loaded_chunks().len())
                .unwrap_or(0);
            if loaded >= self.config.max_loaded_chunks_per_world {
                stalled = true;
                break;
            }
            let x = i64::from(job.min.x).saturating_add((index % width) as i64);
            let z = i64::from(job.min.z).saturating_add((index / width) as i64);
            let chunk = ChunkPos::new(x as i32, z as i32);
            if let Some(slot) = self.worlds.get_mut(&world_id) {
                slot.generated.insert((chunk.x, chunk.z));
            }
            let Some(job) = self.pregen_jobs.get_mut(&job_id) else {
                break;
            };
            job.processed = job.processed.saturating_add(1);
            let done = job.processed >= job.total;
            if done {
                job.status = PregenStatus::Completed;
            } else {
                job.status = PregenStatus::Running {
                    processed: job.processed,
                    total: job.total,
                };
            }
            processed = processed.saturating_add(1);
            if done {
                self.pregen_queue.pop_front();
                completed.push(job_id);
            }
        }
        PregenTickReport {
            budget,
            processed,
            preempted,
            player_loads,
            stalled_by_memory_cap: stalled,
            completed_jobs: completed,
        }
    }

    fn check_owner(&self, owner: &ChunkTicketOwner) -> SdkResult<()> {
        let revoked = self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff);
        if revoked {
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        } else {
            Ok(())
        }
    }

    fn uuid_in_use(&self, uuid: &WorldUuid) -> bool {
        self.worlds
            .values()
            .chain(self.stored.values())
            .any(|slot| slot.world.uuid() == *uuid)
    }

    fn plugin_ticket_count(&self, plugin: &str) -> usize {
        self.chunk_tickets
            .values()
            .filter(|entry| entry.plugin == plugin)
            .count()
    }

    fn ticket_pins(&self, world_id: &WorldId, chunk: ChunkPos) -> bool {
        self.chunk_tickets
            .values()
            .any(|entry| &entry.world == world_id && entry.chunk == chunk)
    }

    fn note_loaded_order(&mut self, world_id: &WorldId, chunk: ChunkPos) {
        let seq = self.next_load_seq;
        self.next_load_seq = self.next_load_seq.saturating_add(1);
        self.loaded_order
            .entry(world_id.clone())
            .or_default()
            .insert((chunk.x, chunk.z), seq);
    }

    fn evict_oldest_non_ticketed(&mut self, world_id: &WorldId) -> bool {
        let candidate = {
            let Some(order) = self.loaded_order.get(world_id) else {
                return false;
            };
            order
                .iter()
                .filter(|((x, z), _)| !self.ticket_pins(world_id, ChunkPos::new(*x, *z)))
                .min_by_key(|(_, seq)| **seq)
                .map(|((x, z), _)| ChunkPos::new(*x, *z))
        };
        let Some(chunk) = candidate else {
            return false;
        };
        if let Some(slot) = self.worlds.get_mut(world_id) {
            slot.world.unload_chunk(chunk);
        }
        if let Some(order) = self.loaded_order.get_mut(world_id) {
            order.remove(&(chunk.x, chunk.z));
        }
        true
    }

    fn load_chunk_in_world(&mut self, world_id: &WorldId, chunk: ChunkPos) -> SdkResult<()> {
        let already_loaded = self
            .worlds
            .get(world_id)
            .is_some_and(|slot| slot.world.is_chunk_loaded(chunk));
        if already_loaded {
            if let Some(slot) = self.worlds.get_mut(world_id) {
                slot.generated.insert((chunk.x, chunk.z));
            }
            self.note_loaded_order(world_id, chunk);
            return Ok(());
        }
        let loaded = self
            .worlds
            .get(world_id)
            .map(|slot| slot.world.loaded_chunks().len())
            .unwrap_or(0);
        if loaded >= self.config.max_loaded_chunks_per_world
            && !self.evict_oldest_non_ticketed(world_id)
        {
            return Err(SdkError::InvalidArgument(format!(
                "loaded chunk cap {} reached for world {world_id}",
                self.config.max_loaded_chunks_per_world
            )));
        }
        let Some(slot) = self.worlds.get_mut(world_id) else {
            return Err(SdkError::InvalidArgument(format!(
                "chunk world {world_id} is not loaded"
            )));
        };
        slot.world.load_chunk(chunk);
        slot.generated.insert((chunk.x, chunk.z));
        self.note_loaded_order(world_id, chunk);
        Ok(())
    }

    fn remove_ticket_internal(&mut self, ticket: ChunkTicketId) {
        let Some(entry) = self.chunk_tickets.remove(&ticket) else {
            return;
        };
        let still_held = self
            .chunk_tickets
            .values()
            .any(|other| other.world == entry.world && other.chunk == entry.chunk);
        if still_held {
            return;
        }
        if let Some(slot) = self.worlds.get_mut(&entry.world) {
            slot.world.unload_chunk(entry.chunk);
        }
        if let Some(order) = self.loaded_order.get_mut(&entry.world) {
            order.remove(&(entry.chunk.x, entry.chunk.z));
        }
    }

    fn remove_tickets_for_world(&mut self, world_id: &WorldId) -> usize {
        let ids: Vec<ChunkTicketId> = self
            .chunk_tickets
            .iter()
            .filter(|(_, entry)| &entry.world == world_id)
            .map(|(id, _)| *id)
            .collect();
        let count = ids.len();
        for id in ids {
            self.chunk_tickets.remove(&id);
        }
        count
    }

    fn cancel_jobs_for_world(&mut self, world_id: &WorldId) -> usize {
        let mut cancelled = Vec::new();
        for (id, job) in self.pregen_jobs.iter_mut() {
            let active = matches!(
                &job.status,
                PregenStatus::Queued | PregenStatus::Running { .. }
            );
            if &job.world == world_id && active {
                job.status = PregenStatus::Cancelled;
                cancelled.push(*id);
            }
        }
        let count = cancelled.len();
        if !cancelled.is_empty() {
            self.pregen_queue.retain(|id| !cancelled.contains(id));
        }
        count
    }

    fn evacuation_target(&self, excluding: &WorldId) -> Option<WorldId> {
        self.worlds
            .keys()
            .find(|id| *id != excluding && id.as_str().eq_ignore_ascii_case(DEFAULT_WORLD_ID))
            .cloned()
            .or_else(|| self.worlds.keys().find(|id| *id != excluding).cloned())
    }

    fn evacuate_players_from(&mut self, world_id: &WorldId) -> SdkResult<()> {
        let stranded: Vec<PlayerId> = self.players_in_world(world_id);
        if stranded.is_empty() {
            return Ok(());
        }
        let Some(target) = self.evacuation_target(world_id) else {
            return Err(SdkError::InvalidArgument(format!(
                "cannot evacuate {} player(s) from {world_id}: no other world is loaded",
                stranded.len()
            )));
        };
        for player in stranded {
            let destination = Location::new(target.clone(), 0.0, 64.0, 0.0, 0.0, 0.0);
            self.players.insert(player, destination);
            self.evacuated_total = self.evacuated_total.saturating_add(1);
        }
        Ok(())
    }
}

impl ChunkWorldHost for ChunkWorldEngine {
    fn create_world(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        options: WorldCreateOptions,
    ) -> SdkResult<WorldUuid> {
        self.check_owner(owner)?;
        if self.worlds.contains_key(world_id) || self.stored.contains_key(world_id) {
            return Err(SdkError::InvalidArgument(format!(
                "world already exists: {world_id}"
            )));
        }
        if let Some(uuid) = options.uuid
            && self.uuid_in_use(&uuid)
        {
            return Err(SdkError::InvalidArgument(format!(
                "world uuid already in use: {uuid}"
            )));
        }
        let mut world = MockWorld::new(world_id.clone());
        if let Some(uuid) = options.uuid {
            world = world.with_uuid(uuid);
        }
        let uuid = world.uuid();
        if self.uuid_in_use(&uuid) {
            return Err(SdkError::InvalidArgument(format!(
                "world uuid already in use: {uuid}"
            )));
        }
        self.worlds.insert(
            world_id.clone(),
            WorldSlot {
                world,
                generator: options.generator,
                seed: options.seed,
                generated: BTreeSet::new(),
            },
        );
        Ok(uuid)
    }

    fn load_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<WorldUuid> {
        self.check_owner(owner)?;
        if self.worlds.contains_key(world_id) {
            return Err(SdkError::InvalidArgument(format!(
                "world already loaded: {world_id}"
            )));
        }
        let Some(slot) = self.stored.remove(world_id) else {
            return Err(SdkError::InvalidArgument(format!(
                "world does not exist: {world_id}"
            )));
        };
        let uuid = slot.world.uuid();
        for chunk in slot.world.loaded_chunks() {
            self.note_loaded_order(world_id, chunk);
        }
        self.worlds.insert(world_id.clone(), slot);
        Ok(uuid)
    }

    fn unload_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool> {
        self.check_owner(owner)?;
        if world_id.as_str().eq_ignore_ascii_case(DEFAULT_WORLD_ID) {
            return Ok(false);
        }
        if !self.worlds.contains_key(world_id) {
            return Ok(false);
        }
        self.evacuate_players_from(world_id)?;
        self.remove_tickets_for_world(world_id);
        self.cancel_jobs_for_world(world_id);
        let Some(slot) = self.worlds.remove(world_id) else {
            return Ok(false);
        };
        self.loaded_order.remove(world_id);
        self.stored.insert(world_id.clone(), slot);
        Ok(true)
    }

    fn delete_world(&mut self, owner: &ChunkTicketOwner, world_id: &WorldId) -> SdkResult<bool> {
        self.check_owner(owner)?;
        if world_id.as_str().eq_ignore_ascii_case(DEFAULT_WORLD_ID) {
            return Err(SdkError::InvalidArgument(
                "cannot delete the default overworld".to_owned(),
            ));
        }
        let loaded = self.worlds.contains_key(world_id);
        let stored = self.stored.contains_key(world_id);
        if !loaded && !stored {
            return Ok(false);
        }
        self.evacuate_players_from(world_id)?;
        self.worlds.remove(world_id);
        self.stored.remove(world_id);
        self.loaded_order.remove(world_id);
        self.remove_tickets_for_world(world_id);
        self.cancel_jobs_for_world(world_id);
        Ok(true)
    }

    fn world_uuid(&self, world_id: &WorldId) -> Option<WorldUuid> {
        self.worlds.get(world_id).map(|slot| slot.world.uuid())
    }

    fn world_id_by_uuid(&self, uuid: &WorldUuid) -> Option<WorldId> {
        self.worlds
            .iter()
            .find(|(_, slot)| slot.world.uuid() == *uuid)
            .map(|(id, _)| id.clone())
    }

    fn with_world_by_uuid(&mut self, uuid: &WorldUuid, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        let Some(world_id) = self.world_id_by_uuid(uuid) else {
            return false;
        };
        self.with_world(&world_id, f)
    }

    fn add_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        world_id: &WorldId,
        chunk: ChunkPos,
    ) -> SdkResult<ChunkTicketId> {
        self.check_owner(owner)?;
        if !self.worlds.contains_key(world_id) {
            return Err(SdkError::InvalidArgument(format!(
                "chunk world {world_id} is not loaded"
            )));
        }
        if self.plugin_ticket_count(owner.plugin_name()) >= self.config.max_tickets_per_plugin {
            return Err(SdkError::InvalidArgument(format!(
                "chunk ticket quota {} reached for plugin {}",
                self.config.max_tickets_per_plugin,
                owner.plugin_name()
            )));
        }
        if self.chunk_tickets.len() >= self.config.global_ticket_cap {
            return Err(SdkError::InvalidArgument(format!(
                "global chunk ticket cap {} reached",
                self.config.global_ticket_cap
            )));
        }
        self.load_chunk_in_world(world_id, chunk)?;
        let id = ChunkTicketId(self.next_ticket_id);
        self.next_ticket_id = self.next_ticket_id.saturating_add(1);
        self.chunk_tickets.insert(
            id,
            ChunkTicketEntry {
                plugin: owner.plugin_name().to_owned(),
                generation: owner.generation(),
                world: world_id.clone(),
                chunk,
            },
        );
        Ok(id)
    }

    fn remove_chunk_ticket(
        &mut self,
        owner: &ChunkTicketOwner,
        ticket: ChunkTicketId,
    ) -> SdkResult<()> {
        self.check_owner(owner)?;
        let Some(entry) = self.chunk_tickets.get(&ticket) else {
            return Err(SdkError::InvalidArgument(format!(
                "unknown chunk ticket {}",
                ticket.0
            )));
        };
        if entry.plugin != owner.plugin_name() || entry.generation != owner.generation() {
            return Err(SdkError::PermissionDenied {
                node: format!("chunk ticket {}", ticket.0),
            });
        }
        self.remove_ticket_internal(ticket);
        Ok(())
    }

    fn ticket_count(&self, owner: &ChunkTicketOwner) -> usize {
        self.chunk_tickets
            .values()
            .filter(|entry| {
                entry.plugin == owner.plugin_name() && entry.generation == owner.generation()
            })
            .count()
    }

    fn is_chunk_generated(&self, world_id: &WorldId, chunk: ChunkPos) -> bool {
        self.worlds
            .get(world_id)
            .is_some_and(|slot| slot.generated.contains(&(chunk.x, chunk.z)))
    }

    fn loaded_chunks(&self, world_id: &WorldId) -> Vec<ChunkPos> {
        self.worlds
            .get(world_id)
            .map(|slot| slot.world.loaded_chunks())
            .unwrap_or_default()
    }

    fn start_pregen(
        &mut self,
        owner: &ChunkTicketOwner,
        request: PregenRequest,
    ) -> SdkResult<PregenJobId> {
        self.check_owner(owner)?;
        if !self.worlds.contains_key(&request.world) {
            return Err(SdkError::InvalidArgument(format!(
                "chunk world {} is not loaded",
                request.world
            )));
        }
        if request.min.x > request.max.x || request.min.z > request.max.z {
            return Err(SdkError::InvalidArgument(format!(
                "pregen chunk bounds must be ordered: {:?} is not before {:?}",
                request.min, request.max
            )));
        }
        let width = u64::try_from(i64::from(request.max.x) - i64::from(request.min.x) + 1)
            .ok()
            .filter(|width| *width > 0)
            .ok_or_else(|| SdkError::InvalidArgument("pregen area is too large".to_owned()))?;
        let depth = u64::try_from(i64::from(request.max.z) - i64::from(request.min.z) + 1)
            .ok()
            .filter(|depth| *depth > 0)
            .ok_or_else(|| SdkError::InvalidArgument("pregen area is too large".to_owned()))?;
        let total = width
            .checked_mul(depth)
            .ok_or_else(|| SdkError::InvalidArgument("pregen area is too large".to_owned()))?;
        let active = self
            .pregen_jobs
            .values()
            .filter(|job| {
                matches!(
                    &job.status,
                    PregenStatus::Queued | PregenStatus::Running { .. }
                )
            })
            .count();
        if active >= self.config.max_queued_pregen_jobs {
            return Err(SdkError::Schedule(ScheduleError::QueueFull {
                pending: active,
                cap: self.config.max_queued_pregen_jobs,
            }));
        }
        let id = PregenJobId(self.next_pregen_id);
        self.next_pregen_id = self.next_pregen_id.saturating_add(1);
        self.pregen_jobs.insert(
            id,
            PregenJob {
                plugin: owner.plugin_name().to_owned(),
                generation: owner.generation(),
                world: request.world,
                min: request.min,
                width,
                total,
                processed: 0,
                status: PregenStatus::Queued,
            },
        );
        self.pregen_queue.push_back(id);
        Ok(id)
    }

    fn cancel_pregen(&mut self, owner: &ChunkTicketOwner, job: PregenJobId) -> SdkResult<()> {
        self.check_owner(owner)?;
        let remove_from_queue = {
            let Some(entry) = self.pregen_jobs.get_mut(&job) else {
                return Err(SdkError::TaskNotFound(job.0));
            };
            if entry.plugin != owner.plugin_name() || entry.generation != owner.generation() {
                return Err(SdkError::PermissionDenied {
                    node: format!("pregen job {}", job.0),
                });
            }
            if matches!(
                &entry.status,
                PregenStatus::Completed | PregenStatus::Failed(_)
            ) {
                return Err(SdkError::InvalidArgument(format!(
                    "pregen job {} is already finished",
                    job.0
                )));
            }
            if matches!(
                &entry.status,
                PregenStatus::Queued | PregenStatus::Running { .. }
            ) {
                entry.status = PregenStatus::Cancelled;
                true
            } else {
                false
            }
        };
        if remove_from_queue {
            self.pregen_queue.retain(|id| *id != job);
        }
        Ok(())
    }

    fn pregen_status(&self, job: PregenJobId) -> Option<PregenStatus> {
        self.pregen_jobs.get(&job).map(|job| job.status.clone())
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        let tickets = self.revoke_tickets(plugin);
        let job_ids: Vec<PregenJobId> = self
            .pregen_jobs
            .iter()
            .filter(|(_, job)| job.plugin == plugin)
            .map(|(id, _)| *id)
            .collect();
        let jobs = job_ids.len();
        for id in job_ids {
            self.pregen_jobs.remove(&id);
        }
        self.pregen_queue
            .retain(|id| self.pregen_jobs.contains_key(id));
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        tickets + jobs
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;
    use crate::error::ScheduleError;
    use crate::item::MaterialId;
    use crate::spatial::BlockPos;
    use crate::world::BlockState;

    fn world(name: &str) -> WorldId {
        WorldId::new(name).expect("a valid world id")
    }

    fn token(name: &str) -> ChunkTicketOwner {
        ChunkTicketOwner::new(name)
    }

    fn engine_with_overworld() -> (ChunkWorldEngine, ChunkTicketOwner) {
        let mut engine = ChunkWorldEngine::new();
        let owner = token("setup");
        engine
            .create_world(&owner, &world("overworld"), WorldCreateOptions::new())
            .expect("overworld created");
        (engine, owner)
    }

    #[test]
    fn engine_is_send_sync_and_defaults_are_bounded() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ChunkWorldEngine>();
        let config = ChunkWorldConfig::default();
        assert_eq!(
            config.max_tickets_per_plugin,
            DEFAULT_MAX_TICKETS_PER_PLUGIN
        );
        assert_eq!(config.global_ticket_cap, DEFAULT_GLOBAL_TICKET_CAP);
        assert_eq!(config.chunk_gen_tick_budget, DEFAULT_CHUNK_GEN_TICK_BUDGET);
        assert_eq!(
            config.max_queued_pregen_jobs,
            DEFAULT_MAX_QUEUED_PREGEN_JOBS
        );
        assert_eq!(
            config.max_loaded_chunks_per_world,
            DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD
        );
    }

    #[test]
    fn world_uuid_lookup_and_scoped_access() {
        let mut engine = ChunkWorldEngine::new();
        let owner = token("multiverse");
        let uuid = WorldUuid::new(77);
        let options = WorldCreateOptions {
            generator: Some("flat".to_owned()),
            seed: Some(-99),
            uuid: Some(uuid),
            ..WorldCreateOptions::new()
        };
        let created = engine
            .create_world(&owner, &world("creative"), options)
            .expect("world created");
        assert_eq!(created, uuid);
        assert_eq!(engine.world_uuid(&world("creative")), Some(uuid));
        assert_eq!(engine.world_id_by_uuid(&uuid), Some(world("creative")));
        assert_eq!(engine.world_generator(&world("creative")), Some("flat"));
        assert_eq!(engine.world_seed(&world("creative")), Some(-99));

        let mut seen = None;
        assert!(engine.with_world_by_uuid(&uuid, &mut |w| {
            seen = Some(w.id().clone());
        }));
        assert_eq!(seen, Some(world("creative")));
        assert!(!engine.with_world_by_uuid(&WorldUuid::new(78), &mut |_| {}));

        let duplicate = WorldCreateOptions {
            generator: None,
            seed: None,
            uuid: Some(uuid),
            ..WorldCreateOptions::new()
        };
        assert!(matches!(
            engine.create_world(&owner, &world("other"), duplicate),
            Err(SdkError::InvalidArgument(_))
        ));

        let mut state = None;
        assert!(engine.with_world(&world("creative"), &mut |w| {
            let _ = w.set_block(
                BlockPos::new(1, 2, 3),
                BlockState::new(MaterialId::minecraft("stone").expect("material")),
            );
            state = Some(w.get_block(BlockPos::new(1, 2, 3)).material);
        }));
        assert_eq!(
            state,
            Some(MaterialId::minecraft("stone").expect("material"))
        );
    }

    #[test]
    fn create_load_unload_delete_lifecycle_preserves_metadata_and_state() -> SdkResult<()> {
        let mut engine = ChunkWorldEngine::new();
        let owner = token("multiverse");
        let overworld = world("overworld");
        let creative = world("creative");
        let uuid = engine.create_world(&owner, &overworld, WorldCreateOptions::new())?;
        assert_eq!(engine.world_uuid(&overworld), Some(uuid));

        let creative_uuid = engine.create_world(
            &owner,
            &creative,
            WorldCreateOptions {
                generator: Some("void".to_owned()),
                seed: Some(1234),
                uuid: None,
                ..WorldCreateOptions::new()
            },
        )?;
        assert!(matches!(
            engine.create_world(&owner, &creative, WorldCreateOptions::new()),
            Err(SdkError::InvalidArgument(_))
        ));
        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        assert!(engine.with_world(&creative, &mut |w| {
            let _ = w.set_block(BlockPos::new(0, 64, 0), stone.clone());
        }));

        assert!(engine.unload_world(&owner, &creative)?);
        assert!(!engine.is_world_loaded(&creative));
        assert_eq!(engine.world_uuid(&creative), None);
        assert_eq!(engine.stored_world_ids(), vec![creative.clone()]);
        assert_eq!(engine.world_generator(&creative), Some("void"));
        assert_eq!(engine.world_seed(&creative), Some(1234));
        assert!(!engine.unload_world(&owner, &creative)?);
        assert!(matches!(
            engine.create_world(&owner, &creative, WorldCreateOptions::new()),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.load_world(&owner, &overworld),
            Err(SdkError::InvalidArgument(_))
        ));

        let reloaded = engine.load_world(&owner, &creative)?;
        assert_eq!(reloaded, creative_uuid);
        assert!(engine.is_world_loaded(&creative));
        assert_eq!(engine.world_generator(&creative), Some("void"));
        assert_eq!(engine.world_seed(&creative), Some(1234));
        let mut block = None;
        assert!(engine.with_world(&creative, &mut |w| {
            block = Some(w.get_block(BlockPos::new(0, 64, 0)));
        }));
        assert_eq!(block, Some(stone));

        assert!(!engine.unload_world(&owner, &overworld)?);
        assert!(matches!(
            engine.delete_world(&owner, &overworld),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(engine.delete_world(&owner, &creative)?);
        assert!(!engine.is_world_loaded(&creative));
        assert!(!engine.delete_world(&owner, &creative)?);
        assert!(!engine.unload_world(&owner, &creative)?);
        assert!(matches!(
            engine.load_world(&owner, &creative),
            Err(SdkError::InvalidArgument(_))
        ));

        engine.create_world(&owner, &world("temp"), WorldCreateOptions::new())?;
        assert!(engine.unload_world(&owner, &world("temp"))?);
        assert!(engine.delete_world(&owner, &world("temp"))?);
        assert!(engine.stored_world_ids().is_empty());

        let missing = world("missing");
        assert!(matches!(
            engine.load_world(&owner, &missing),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(
            engine
                .create_world(&owner, &missing, WorldCreateOptions::new())
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn unload_world_evacuates_players_and_cancels_world_resources() -> SdkResult<()> {
        let (mut engine, owner) = engine_with_overworld();
        let overworld = world("overworld");
        let creative = world("creative");
        engine.create_world(&owner, &creative, WorldCreateOptions::new())?;

        let player_a = PlayerId(1);
        let player_b = PlayerId(2);
        let creative_loc = Location::new(creative.clone(), 10.0, 70.0, 20.0, 0.0, 0.0);
        let overworld_loc = Location::new(overworld.clone(), 1.0, 64.0, 2.0, 0.0, 0.0);
        engine.add_player(player_a, creative_loc);
        engine.add_player(player_b, overworld_loc.clone());
        let ticket = engine.add_chunk_ticket(&owner, &creative, ChunkPos::new(0, 0))?;
        let job = engine.start_pregen(
            &owner,
            PregenRequest::new(creative.clone(), ChunkPos::new(0, 0), ChunkPos::new(2, 0))?,
        )?;
        assert_eq!(engine.ticket_count(&owner), 1);

        assert!(engine.unload_world(&owner, &creative)?);
        assert_eq!(engine.evacuated_player_count(), 1);
        assert_eq!(
            engine.player_location(player_a).map(|l| &l.world),
            Some(&overworld)
        );
        assert_eq!(engine.player_location(player_b), Some(&overworld_loc));
        assert!(engine.players_in_world(&creative).is_empty());
        assert_eq!(engine.ticket_count(&owner), 0);
        assert!(engine.loaded_chunks(&creative).is_empty());
        assert_eq!(engine.pregen_status(job), Some(PregenStatus::Cancelled));
        assert!(matches!(
            engine.remove_chunk_ticket(&owner, ticket),
            Err(SdkError::InvalidArgument(_))
        ));

        let lonely = world("lonely");
        engine.delete_world(&owner, &lonely)?;
        let mut solo = ChunkWorldEngine::new();
        let solo_owner = token("multiverse");
        solo.create_world(&solo_owner, &lonely, WorldCreateOptions::new())?;
        let p = PlayerId(9);
        solo.add_player(p, Location::new(lonely.clone(), 0.0, 64.0, 0.0, 0.0, 0.0));
        assert!(matches!(
            solo.unload_world(&solo_owner, &lonely),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(solo.is_world_loaded(&lonely));
        assert_eq!(solo.player_location(p).map(|l| &l.world), Some(&lonely));
        assert!(matches!(
            solo.delete_world(&solo_owner, &lonely),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(solo.is_world_loaded(&lonely));

        solo.create_world(&solo_owner, &overworld, WorldCreateOptions::new())?;
        assert!(solo.delete_world(&solo_owner, &lonely)?);
        assert_eq!(solo.player_location(p).map(|l| &l.world), Some(&overworld));
        assert_eq!(solo.evacuated_player_count(), 1);
        Ok(())
    }

    #[test]
    fn tickets_are_owner_bound_and_unload_only_when_released() -> SdkResult<()> {
        let (mut engine, owner) = engine_with_overworld();
        let other = token("other");
        let overworld = world("overworld");
        let chunk = ChunkPos::new(3, -2);

        let first = engine.add_chunk_ticket(&owner, &overworld, chunk)?;
        let second = engine.add_chunk_ticket(&owner, &overworld, chunk)?;
        assert_eq!(engine.ticket_count(&owner), 2);
        assert!(engine.is_chunk_generated(&overworld, chunk));
        assert_eq!(engine.loaded_chunks(&overworld), vec![chunk]);

        assert!(matches!(
            engine.remove_chunk_ticket(&other, first),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert_eq!(engine.ticket_count(&owner), 2);

        engine.remove_chunk_ticket(&owner, first)?;
        assert_eq!(engine.loaded_chunks(&overworld), vec![chunk]);
        engine.remove_chunk_ticket(&owner, second)?;
        assert!(engine.loaded_chunks(&overworld).is_empty());
        assert!(engine.is_chunk_generated(&overworld, chunk));
        assert!(matches!(
            engine.remove_chunk_ticket(&owner, second),
            Err(SdkError::InvalidArgument(_))
        ));

        assert!(matches!(
            engine.add_chunk_ticket(&owner, &world("missing"), chunk),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn ticket_quotas_enforce_per_plugin_then_global_caps() -> SdkResult<()> {
        let config = ChunkWorldConfig {
            max_tickets_per_plugin: 2,
            global_ticket_cap: 3,
            max_loaded_chunks_per_world: 16,
            ..ChunkWorldConfig::default()
        };
        let mut engine = ChunkWorldEngine::with_config(config);
        let alpha = token("alpha");
        let alpha_fresh_generation = token("alpha");
        let beta = token("beta");
        let overworld = world("overworld");
        engine.create_world(&alpha, &overworld, WorldCreateOptions::new())?;

        engine.add_chunk_ticket(&alpha, &overworld, ChunkPos::new(0, 0))?;
        engine.add_chunk_ticket(&alpha, &overworld, ChunkPos::new(1, 0))?;
        assert!(matches!(
            engine.add_chunk_ticket(&alpha, &overworld, ChunkPos::new(2, 0)),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.add_chunk_ticket(&alpha_fresh_generation, &overworld, ChunkPos::new(2, 0)),
            Err(SdkError::InvalidArgument(_))
        ));

        let beta_ticket = engine.add_chunk_ticket(&beta, &overworld, ChunkPos::new(3, 0))?;
        assert!(matches!(
            engine.add_chunk_ticket(&beta, &overworld, ChunkPos::new(4, 0)),
            Err(SdkError::InvalidArgument(_))
        ));
        engine.remove_chunk_ticket(&beta, beta_ticket)?;
        engine.add_chunk_ticket(&beta, &overworld, ChunkPos::new(4, 0))?;
        assert_eq!(engine.ticket_count(&alpha), 2);
        assert_eq!(engine.ticket_count(&beta), 1);
        assert_eq!(engine.loaded_chunks(&overworld).len(), 3);
        Ok(())
    }

    #[test]
    fn revoke_tickets_by_name_spans_generations_and_cleanup_revokes_owner() -> SdkResult<()> {
        let (mut engine, _) = engine_with_overworld();
        let alpha_old = token("alpha");
        let alpha_new = token("alpha");
        let beta = token("beta");
        let overworld = world("overworld");

        engine.add_chunk_ticket(&alpha_old, &overworld, ChunkPos::new(0, 0))?;
        engine.add_chunk_ticket(&alpha_new, &overworld, ChunkPos::new(1, 0))?;
        engine.add_chunk_ticket(&beta, &overworld, ChunkPos::new(2, 0))?;
        assert_eq!(engine.revoke_tickets("alpha"), 2);
        assert_eq!(engine.ticket_count(&alpha_old), 0);
        assert_eq!(engine.ticket_count(&alpha_new), 0);
        assert_eq!(engine.ticket_count(&beta), 1);
        assert_eq!(engine.loaded_chunks(&overworld), vec![ChunkPos::new(2, 0)]);

        let job = engine.start_pregen(
            &alpha_new,
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(1, 0))?,
        )?;
        engine.add_chunk_ticket(&alpha_new, &overworld, ChunkPos::new(3, 0))?;
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "alpha"), 2);
        assert_eq!(engine.pregen_status(job), None);
        assert_eq!(engine.ticket_count(&alpha_new), 0);
        assert_eq!(engine.ticket_count(&beta), 1);

        assert!(matches!(
            engine.add_chunk_ticket(&alpha_new, &overworld, ChunkPos::new(4, 0)),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.cancel_pregen(&alpha_new, job),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let fresh = token("alpha");
        engine.add_chunk_ticket(&fresh, &overworld, ChunkPos::new(4, 0))?;
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "alpha"), 1);
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "alpha"), 0);
        Ok(())
    }

    #[test]
    fn pregen_enforces_hard_tick_budget_and_completes() -> SdkResult<()> {
        let config = ChunkWorldConfig {
            chunk_gen_tick_budget: 3,
            ..ChunkWorldConfig::default()
        };
        let mut engine = ChunkWorldEngine::with_config(config);
        let owner = token("chunky");
        let overworld = world("overworld");
        engine.create_world(&owner, &overworld, WorldCreateOptions::new())?;

        let request =
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(1, 2))?;
        let job = engine.start_pregen(&owner, request)?;
        assert_eq!(engine.pregen_status(job), Some(PregenStatus::Queued));

        let first = engine.tick_pregen();
        assert_eq!(first.budget, 3);
        assert_eq!(first.processed, 3);
        assert!(!first.preempted);
        assert!(first.completed_jobs.is_empty());
        assert_eq!(
            engine.pregen_status(job),
            Some(PregenStatus::Running {
                processed: 3,
                total: 6
            })
        );

        let second = engine.tick_pregen();
        assert_eq!(second.processed, 3);
        assert_eq!(second.completed_jobs, vec![job]);
        assert_eq!(engine.pregen_status(job), Some(PregenStatus::Completed));
        assert!(engine.loaded_chunks(&overworld).is_empty());
        for x in 0..=1 {
            for z in 0..=2 {
                assert!(engine.is_chunk_generated(&overworld, ChunkPos::new(x, z)));
            }
        }

        let third = engine.tick_pregen();
        assert_eq!(third.processed, 0);
        assert!(matches!(
            engine.cancel_pregen(&owner, job),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.pregen_status(PregenJobId(999)), None);
        Ok(())
    }

    #[test]
    fn pregen_player_loads_strictly_preempt_and_generate_loaded_chunks() -> SdkResult<()> {
        let config = ChunkWorldConfig {
            chunk_gen_tick_budget: 2,
            max_loaded_chunks_per_world: 4,
            ..ChunkWorldConfig::default()
        };
        let mut engine = ChunkWorldEngine::with_config(config);
        let owner = token("chunky");
        let overworld = world("overworld");
        engine.create_world(&owner, &overworld, WorldCreateOptions::new())?;

        let job = engine.start_pregen(
            &owner,
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(3, 0))?,
        )?;
        assert_eq!(engine.tick_pregen().processed, 2);

        engine.load_chunk_for_player(&overworld, ChunkPos::new(2, 0))?;
        assert!(
            engine
                .loaded_chunks(&overworld)
                .contains(&ChunkPos::new(2, 0))
        );
        assert!(engine.is_chunk_generated(&overworld, ChunkPos::new(2, 0)));
        let preempted = engine.tick_pregen();
        assert!(preempted.preempted);
        assert_eq!(preempted.player_loads, 1);
        assert_eq!(preempted.processed, 0);
        assert_eq!(
            engine.pregen_status(job),
            Some(PregenStatus::Running {
                processed: 2,
                total: 4
            })
        );

        let resumed = engine.tick_pregen();
        assert!(!resumed.preempted);
        assert_eq!(resumed.processed, 2);
        assert_eq!(resumed.completed_jobs, vec![job]);
        assert_eq!(engine.pregen_status(job), Some(PregenStatus::Completed));
        assert!(
            engine
                .loaded_chunks(&overworld)
                .contains(&ChunkPos::new(2, 0))
        );
        Ok(())
    }

    #[test]
    fn pregen_queue_is_bounded_and_jobs_are_owner_bound_and_cancellable() -> SdkResult<()> {
        let config = ChunkWorldConfig {
            max_queued_pregen_jobs: 2,
            chunk_gen_tick_budget: 1,
            ..ChunkWorldConfig::default()
        };
        let mut engine = ChunkWorldEngine::with_config(config);
        let owner = token("chunky");
        let other = token("other");
        let overworld = world("overworld");
        engine.create_world(&owner, &overworld, WorldCreateOptions::new())?;

        let make = || {
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(1, 0))
                .expect("valid request")
        };
        let first = engine.start_pregen(&owner, make())?;
        let second = engine.start_pregen(&owner, make())?;
        assert!(matches!(
            engine.start_pregen(&owner, make()),
            Err(SdkError::Schedule(ScheduleError::QueueFull {
                pending: 2,
                cap: 2
            }))
        ));
        assert!(matches!(
            engine.cancel_pregen(&other, first),
            Err(SdkError::PermissionDenied { .. })
        ));
        assert!(matches!(
            engine.cancel_pregen(&owner, PregenJobId(123)),
            Err(SdkError::TaskNotFound(123))
        ));

        engine.cancel_pregen(&owner, first)?;
        assert_eq!(engine.pregen_status(first), Some(PregenStatus::Cancelled));
        assert!(matches!(engine.cancel_pregen(&owner, first), Ok(())));
        let tick = engine.tick_pregen();
        assert_eq!(tick.processed, 1);
        assert_eq!(
            engine.pregen_status(second),
            Some(PregenStatus::Running {
                processed: 1,
                total: 2
            })
        );
        let third = engine.start_pregen(&owner, make())?;
        assert_eq!(engine.tick_pregen().completed_jobs, vec![second]);
        assert_eq!(engine.pregen_status(third), Some(PregenStatus::Queued));
        assert!(matches!(
            engine.cancel_pregen(&owner, second),
            Err(SdkError::InvalidArgument(_))
        ));
        let third_start = engine.tick_pregen();
        assert!(third_start.completed_jobs.is_empty());
        assert_eq!(
            engine.pregen_status(third),
            Some(PregenStatus::Running {
                processed: 1,
                total: 2
            })
        );
        assert_eq!(engine.tick_pregen().completed_jobs, vec![third]);
        Ok(())
    }

    #[test]
    fn loaded_chunk_cap_evicts_unpinned_and_stalls_pregen() -> SdkResult<()> {
        let config = ChunkWorldConfig {
            max_loaded_chunks_per_world: 2,
            chunk_gen_tick_budget: 8,
            max_tickets_per_plugin: 8,
            ..ChunkWorldConfig::default()
        };
        let mut engine = ChunkWorldEngine::with_config(config);
        let owner = token("chunky");
        let overworld = world("overworld");
        engine.create_world(&owner, &overworld, WorldCreateOptions::new())?;

        let pinned_a = engine.add_chunk_ticket(&owner, &overworld, ChunkPos::new(10, 0))?;
        let pinned_b = engine.add_chunk_ticket(&owner, &overworld, ChunkPos::new(11, 0))?;
        let job = engine.start_pregen(
            &owner,
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(3, 0))?,
        )?;
        let stalled = engine.tick_pregen();
        assert!(stalled.stalled_by_memory_cap);
        assert_eq!(stalled.processed, 0);
        assert_eq!(engine.pregen_status(job), Some(PregenStatus::Queued));
        assert!(matches!(
            engine.load_chunk_for_player(&overworld, ChunkPos::new(20, 0)),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(engine.loaded_chunks(&overworld).len(), 2);

        engine.remove_chunk_ticket(&owner, pinned_a)?;
        assert_eq!(engine.loaded_chunks(&overworld), vec![ChunkPos::new(11, 0)]);
        let finished = engine.tick_pregen();
        assert!(!finished.stalled_by_memory_cap);
        assert_eq!(finished.processed, 4);
        assert_eq!(finished.completed_jobs, vec![job]);
        assert_eq!(engine.loaded_chunks(&overworld), vec![ChunkPos::new(11, 0)]);

        engine.load_chunk_for_player(&overworld, ChunkPos::new(20, 0))?;
        assert_eq!(engine.loaded_chunks(&overworld).len(), 2);
        engine.load_chunk_for_player(&overworld, ChunkPos::new(21, 0))?;
        assert_eq!(engine.loaded_chunks(&overworld).len(), 2);
        assert_eq!(
            engine.loaded_chunks(&overworld),
            vec![ChunkPos::new(11, 0), ChunkPos::new(21, 0)]
        );
        assert!(
            !engine
                .loaded_chunks(&overworld)
                .contains(&ChunkPos::new(20, 0))
        );

        let ticket_c = engine.add_chunk_ticket(&owner, &overworld, ChunkPos::new(30, 0))?;
        let loaded = engine.loaded_chunks(&overworld);
        assert_eq!(loaded.len(), 2);
        assert!(loaded.contains(&ChunkPos::new(30, 0)));
        assert!(loaded.contains(&ChunkPos::new(11, 0)));
        engine.remove_chunk_ticket(&owner, pinned_b)?;
        engine.remove_chunk_ticket(&owner, ticket_c)?;
        assert!(engine.loaded_chunks(&overworld).is_empty());
        Ok(())
    }

    #[test]
    fn pregen_validates_request_world_and_bounds() -> SdkResult<()> {
        let (mut engine, owner) = engine_with_overworld();
        let overworld = world("overworld");
        assert!(matches!(
            engine.start_pregen(
                &owner,
                PregenRequest::new(world("missing"), ChunkPos::new(0, 0), ChunkPos::new(1, 1))?
            ),
            Err(SdkError::InvalidArgument(_))
        ));
        let mut request =
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(1, 1))?;
        request.max.x = -1;
        assert!(matches!(
            engine.start_pregen(&owner, request),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            PregenRequest::new(overworld, ChunkPos::new(2, 0), ChunkPos::new(1, 0)),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn cleanup_plugin_revokes_jobs_and_tickets_across_generations() -> SdkResult<()> {
        let (mut engine, _) = engine_with_overworld();
        let alpha_a = token("alpha");
        let alpha_b = token("alpha");
        let overworld = world("overworld");
        engine.add_chunk_ticket(&alpha_a, &overworld, ChunkPos::new(0, 0))?;
        let job_a = engine.start_pregen(
            &alpha_a,
            PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(0, 0))?,
        )?;
        let job_b = engine.start_pregen(
            &alpha_b,
            PregenRequest::new(overworld.clone(), ChunkPos::new(1, 0), ChunkPos::new(1, 0))?,
        )?;
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "alpha"), 3);
        assert_eq!(engine.pregen_status(job_a), None);
        assert_eq!(engine.pregen_status(job_b), None);
        assert!(engine.loaded_chunks(&overworld).is_empty());
        assert!(matches!(
            engine.start_pregen(
                &alpha_a,
                PregenRequest::new(overworld.clone(), ChunkPos::new(0, 0), ChunkPos::new(0, 0))?
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(engine.tick_pregen().completed_jobs.is_empty());
        Ok(())
    }
}
