//! Reference implementation of the [`BatchHost`] capability.
//!
//! The seam lives in [`crate::capabilities`]; this module is the concrete engine a host wires its
//! `batch_host` accessor to. [`ReferenceBatchHost`] is the SDK's own host: a [`LiveServerHost`]
//! plus one lease registry, used by the batch tests and available to embedders that want the exact
//! semantics the page specifies.
//!
//! # What this module guarantees
//!
//! 1. **Staged, then committed.** [`BatchHandle::set_block`] writes a handle-local flat buffer;
//!    only [`BatchHost::flush_batch`] touches the world, and it applies every write or none.
//! 2. **Panic-safe.** A panic anywhere between the first captured read and the last install write
//!    rolls the world back to the states captured before the flush; if the rollback itself panics
//!    the host is poisoned and refuses every later batch instead of claiming a world it cannot
//!    verify.
//! 3. **The host owns identity.** The handle is a trait a plugin can implement, so the flush never
//!    reads `handle.region()` for bounds or `handle.take_blocks()` for content. It identifies its
//!    own handle by the address of the region it recorded at `open_batch`, then uses that record
//!    for the region, the options, and the staged buffer. A forged handle is refused, and a record
//!    whose staging somehow holds an out-of-region write is refused before a byte is written.
//! 4. **Refused, not ordered.** Overlapping regions are refused at open and re-checked at flush;
//!    owner mismatch is `PermissionDenied`; a poisoned host is `Unsupported`; a flush inside a
//!    dispatch is refused and consumes the handle, exactly as the seam's `Box<dyn BatchHandle>`
//!    signature implies.
//!
//! # Documented limits
//!
//! This record cannot drop a block entity: the SDK `World` surface has no way to remove one, so
//! `BatchOptions::replace_block_entities` is refused with `SdkError::Unsupported` instead of
//! silently keeping data the caller asked to replace. The live fork host implements replacement.
//! A batch writes block states only: not a transaction across containers, inventories, or economy.

use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use crate::capabilities::{
    BatchHandle, BatchHost, BatchOptions, BatchOwner, BatchRegion, BatchReport, HostTeardownToken,
};
use crate::error::{SdkError, SdkResult};
use crate::event::{BatchDiff, BatchEvent, dispatch_batch};
use crate::identity::WorldId;
use crate::live_host::LiveServerHost;
use crate::plugin::owner_generation_ceiling;
use crate::server::ServerContext;
use crate::spatial::{BlockPos, ChunkPos};
use crate::world::{BlockState, World};

/// Default cap on distinct staged positions for a batch that opted out of naming one.
pub const DEFAULT_MAX_ENTRIES: usize = 2_097_152;

/// An axis span must stay strictly below this, so three region-local coordinates plus their
/// orientation fix in one `u64`.
pub const MAX_REGION_AXIS_SPAN: i64 = 1 << 21;

/// Largest block count one region may cover, bounding the reservation and the packed math.
pub const MAX_REGION_VOLUME: i64 = 1 << 28;

/// Whether this record can drop an existing block entity. It cannot: see the module docs.
const REPLACES_BLOCK_ENTITIES: bool = false;

/// Region-local position packed as one ordered `u64`: `y` high, then `z`, then `x`.
///
/// The order is the event order, so sorting staged writes by this value yields ascending
/// `(y, z, x)` without unpacking anything.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PackedPos(u64);

impl PackedPos {
    const AXIS_BITS: u32 = 21;
    const AXIS_MASK: u64 = (1 << Self::AXIS_BITS) - 1;

    fn pack(region: &BatchRegion, pos: BlockPos) -> Self {
        let min = region.bounds().min();
        let dx = (pos.x - min.x) as u64 & Self::AXIS_MASK;
        let dz = (pos.z - min.z) as u64 & Self::AXIS_MASK;
        let dy = (pos.y - min.y) as u64 & Self::AXIS_MASK;
        Self(dx | (dz << Self::AXIS_BITS) | (dy << (Self::AXIS_BITS * 2)))
    }

    fn unpack(self, region: &BatchRegion) -> BlockPos {
        let min = region.bounds().min();
        let dx = (self.0 & Self::AXIS_MASK) as i32;
        let dz = ((self.0 >> Self::AXIS_BITS) & Self::AXIS_MASK) as i32;
        let dy = ((self.0 >> (Self::AXIS_BITS * 2)) & Self::AXIS_MASK) as i32;
        BlockPos::new(min.x + dx, min.y + dy, min.z + dz)
    }
}

/// One staged write: packed position plus an index into the interned state table.
///
/// Deliberately 16 bytes and free of owned text: the interning table is the only place a
/// [`BlockState`] lives, so a million distinct positions do not carry a million state clones.
#[derive(Copy, Clone, Debug)]
pub(crate) struct StagedWrite {
    pos: PackedPos,
    state: u32,
}

/// The handle-local staging buffer.
#[derive(Default)]
struct Buffer {
    writes: Vec<StagedWrite>,
    slots: HashMap<u64, u32>,
    states: Vec<BlockState>,
}

impl Buffer {
    fn intern(&mut self, state: &BlockState) -> u32 {
        if let Some(index) = self.states.iter().position(|known| known == state) {
            return index as u32;
        }
        self.states.push(state.clone());
        (self.states.len() - 1) as u32
    }
}

/// The record `open_batch` writes: owner, region, options, and where the staging lives.
///
/// The registry holds a [`Weak`] so dropping an unflushed handle frees its region with no `Drop`
/// work on the hot path; a surviving handle keeps the record alive through its own `Arc`.
struct Lease {
    owner: Arc<str>,
    region: BatchRegion,
    options: BatchOptions,
    max_entries: usize,
    buffer: Mutex<Buffer>,
    revoked: AtomicBool,
}

impl Lease {
    fn lock(&self) -> MutexGuard<'_, Buffer> {
        self.buffer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stage(&self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
        if self.revoked.load(Ordering::SeqCst) {
            return Err(SdkError::PluginError(format!(
                "batch of '{}' was revoked; its staging no longer applies",
                self.owner
            )));
        }
        if !self.region.contains(pos) {
            return Err(SdkError::InvalidArgument(format!(
                "{pos:?} is outside the batch region {:?}",
                self.region.bounds()
            )));
        }
        let packed = PackedPos::pack(&self.region, pos);
        let mut buffer = self.lock();
        let state = buffer.intern(&state);
        if let Some(&slot) = buffer.slots.get(&packed.0) {
            buffer.writes[slot as usize].state = state;
            return Ok(());
        }
        if buffer.writes.len() >= self.max_entries {
            return Err(SdkError::InvalidArgument(format!(
                "batch entry cap {} reached; a batch stages distinct positions only",
                self.max_entries
            )));
        }
        let slot = buffer.writes.len() as u32;
        buffer.slots.insert(packed.0, slot);
        buffer.writes.push(StagedWrite { pos: packed, state });
        Ok(())
    }
}

/// The concrete handle [`ReferenceBatchHost`] hands out and re-identifies at flush.
pub(crate) struct BatchHandleImpl {
    lease: Arc<Lease>,
}

impl BatchHandle for BatchHandleImpl {
    fn region(&self) -> &BatchRegion {
        &self.lease.region
    }

    fn len(&self) -> usize {
        self.lease.lock().writes.len()
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
        self.lease.stage(pos, state)
    }

    fn take_blocks(self: Box<Self>) -> Vec<(BlockPos, BlockState)> {
        let buffer = std::mem::take(&mut *self.lease.lock());
        buffer
            .writes
            .iter()
            .map(|write| {
                let pos = write.pos.unpack(&self.lease.region);
                (pos, buffer.states[write.state as usize].clone())
            })
            .collect()
    }
}

/// One kept change of the capture phase.
struct Capture {
    pos: BlockPos,
    old: BlockState,
    /// Index into the lease's interned state table.
    new_state: u32,
}

#[derive(Default)]
struct EngineState {
    leases: Vec<Weak<Lease>>,
    poisoned: bool,
    revoked_before: BTreeMap<String, u64>,
}

impl EngineState {
    fn owner_revoked(&self, owner: &BatchOwner) -> bool {
        self.revoked_before
            .get(owner.plugin())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
    }
}

/// The lease registry and the five flush phases, shared by every reference host instance.
#[derive(Default)]
pub(crate) struct BatchEngine {
    state: Mutex<EngineState>,
}

impl BatchEngine {
    fn lock(&self) -> MutexGuard<'_, EngineState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn prune(state: &mut EngineState) {
        state.leases.retain(|lease| lease.strong_count() > 0);
    }

    fn live(state: &EngineState) -> impl Iterator<Item = Arc<Lease>> + '_ {
        state.leases.iter().filter_map(Weak::upgrade)
    }

    pub(crate) fn open(
        &self,
        ctx: &mut dyn ServerContext,
        owner: &BatchOwner,
        region: BatchRegion,
        options: BatchOptions,
    ) -> SdkResult<Box<dyn BatchHandle>> {
        if self.lock().poisoned {
            return Err(SdkError::Unsupported(
                "this host's last batch could not be rolled back; batches are refused".to_owned(),
            ));
        }
        if self.lock().owner_revoked(owner) {
            return Err(SdkError::PluginError(format!(
                "owner token of '{}' was revoked",
                owner.plugin_name()
            )));
        }
        validate_region(&region)?;
        {
            let mut state = self.lock();
            Self::prune(&mut state);
            for lease in Self::live(&state) {
                if !lease.revoked.load(Ordering::SeqCst) && lease.region.overlaps(&region) {
                    return Err(SdkError::InvalidArgument(format!(
                        "batch region {:?} overlaps a live batch of '{}' in {}",
                        region.bounds(),
                        lease.owner,
                        region.world()
                    )));
                }
            }
        }
        if !ctx.with_world(region.world(), &mut |_| {}) {
            return Err(SdkError::InvalidArgument(format!(
                "batch world {} is not loaded",
                region.world()
            )));
        }
        let max_entries = options.max_entries.unwrap_or(DEFAULT_MAX_ENTRIES);
        let lease = Arc::new(Lease {
            owner: Arc::from(owner.plugin_name()),
            region,
            options,
            max_entries,
            buffer: Mutex::new(Buffer::default()),
            revoked: AtomicBool::new(false),
        });
        {
            let mut state = self.lock();
            if state.poisoned {
                return Err(SdkError::Unsupported(
                    "this host's last batch could not be rolled back; batches are refused"
                        .to_owned(),
                ));
            }
            Self::prune(&mut state);
            for other in Self::live(&state) {
                if !other.revoked.load(Ordering::SeqCst) && other.region.overlaps(&lease.region) {
                    return Err(SdkError::InvalidArgument(format!(
                        "batch region {:?} overlaps a live batch of '{}' in {}",
                        lease.region.bounds(),
                        other.owner,
                        lease.region.world()
                    )));
                }
            }
            state.leases.push(Arc::downgrade(&lease));
        }
        Ok(Box::new(BatchHandleImpl { lease }))
    }

    pub(crate) fn flush(
        &self,
        ctx: &mut dyn ServerContext,
        owner: &BatchOwner,
        batch: Box<dyn BatchHandle>,
    ) -> SdkResult<BatchReport> {
        let started = Instant::now();
        if self.lock().poisoned {
            return Err(SdkError::Unsupported(
                "this host's last batch could not be rolled back; batches are refused".to_owned(),
            ));
        }
        if self.lock().owner_revoked(owner) {
            return Err(SdkError::PluginError(format!(
                "owner token of '{}' was revoked",
                owner.plugin_name()
            )));
        }
        // Reentrancy first: the landed seam consumes the handle either way, so the staging is
        // released with this refusal. A caller that cannot lose it checks `dispatch_depth` first.
        let depth = ctx.dispatch_depth();
        if depth > 0 {
            return Err(SdkError::PluginError(format!(
                "batch flush refused inside an event dispatch (depth {depth}); schedule it for the next server slot"
            )));
        }

        // Identify the host's own handle by the address of the region it recorded at open. A
        // plugin can implement `BatchHandle`, but it cannot produce a reference into a live lease.
        let recorded = match catch_unwind(AssertUnwindSafe(|| batch.region() as *const BatchRegion))
        {
            Ok(recorded) => recorded,
            Err(_) => {
                // Foreign plugin code: disposing of its staging calls `take_blocks`, which is plugin
                // code too, so contain a panic there instead of unwinding through the host.
                let _ = catch_unwind(AssertUnwindSafe(move || batch.take_blocks()));
                return Err(SdkError::InvalidArgument(
                    "this handle was not opened by this host; nothing was staged or written"
                        .to_owned(),
                ));
            }
        };
        let lease = {
            let state = self.lock();
            Self::live(&state).find(|lease| std::ptr::eq(&lease.region, recorded))
        };
        let Some(lease) = lease else {
            // Foreign plugin code: disposing of its staging calls `take_blocks`, which is plugin
            // code too, so contain a panic there instead of unwinding through the host.
            let _ = catch_unwind(AssertUnwindSafe(move || batch.take_blocks()));
            return Err(SdkError::InvalidArgument(
                "this handle was not opened by this host; nothing was staged or written".to_owned(),
            ));
        };
        drop(batch);

        if lease.owner.as_ref() != owner.plugin_name() {
            return Err(SdkError::PermissionDenied {
                node: format!(
                    "batch of '{}' cannot be flushed by '{}'",
                    lease.owner,
                    owner.plugin_name()
                ),
            });
        }
        if lease.revoked.load(Ordering::SeqCst) {
            return Err(SdkError::PluginError(format!(
                "batch of '{}' was revoked before it flushed",
                lease.owner
            )));
        }
        {
            let state = self.lock();
            for other in Self::live(&state) {
                if !std::ptr::eq(&other.region, &lease.region)
                    && !other.revoked.load(Ordering::SeqCst)
                    && other.region.overlaps(&lease.region)
                {
                    return Err(SdkError::InvalidArgument(format!(
                        "batch region {:?} overlaps a live batch of '{}'",
                        lease.region.bounds(),
                        other.owner
                    )));
                }
            }
        }

        // Region re-validation from the record, in release builds too. Staging outside the region
        // can only come from a host bug, and is refused rather than clamped.
        let staged = lease.lock().writes.clone();
        for write in &staged {
            let pos = write.pos.unpack(&lease.region);
            if !lease.region.contains(pos) {
                return Err(SdkError::InvalidArgument(format!(
                    "staged write {pos:?} is outside the region {:?} recorded at open",
                    lease.region.bounds()
                )));
            }
        }

        // Phase 1: capture. Reads the world and drops positions whose write changes nothing.
        let world_id = lease.region.world().clone();
        let mut captured: Vec<Capture> = Vec::with_capacity(staged.len());
        let mut unchanged = 0usize;
        let mut block_entities = 0usize;
        let mut loaded: HashMap<(i32, i32), bool> = HashMap::new();
        let mut failure: Option<SdkError> = None;
        {
            let buffer = lease.lock();
            let ran = ctx.with_world(&world_id, &mut |world| {
                for write in &staged {
                    let pos = write.pos.unpack(&lease.region);
                    let chunk = (pos.x >> 4, pos.z >> 4);
                    let is_loaded = *loaded
                        .entry(chunk)
                        .or_insert_with(|| world.is_chunk_loaded(ChunkPos::new(chunk.0, chunk.1)));
                    if !is_loaded {
                        failure = Some(SdkError::PluginError(format!(
                            "batch touches {pos:?} in unloaded chunk {:?}",
                            ChunkPos::new(chunk.0, chunk.1)
                        )));
                        return;
                    }
                    let new_state = &buffer.states[write.state as usize];
                    let old = world.get_block(pos);
                    if &old == new_state {
                        unchanged += 1;
                        continue;
                    }
                    let mut has_entity = false;
                    world.with_block_entity(pos, &mut |_| has_entity = true);
                    if has_entity {
                        if !lease.options.replace_block_entities {
                            failure = Some(SdkError::PluginError(format!(
                                "staged position {pos:?} holds a block entity; open with replace_block_entities to drop it"
                            )));
                            return;
                        }
                        if !REPLACES_BLOCK_ENTITIES {
                            failure = Some(SdkError::Unsupported(format!(
                                "this host cannot replace the block entity at {pos:?}"
                            )));
                            return;
                        }
                        block_entities += 1;
                    }
                    captured.push(Capture {
                        pos,
                        old,
                        new_state: write.state,
                    });
                }
            });
            if !ran {
                failure = Some(SdkError::InvalidArgument(format!(
                    "batch world {world_id} was unloaded before capture"
                )));
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }

        // Phase 2: veto. The diff exists only when someone can look at it, and an empty or
        // all-unchanged batch dispatches nothing at all.
        if !captured.is_empty() && ctx.event_bus().has_batch_listeners() {
            let diff = build_diff(&captured, &lease.lock().states);
            let mut event = BatchEvent::new(
                world_id.clone(),
                lease.region.clone(),
                &lease.owner,
                Arc::new(diff),
            );
            dispatch_batch(ctx, &mut event, lease.options.per_block_veto)?;
        }
        if lease.revoked.load(Ordering::SeqCst) {
            return Err(SdkError::PluginError(format!(
                "batch of '{}' was revoked before it flushed",
                lease.owner
            )));
        }

        // Phases 3 and 4: build the journal and install, in one infallible loop by construction.
        let buffer_states = lease.lock().states.clone();
        let mut journal: Vec<(BlockPos, BlockState)> = Vec::with_capacity(captured.len());
        let mut install_error: Option<SdkError> = None;
        let install = catch_unwind(AssertUnwindSafe(|| {
            let ran = ctx.with_world(&world_id, &mut |world| {
                for capture in &captured {
                    journal.push((capture.pos, world.get_block(capture.pos)));
                    let new_state = buffer_states[capture.new_state as usize].clone();
                    if let Err(error) = world.set_block(capture.pos, new_state) {
                        install_error = Some(error);
                        return;
                    }
                }
            });
            if !ran && install_error.is_none() {
                install_error = Some(SdkError::PluginError(
                    "the batch world was unloaded during install".to_owned(),
                ));
            }
        }));
        if install.is_err() || install_error.is_some() {
            let restored = catch_unwind(AssertUnwindSafe(|| {
                let _ = ctx.with_world(&world_id, &mut |world| {
                    for (pos, old) in journal.iter().rev() {
                        let _ = world.set_block(*pos, old.clone());
                    }
                });
            }));
            if restored.is_err() {
                self.lock().poisoned = true;
                return Err(SdkError::PluginError(
                    "batch install panicked and rolling back panicked too; the world is in an \
                     unknown state and this host refuses further batches"
                        .to_owned(),
                ));
            }
            return Err(install_error.unwrap_or_else(|| {
                SdkError::PluginError(
                    "batch install panicked; every installed write was rolled back".to_owned(),
                )
            }));
        }

        // Phase 5: publish. The reference world has no section queues to drain.
        Ok(BatchReport {
            applied: captured.len(),
            unchanged,
            block_entities_replaced: block_entities,
            elapsed: started.elapsed(),
        })
    }

    pub(crate) fn revoke(&self, owner: &BatchOwner) -> usize {
        self.revoke_by_plugin(owner.plugin_name())
    }

    pub(crate) fn revoke_by_plugin(&self, plugin: &str) -> usize {
        let mut revoked = 0;
        let mut state = self.lock();
        state
            .revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        state.leases.retain(|weak| {
            let Some(lease) = weak.upgrade() else {
                return false;
            };
            if lease.owner.as_ref() == plugin && !lease.revoked.swap(true, Ordering::SeqCst) {
                revoked += 1;
            }
            true
        });
        revoked
    }

    #[cfg(test)]
    fn poison(&self) {
        self.lock().poisoned = true;
    }
}

fn validate_region(region: &BatchRegion) -> SdkResult<()> {
    let bounds = region.bounds();
    let (min, max) = (bounds.min(), bounds.max());
    let mut spans = [0i64; 3];
    for (index, (low, high)) in [(min.x, max.x), (min.y, max.y), (min.z, max.z)]
        .into_iter()
        .enumerate()
    {
        let span = i64::from(high) - i64::from(low) + 1;
        if span <= 0 || span >= MAX_REGION_AXIS_SPAN {
            return Err(SdkError::InvalidArgument(format!(
                "batch region axis {index} spans {span} blocks; the limit is below {MAX_REGION_AXIS_SPAN}"
            )));
        }
        spans[index] = span;
    }
    let volume = spans[0].saturating_mul(spans[1]).saturating_mul(spans[2]);
    if volume > MAX_REGION_VOLUME {
        return Err(SdkError::InvalidArgument(format!(
            "batch region covers {volume} blocks; the limit is {MAX_REGION_VOLUME}"
        )));
    }
    Ok(())
}

/// Sorts the captured changes into `(y, z, x)` order and interns their old and new states.
fn build_diff(captured: &[Capture], states: &[BlockState]) -> BatchDiff {
    let mut order: Vec<u32> = (0..captured.len() as u32).collect();
    order.sort_unstable_by_key(|slot| {
        let pos = captured[*slot as usize].pos;
        (pos.y, pos.z, pos.x)
    });
    let mut interned: Vec<BlockState> = Vec::new();
    let mut changes = Vec::with_capacity(captured.len());
    for slot in order {
        let capture = &captured[slot as usize];
        let old = intern(&mut interned, &capture.old);
        let new = intern(&mut interned, &states[capture.new_state as usize]);
        changes.push((capture.pos, old, new));
    }
    BatchDiff::new(changes, interned)
}

fn intern(table: &mut Vec<BlockState>, state: &BlockState) -> u32 {
    if let Some(index) = table.iter().position(|known| known == state) {
        return index as u32;
    }
    table.push(state.clone());
    (table.len() - 1) as u32
}

/// The SDK's own batch-capable host: the reference [`LiveServerHost`] plus one lease registry.
///
/// Wire `ServerContext::batch_host` to `Some(self)` and plugins get the page's semantics on the
/// in-memory worlds. A production host reuses [`BatchHandle`]/[`BatchHost`] the same way over its
/// own storage.
#[cfg(test)]
type WorldHook = Box<dyn FnMut(&WorldId, &mut dyn FnMut(&mut dyn World)) -> bool>;

pub struct ReferenceBatchHost {
    host: LiveServerHost,
    engine: Arc<BatchEngine>,
    /// Test seam: stands in for `host.with_world` so a test world can panic on a chosen write.
    #[cfg(test)]
    world_hook: Option<WorldHook>,
}

impl Default for ReferenceBatchHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceBatchHost {
    pub fn new() -> Self {
        Self {
            host: LiveServerHost::new(),
            engine: Arc::new(BatchEngine::default()),
            #[cfg(test)]
            world_hook: None,
        }
    }

    pub fn host(&self) -> &LiveServerHost {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut LiveServerHost {
        &mut self.host
    }

    /// Installs a stand-in for `with_world`; tests use it to inject a panicking world.
    #[cfg(test)]
    fn set_world_hook(&mut self, hook: WorldHook) {
        self.world_hook = Some(hook);
    }
}

impl ServerContext for ReferenceBatchHost {
    fn with_world(&mut self, id: &WorldId, f: &mut dyn FnMut(&mut dyn World)) -> bool {
        #[cfg(test)]
        if let Some(hook) = self.world_hook.as_mut() {
            return hook(id, f);
        }
        self.host.with_world(id, f)
    }

    fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
        Some(self as &mut dyn BatchHost)
    }

    fn with_container_world(
        &mut self,
        id: &WorldId,
        f: &mut dyn FnMut(&mut dyn crate::world::ContainerWorld),
    ) -> bool {
        self.host.with_container_world(id, f)
    }

    fn world_ids(&self) -> Vec<WorldId> {
        self.host.world_ids()
    }

    fn chunk_world_host(&mut self) -> Option<&mut dyn crate::chunk_world::ChunkWorldHost> {
        self.host.chunk_world_host()
    }

    fn display_host(&mut self) -> Option<&mut dyn crate::display::DisplayHost> {
        self.host.display_host()
    }

    fn inventory_tx_host(&mut self) -> Option<&mut dyn crate::inventory_tx::InventoryTxHost> {
        self.host.inventory_tx_host()
    }

    fn network_host(&mut self) -> Option<&mut dyn crate::network::NetworkHost> {
        self.host.network_host()
    }

    fn custom_entity_host(&mut self) -> Option<&mut dyn crate::custom_entity::CustomEntityHost> {
        self.host.custom_entity_host()
    }

    fn effect_host(&mut self) -> Option<&mut dyn crate::effect::EffectHost> {
        self.host.effect_host()
    }

    fn hologram_host(&mut self) -> Option<&mut dyn crate::hologram::HologramHost> {
        self.host.hologram_host()
    }

    fn player_by_entity(&self, id: crate::entity::EntityId) -> Option<crate::identity::PlayerId> {
        self.host.player_by_entity(id)
    }

    fn is_primary_thread(&self) -> bool {
        self.host.is_primary_thread()
    }

    fn tick_phase(&self) -> crate::server::TickPhase {
        self.host.tick_phase()
    }

    fn online_players(&self) -> Vec<crate::identity::PlayerRef> {
        self.host.online_players()
    }

    fn with_player(
        &mut self,
        id: crate::identity::PlayerId,
        f: &mut dyn FnMut(&mut dyn crate::player::Player),
    ) -> bool {
        self.host.with_player(id, f)
    }

    fn player_by_name(&self, name: &str) -> Option<crate::identity::PlayerId> {
        self.host.player_by_name(name)
    }

    fn online_player_ids(&self) -> Vec<crate::identity::PlayerId> {
        self.host.online_player_ids()
    }

    fn offline_player(
        &self,
        id: crate::identity::PlayerId,
    ) -> Option<&dyn crate::player::OfflinePlayer> {
        self.host.offline_player(id)
    }

    fn offline_player_by_name(&self, name: &str) -> Option<&dyn crate::player::OfflinePlayer> {
        self.host.offline_player_by_name(name)
    }

    fn broadcast(&mut self, msg: &crate::component::Component) {
        self.host.broadcast(msg);
    }

    fn feedback_mut(&mut self) -> &mut dyn crate::feedback::FeedbackSink {
        self.host.feedback_mut()
    }

    fn permissions(&self) -> &dyn crate::permission::PermissionProvider {
        self.host.permissions()
    }

    fn permissions_mut(&mut self) -> &mut dyn crate::permission::PermissionProvider {
        self.host.permissions_mut()
    }

    fn config(&self) -> &dyn crate::config::ConfigStore {
        self.host.config()
    }

    fn logger(&self) -> &dyn crate::lifecycle::PluginLogger {
        self.host.logger()
    }

    fn data_dir(&self) -> &std::path::Path {
        self.host.data_dir()
    }

    fn folia_handle(&self) -> crate::folia::FoliaSchedulerHandle {
        self.host.folia_handle()
    }

    fn scheduler_mut(&mut self) -> &mut dyn crate::server::DynScheduler {
        self.host.scheduler_mut()
    }

    fn services(&self) -> &crate::plugin::ServiceRegistry {
        self.host.services()
    }

    fn services_mut(&mut self) -> &mut crate::plugin::ServiceRegistry {
        self.host.services_mut()
    }

    fn scoreboard(&self) -> &crate::scoreboard::Scoreboard {
        self.host.scoreboard()
    }

    fn scoreboard_mut(&mut self) -> &mut crate::scoreboard::Scoreboard {
        self.host.scoreboard_mut()
    }

    fn ban_list_mut(&mut self) -> &mut crate::admin::BanList {
        self.host.ban_list_mut()
    }

    fn whitelist_mut(&mut self) -> &mut crate::admin::Whitelist {
        self.host.whitelist_mut()
    }

    fn operators_mut(&mut self) -> &mut crate::admin::OperatorList {
        self.host.operators_mut()
    }

    fn register_command(
        &mut self,
        owner: crate::command::CommandOwner<'_>,
        spec: crate::command::CommandSpec,
        handler: crate::command::CommandHandler,
    ) -> SdkResult<()> {
        self.host.register_command(owner, spec, handler)
    }

    fn register_command_with_completer(
        &mut self,
        owner: crate::command::CommandOwner<'_>,
        spec: crate::command::CommandSpec,
        handler: crate::command::CommandHandler,
        completer: crate::command::TabCompleter,
    ) -> SdkResult<()> {
        self.host
            .register_command_with_completer(owner, spec, handler, completer)
    }

    fn recipes_mut(&mut self) -> &mut crate::recipe::RecipeRegistry {
        self.host.recipes_mut()
    }

    fn event_bus(&self) -> &crate::event::EventBus {
        self.host.event_bus()
    }

    fn event_bus_mut(&mut self) -> &mut crate::event::EventBus {
        self.host.event_bus_mut()
    }

    fn global_scheduler_mut(&mut self) -> &mut dyn crate::folia::GlobalRegionScheduler {
        self.host.global_scheduler_mut()
    }

    fn region_scheduler_mut(&mut self) -> &mut dyn crate::folia::RegionScheduler {
        self.host.region_scheduler_mut()
    }

    fn entity_scheduler_mut(&mut self) -> &mut dyn crate::folia::EntityScheduler {
        self.host.entity_scheduler_mut()
    }

    fn async_scheduler_mut(&mut self) -> &mut dyn crate::folia::AsyncScheduler {
        self.host.async_scheduler_mut()
    }

    fn dispatch_depth(&self) -> usize {
        self.host.dispatch_depth()
    }

    fn enter_dispatch(&mut self) -> SdkResult<()> {
        self.host.enter_dispatch()
    }

    fn exit_dispatch(&mut self) {
        self.host.exit_dispatch();
    }
}

impl BatchHost for ReferenceBatchHost {
    fn open_batch(
        &mut self,
        owner: &BatchOwner,
        region: BatchRegion,
        options: BatchOptions,
    ) -> SdkResult<Box<dyn BatchHandle>> {
        let engine = Arc::clone(&self.engine);
        engine.open(self, owner, region, options)
    }

    fn flush_batch(
        &mut self,
        owner: &BatchOwner,
        batch: Box<dyn BatchHandle>,
    ) -> SdkResult<BatchReport> {
        let engine = Arc::clone(&self.engine);
        engine.flush(self, owner, batch)
    }

    fn revoke_batches(&mut self, owner: &BatchOwner) -> usize {
        self.engine.revoke(owner)
    }

    fn revoke_plugin_batches(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.engine.revoke_by_plugin(plugin)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;

    use crate::entity::{Entity, EntityId, LivingEntity};
    use crate::environment::{Difficulty, Environment, GameRuleValue, WeatherState, WorldBorder};
    use crate::event::{Cancellable, EventOwner, EventPriority, MAX_VETO_EVENTS};
    use crate::identity::PlayerId;
    use crate::item::{ItemStack, MaterialId};
    use crate::pdc::{NamespacedKey, PersistentDataContainer};
    use crate::spatial::{Location, Vec3};
    use crate::world::{MockWorld, World};
    use crate::world_services::BoundingBox;

    use super::*;

    fn world_id() -> WorldId {
        WorldId::new("overworld").expect("a valid world id")
    }

    fn region(min: (i32, i32, i32), max: (i32, i32, i32)) -> BatchRegion {
        BatchRegion::new(
            world_id(),
            BlockPos::new(min.0, min.1, min.2),
            BlockPos::new(max.0, max.1, max.2),
        )
        .expect("an ordered region")
    }

    fn owner(name: &str) -> BatchOwner {
        BatchOwner::new(name)
    }

    fn stone() -> BlockState {
        BlockState::new(MaterialId::minecraft("stone").expect("stone"))
    }

    fn dirt() -> BlockState {
        BlockState::new(MaterialId::minecraft("dirt").expect("dirt"))
    }

    fn host_with(
        region: &BatchRegion,
        chunks: &[(i32, i32)],
        prepare: impl FnOnce(&mut MockWorld),
    ) -> ReferenceBatchHost {
        let mut world = MockWorld::new(region.world().clone());
        for &(cx, cz) in chunks {
            world.load_chunk(ChunkPos::new(cx, cz));
        }
        prepare(&mut world);
        let mut host = ReferenceBatchHost::new();
        host.host_mut().server_mut().add_world(world);
        host
    }

    fn read(host: &ReferenceBatchHost, pos: BlockPos) -> BlockState {
        let world = host
            .host()
            .server()
            .mock_world(&world_id())
            .expect("the test world");
        <MockWorld as World>::get_block(world, pos)
    }

    fn write(host: &mut ReferenceBatchHost, pos: BlockPos, state: BlockState) {
        let mut state = Some(state);
        assert!(host.with_world(&world_id(), &mut |world| {
            world
                .set_block(pos, state.take().expect("one write"))
                .expect("a mock write succeeds")
        }));
    }

    fn live_lease(host: &ReferenceBatchHost, index: usize) -> Arc<Lease> {
        let state = host.engine.lock();
        state.leases[index].upgrade().expect("a live lease")
    }

    fn digest(host: &ReferenceBatchHost, region: &BatchRegion) -> Vec<BlockState> {
        let bounds = region.bounds();
        let (min, max) = (bounds.min(), bounds.max());
        let mut out = Vec::new();
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                for x in min.x..=max.x {
                    out.push(read(host, BlockPos::new(x, y, z)));
                }
            }
        }
        out
    }

    /// A world that panics on the Nth write, delegating everything else to a mock world.
    struct PanicWorld<'a> {
        inner: &'a mut MockWorld,
        writes: &'a mut usize,
        panic_at: usize,
    }

    impl World for PanicWorld<'_> {
        fn id(&self) -> &WorldId {
            self.inner.id()
        }

        fn get_block(&self, pos: BlockPos) -> BlockState {
            self.inner.get_block(pos)
        }

        fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
            *self.writes += 1;
            if *self.writes == self.panic_at {
                panic!("failpoint: world write {pos:?} panicked");
            }
            self.inner.set_block(pos, state)
        }

        fn highest_block_y(&self, x: i32, z: i32) -> i32 {
            self.inner.highest_block_y(x, z)
        }

        fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
            self.inner.is_chunk_loaded(chunk)
        }

        fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<crate::world::EntitySnapshot> {
            self.inner.entities_in_box(bounds)
        }

        fn environment(&self) -> Environment {
            self.inner.environment()
        }

        fn difficulty(&self) -> Difficulty {
            self.inner.difficulty()
        }

        fn set_difficulty(&mut self, difficulty: Difficulty) {
            self.inner.set_difficulty(difficulty)
        }

        fn time(&self) -> i64 {
            self.inner.time()
        }

        fn set_time(&mut self, ticks: i64) {
            self.inner.set_time(ticks)
        }

        fn full_time(&self) -> i64 {
            self.inner.full_time()
        }

        fn weather(&self) -> WeatherState {
            self.inner.weather()
        }

        fn set_weather(&mut self, weather: WeatherState) {
            self.inner.set_weather(weather)
        }

        fn game_rule(&self, name: &str) -> Option<GameRuleValue> {
            self.inner.game_rule(name)
        }

        fn set_game_rule(&mut self, name: &str, value: GameRuleValue) -> SdkResult<()> {
            self.inner.set_game_rule(name, value)
        }

        fn world_border(&self) -> &WorldBorder {
            self.inner.world_border()
        }

        fn set_world_border(&mut self, border: WorldBorder) {
            self.inner.set_world_border(border)
        }

        fn spawn_entity(&mut self, kind: NamespacedKey, location: Location) -> SdkResult<EntityId> {
            <MockWorld as World>::spawn_entity(self.inner, kind, location)
        }

        fn spawn_entity_with_data(
            &mut self,
            kind: &str,
            location: Location,
            data: Option<Vec<u8>>,
        ) -> SdkResult<EntityId> {
            self.inner.spawn_entity_with_data(kind, location, data)
        }

        fn drop_item(&mut self, location: Location, item: ItemStack) -> SdkResult<EntityId> {
            self.inner.drop_item(location, item)
        }

        fn create_explosion(
            &mut self,
            location: Location,
            power: f32,
            set_fire: bool,
            break_blocks: bool,
        ) -> SdkResult<()> {
            self.inner
                .create_explosion(location, power, set_fire, break_blocks)
        }

        fn strike_lightning(
            &mut self,
            location: Location,
            effect_only: bool,
        ) -> SdkResult<EntityId> {
            self.inner.strike_lightning(location, effect_only)
        }

        fn biome(&self, pos: BlockPos) -> NamespacedKey {
            self.inner.biome(pos)
        }

        fn ray_trace(
            &self,
            start: Location,
            direction: Vec3,
            max_distance: f64,
        ) -> Option<crate::world::RayTraceHit> {
            self.inner.ray_trace(start, direction, max_distance)
        }

        fn ray_trace_blocks(
            &self,
            start: Location,
            direction: Vec3,
            max_distance: f64,
        ) -> Option<crate::world::RayTraceHit> {
            self.inner.ray_trace_blocks(start, direction, max_distance)
        }

        fn with_block_entity(
            &mut self,
            pos: BlockPos,
            f: &mut dyn FnMut(&mut PersistentDataContainer),
        ) -> bool {
            self.inner.with_block_entity(pos, f)
        }

        fn with_entity(&mut self, id: EntityId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool {
            self.inner.with_entity(id, f)
        }

        fn with_player_entity(
            &mut self,
            player: PlayerId,
            f: &mut dyn FnMut(&mut dyn Entity),
        ) -> bool {
            self.inner.with_player_entity(player, f)
        }

        fn with_living_entity(
            &mut self,
            id: EntityId,
            f: &mut dyn FnMut(&mut dyn LivingEntity),
        ) -> bool {
            self.inner.with_living_entity(id, f)
        }

        fn remove_entity(&mut self, id: EntityId) -> bool {
            self.inner.remove_entity(id)
        }
    }

    /// A plugin-side handle: the trait is public, so the host cannot trust one it did not mint.
    struct ForgedHandle {
        region: BatchRegion,
        blocks: Vec<(BlockPos, BlockState)>,
        panic_on_region: bool,
        panic_on_take: bool,
    }

    impl BatchHandle for ForgedHandle {
        fn region(&self) -> &BatchRegion {
            if self.panic_on_region {
                panic!("failpoint: a plugin's region panicked");
            }
            &self.region
        }

        fn len(&self) -> usize {
            self.blocks.len()
        }

        fn is_empty(&self) -> bool {
            self.blocks.is_empty()
        }

        fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
            self.blocks.push((pos, state));
            Ok(())
        }

        fn take_blocks(self: Box<Self>) -> Vec<(BlockPos, BlockState)> {
            if self.panic_on_take {
                panic!("failpoint: a plugin's take_blocks panicked");
            }
            self.blocks
        }
    }

    // -----------------------------------------------------------------------------------------
    // 1. staged-then-commit, panic-safe
    // -----------------------------------------------------------------------------------------

    #[test]
    fn a_panicking_install_write_leaves_the_world_unchanged() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut world = MockWorld::new(world_id());
        world.load_chunk(ChunkPos::new(0, 0));
        for x in 0..4 {
            for z in 0..4 {
                world
                    .set_block(BlockPos::new(x, 64, z), stone())
                    .expect("prefill");
            }
        }
        let shared = Arc::new(std::sync::Mutex::new(world));
        let mut host = ReferenceBatchHost::new();
        let hooked = Arc::clone(&shared);
        let mut writes = 0usize;
        let world_id_ = world_id();
        host.set_world_hook(Box::new(move |id, f| {
            if id != &world_id_ {
                return false;
            }
            let mut guard = hooked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut wrapper = PanicWorld {
                inner: &mut guard,
                writes: &mut writes,
                panic_at: 6,
            };
            f(&mut wrapper);
            true
        }));
        let before: Vec<BlockState> = {
            let world = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut out = Vec::new();
            for x in 0..4 {
                for z in 0..4 {
                    out.push(world.get_block(BlockPos::new(x, 64, z)));
                }
            }
            out
        };
        let batch = host
            .open_batch(&owner("paaste"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        for x in 0..4 {
            for z in 0..4 {
                batch
                    .set_block(BlockPos::new(x, 64, z), dirt())
                    .expect("stages");
            }
        }
        let result = host.flush_batch(&owner("paaste"), batch);
        assert!(result.is_err(), "the panicking flush must fail: {result:?}");
        let after: Vec<BlockState> = {
            let world = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut out = Vec::new();
            for x in 0..4 {
                for z in 0..4 {
                    out.push(world.get_block(BlockPos::new(x, 64, z)));
                }
            }
            out
        };
        assert_eq!(before, after, "a panicking flusher left the world changed");
    }

    // -----------------------------------------------------------------------------------------
    // 2. host-side identity and region re-validation
    // -----------------------------------------------------------------------------------------

    #[test]
    fn a_forged_handle_staging_outside_the_region_is_refused() {
        let area = region((0, 64, 0), (3, 64, 3));
        let touched = region((-8, 64, -8), (8, 64, 8));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let before = digest(&host, &touched);
        let forged = ForgedHandle {
            region: touched.clone(),
            blocks: vec![
                (BlockPos::new(0, 64, 0), stone()),
                (BlockPos::new(40, 64, 40), stone()),
            ],
            panic_on_region: false,
            panic_on_take: false,
        };
        let result = host.flush_batch(&owner("worldedit"), Box::new(forged));
        assert!(
            result.is_err(),
            "a handle the host did not mint must be refused"
        );
        let after = digest(&host, &touched);
        assert_eq!(before, after);
    }

    #[test]
    fn region_bounds_come_from_the_open_record_not_the_staged_buffer() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(1, 64, 1), stone())
            .expect("stages");
        // Inject a write the region does not cover straight into the lease's buffer: this is what
        // a host defect would look like, and the release-build re-validation must refuse it.
        let lease = live_lease(&host, 0);
        let outside = BlockPos::new(9, 64, 9);
        lease.lock().writes.push(StagedWrite {
            pos: PackedPos::pack(&lease.region, outside),
            state: 0,
        });
        lease.lock().states = vec![stone()];
        let result = host.flush_batch(&owner("worldedit"), batch);
        assert!(
            result.is_err(),
            "an out-of-region staged write must be refused"
        );
        assert_eq!(
            read(&host, BlockPos::new(9, 64, 9)),
            BlockState::air(),
            "nothing outside the region was written"
        );
    }

    // -----------------------------------------------------------------------------------------
    // 3. refusals: overlap, owner, unsupported, reentrancy
    // -----------------------------------------------------------------------------------------

    #[test]
    fn overlapping_batches_are_refused_until_the_first_is_dropped() {
        let area = region((0, 64, 0), (15, 64, 15));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let first = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("the first opens");
        let second = host.open_batch(
            &owner("fawe"),
            region((8, 64, 8), (20, 64, 20)),
            BatchOptions::default(),
        );
        assert!(
            matches!(second, Err(SdkError::InvalidArgument(_))),
            "overlap is refused, not ordered"
        );
        drop(first);
        let third = host.open_batch(
            &owner("fawe"),
            region((8, 64, 8), (20, 64, 20)),
            BatchOptions::default(),
        );
        assert!(third.is_ok(), "a dropped handle frees its region");
        // Disjoint regions may be open at once.
        assert!(
            host.open_batch(
                &owner("chunky"),
                region((100, 64, 100), (110, 64, 110)),
                BatchOptions::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn a_different_owner_cannot_flush_and_a_poisoned_host_is_unsupported() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let denied = host.flush_batch(&owner("rogue"), batch);
        assert!(matches!(denied, Err(SdkError::PermissionDenied { .. })));

        host.engine.poison();
        let refused = host.open_batch(&owner("worldedit"), area, BatchOptions::default());
        assert!(matches!(refused, Err(SdkError::Unsupported(_))));
    }

    #[test]
    fn a_flush_inside_a_dispatch_is_refused_and_consumes_the_handle() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area, BatchOptions::default())
            .expect("opens");
        host.enter_dispatch().expect("enters");
        let refused = host.flush_batch(&owner("worldedit"), batch);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        // The handle was consumed: the region is free again.
        assert!(
            host.open_batch(
                &owner("worldedit"),
                region((0, 64, 0), (3, 64, 3)),
                BatchOptions::default()
            )
            .is_ok()
        );
        host.exit_dispatch();
    }

    // -----------------------------------------------------------------------------------------
    // 4. one event per flush, lazy diff, veto paths
    // -----------------------------------------------------------------------------------------

    #[test]
    fn one_batch_event_per_flush_carries_world_region_owner_and_a_lazy_diff() {
        let area = region((0, 64, 0), (3, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        assert!(!host.event_bus().has_batch_listeners());

        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = Arc::clone(&seen);
        host.event_bus().subscribe::<crate::event::BatchEvent>(
            EventOwner::new("coreprotect"),
            EventPriority::Normal,
            move |event, _server| {
                let changes: Vec<_> = event
                    .iter()
                    .map(|(pos, old, new)| {
                        (
                            pos,
                            old.material.key().to_string(),
                            new.material.key().to_string(),
                        )
                    })
                    .collect();
                record.lock().unwrap().push((
                    event.world().clone(),
                    event.region().bounds().min(),
                    event.owner().to_owned(),
                    event.len(),
                    changes,
                ));
            },
        );
        assert!(host.event_bus().has_batch_listeners());

        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(2, 64, 0), stone())
            .expect("stages");
        batch
            .set_block(BlockPos::new(0, 64, 0), dirt())
            .expect("stages");
        let report = host
            .flush_batch(&owner("worldedit"), batch)
            .expect("flushes");
        assert_eq!(report.applied, 2);

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "exactly one batch event per non-empty flush");
        let (world, min, owner, len, changes) = &seen[0];
        assert_eq!(world, &world_id());
        assert_eq!(*min, BlockPos::new(0, 64, 0));
        assert_eq!(owner, "worldedit");
        assert_eq!(*len, 2);
        assert_eq!(
            changes,
            &vec![
                (
                    BlockPos::new(0, 64, 0),
                    "minecraft:air".to_owned(),
                    "minecraft:dirt".to_owned()
                ),
                (
                    BlockPos::new(2, 64, 0),
                    "minecraft:air".to_owned(),
                    "minecraft:stone".to_owned()
                ),
            ],
            "the diff is in ascending (y, z, x) order and holds no per-block clone"
        );
    }

    #[test]
    fn an_empty_or_unchanged_flush_dispatches_no_event() {
        let area = region((0, 64, 0), (1, 64, 1));
        let mut host = host_with(&area, &[(0, 0)], |world| {
            world
                .set_block(BlockPos::new(0, 64, 0), stone())
                .expect("prefill");
        });
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        host.event_bus().subscribe::<crate::event::BatchEvent>(
            EventOwner::new("rollback"),
            EventPriority::Monitor,
            move |_event, _server| {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            },
        );

        let empty = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let report = host
            .flush_batch(&owner("worldedit"), empty)
            .expect("flushes");
        assert_eq!(report.applied, 0);
        assert_eq!(report.unchanged, 0);

        let unchanged = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut unchanged_batch = unchanged;
        unchanged_batch
            .set_block(BlockPos::new(0, 64, 0), stone())
            .expect("stages");
        let report = host
            .flush_batch(&owner("worldedit"), unchanged_batch)
            .expect("flushes");
        assert_eq!(report.applied, 0);
        assert_eq!(report.unchanged, 1);
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn a_whole_batch_veto_from_the_lazy_iter_aborts_everything() {
        let area = region((0, 64, 0), (3, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let before = digest(&host, &area);
        host.event_bus().subscribe::<crate::event::BatchEvent>(
            EventOwner::new("claims"),
            EventPriority::High,
            move |event, _server| {
                // Inspecting the lazy iterator is enough: any position inside a claim vetoes all.
                if event.iter().any(|(pos, _, _)| pos.x == 2) {
                    event.set_cancelled(true);
                }
            },
        );
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        for x in 0..4 {
            batch
                .set_block(BlockPos::new(x, 64, 0), stone())
                .expect("stages");
        }
        let refused = host.flush_batch(&owner("worldedit"), batch);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        assert_eq!(
            before,
            digest(&host, &area),
            "a vetoed batch writes nothing"
        );
    }

    #[test]
    fn per_block_veto_opts_into_the_stream_and_one_position_aborts_the_batch() {
        let area = region((0, 64, 0), (3, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let delivered = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&delivered);
        host.event_bus().subscribe_block_changes(
            EventOwner::new("protection"),
            area.clone(),
            EventPriority::High,
            move |event, _server| {
                seen.lock().unwrap().push(event.pos());
                if event.pos() == BlockPos::new(2, 64, 0) {
                    event.set_cancelled(true);
                }
            },
        );
        assert!(host.event_bus().has_batch_listeners());
        // Without the option, the interest is armed but no per-block callback runs.
        let quiet = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut quiet = quiet;
        for x in 0..4 {
            quiet
                .set_block(BlockPos::new(x, 64, 0), dirt())
                .expect("stages");
        }
        host.flush_batch(&owner("worldedit"), quiet)
            .expect("a batch without the opt-out is not forced into the stream");
        assert!(delivered.lock().unwrap().is_empty());
        write(&mut host, BlockPos::new(0, 64, 0), BlockState::air());
        write(&mut host, BlockPos::new(1, 64, 0), BlockState::air());
        write(&mut host, BlockPos::new(2, 64, 0), BlockState::air());
        write(&mut host, BlockPos::new(3, 64, 0), BlockState::air());
        let before = digest(&host, &area);

        let opted_in = BatchOptions {
            per_block_veto: true,
            ..BatchOptions::default()
        };
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), opted_in)
            .expect("opens");
        let mut batch = batch;
        for x in 0..4 {
            batch
                .set_block(BlockPos::new(x, 64, 0), stone())
                .expect("stages");
        }
        let refused = host.flush_batch(&owner("worldedit"), batch);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        assert_eq!(
            before,
            digest(&host, &area),
            "one vetoed position aborts all four"
        );
        assert_eq!(
            *delivered.lock().unwrap(),
            vec![
                BlockPos::new(0, 64, 0),
                BlockPos::new(1, 64, 0),
                BlockPos::new(2, 64, 0)
            ],
            "the stream stops at the veto, in (y, z, x) order"
        );
    }

    #[test]
    fn a_monitor_veto_is_discarded_and_recorded_as_a_conformance_fault() {
        let area = region((0, 64, 0), (1, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        host.event_bus().subscribe::<crate::event::BatchEvent>(
            EventOwner::new("rollback"),
            EventPriority::Monitor,
            move |event, _server| {
                let _ = event.veto(BlockPos::new(0, 64, 0));
            },
        );
        let batch = host
            .open_batch(&owner("worldedit"), area, BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(0, 64, 0), stone())
            .expect("stages");
        let report = host
            .flush_batch(&owner("worldedit"), batch)
            .expect("flush proceeds");
        assert_eq!(report.applied, 1);
        let faults = host.event_bus().faults();
        assert_eq!(faults.len(), 1, "the discarded veto is reported");
        assert_eq!(faults[0].priority, EventPriority::Monitor);
        assert_eq!(faults[0].path, crate::event::FaultPath::Deny);
    }

    #[test]
    fn a_veto_cannot_be_cleared_by_a_later_listener() {
        let diff = Arc::new(BatchDiff::new(
            vec![(BlockPos::new(0, 64, 0), 0, 1)],
            vec![BlockState::air(), stone()],
        ));
        let mut event = BatchEvent::new(world_id(), region((0, 0, 0), (0, 0, 0)), "a", diff);
        event
            .veto(BlockPos::new(0, 64, 0))
            .expect("vetoes a changed position");
        event.set_cancelled(false);
        assert!(event.is_cancelled(), "a veto is sticky");
        assert!(
            matches!(
                event.veto(BlockPos::new(5, 5, 5)),
                Err(SdkError::InvalidArgument(_))
            ),
            "a position the batch does not change cannot be vetoed"
        );
    }

    #[test]
    fn the_per_block_stream_is_capped_before_any_event_or_write() {
        let area = region((0, 64, 0), (MAX_VETO_EVENTS as i32, 64, 0));
        let chunks: Vec<(i32, i32)> = (0..=1024).map(|cx| (cx, 0)).collect();
        let mut host = host_with(&area, &chunks, |_| {});
        host.event_bus().subscribe_block_changes(
            EventOwner::new("protection"),
            area.clone(),
            EventPriority::Normal,
            |_event, _server| {},
        );
        let changes = MAX_VETO_EVENTS + 1;
        let batch = host
            .open_batch(
                &owner("worldedit"),
                area.clone(),
                BatchOptions {
                    per_block_veto: true,
                    ..BatchOptions::default()
                },
            )
            .expect("opens");
        let mut batch = batch;
        for x in 0..changes as i32 {
            batch
                .set_block(BlockPos::new(x, 64, 0), stone())
                .expect("stages");
        }
        let refused = host.flush_batch(&owner("worldedit"), batch);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        assert_eq!(read(&host, BlockPos::new(0, 64, 0)), BlockState::air());
    }

    #[test]
    fn a_foreign_take_blocks_panic_does_not_unwind_the_host() {
        let area = region((0, 64, 0), (1, 64, 1));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let forged = ForgedHandle {
            region: area,
            blocks: Vec::new(),
            panic_on_region: false,
            panic_on_take: true,
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            host.flush_batch(&owner("worldedit"), Box::new(forged))
        }));
        assert!(outcome.is_ok(), "the host must contain a plugin panic");
        assert!(matches!(
            outcome.unwrap(),
            Err(SdkError::InvalidArgument(_))
        ));
    }

    #[test]
    fn a_foreign_region_panic_does_not_unwind_the_host() {
        let area = region((0, 64, 0), (1, 64, 1));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let forged = ForgedHandle {
            region: area,
            blocks: Vec::new(),
            panic_on_region: true,
            panic_on_take: false,
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            host.flush_batch(&owner("worldedit"), Box::new(forged))
        }));
        assert!(
            outcome.is_ok(),
            "the host must contain a plugin panic in region()"
        );
        assert!(matches!(
            outcome.unwrap(),
            Err(SdkError::InvalidArgument(_))
        ));
    }

    #[test]
    fn engine_stays_reachable_during_batch_event_dispatch() {
        let area = region((0, 64, 0), (3, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let overlap_refused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let revoked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let overlap_flag = Arc::clone(&overlap_refused);
        let revoked_count = Arc::clone(&revoked);
        let listener_area = area.clone();
        host.event_bus().subscribe::<crate::event::BatchEvent>(
            EventOwner::new("watcher"),
            EventPriority::Normal,
            move |_event, server| {
                let batch_host = server.batch_host().expect("the reference host has batches");
                let overlapping = batch_host.open_batch(
                    &owner("fawe"),
                    listener_area.clone(),
                    BatchOptions::default(),
                );
                overlap_flag.store(
                    matches!(overlapping, Err(SdkError::InvalidArgument(_))),
                    Ordering::SeqCst,
                );
                revoked_count.store(
                    batch_host.revoke_batches(&owner("worldedit")),
                    Ordering::SeqCst,
                );
            },
        );
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(1, 64, 0), stone())
            .expect("stages");
        let refused = host.flush_batch(&owner("worldedit"), batch);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        assert!(
            overlap_refused.load(Ordering::SeqCst),
            "overlapping open is refused"
        );
        assert_eq!(
            revoked.load(Ordering::SeqCst),
            1,
            "revocation reaches the live lease"
        );
        assert_eq!(read(&host, BlockPos::new(1, 64, 0)), BlockState::air());
        assert!(
            host.open_batch(&owner("worldedit"), area, BatchOptions::default())
                .is_ok(),
            "the engine still holds its registry after the dispatch"
        );
    }

    // -----------------------------------------------------------------------------------------
    // 5. the flat buffer
    // -----------------------------------------------------------------------------------------

    #[test]
    fn staged_writes_are_sixteen_bytes_and_positions_are_packed_in_event_order() {
        assert_eq!(
            std::mem::size_of::<StagedWrite>(),
            16,
            "one staged write is a packed u64 and a state index"
        );
        let area = region((0, 0, 0), (1024, 1024, 1024));
        let a = PackedPos::pack(&area, BlockPos::new(3, 7, 1));
        let b = PackedPos::pack(&area, BlockPos::new(1, 8, 9));
        assert!(a < b, "packing orders by y first, then z, then x");
        assert_eq!(
            PackedPos::pack(&area, BlockPos::new(3, 7, 1)).unpack(&area),
            BlockPos::new(3, 7, 1)
        );
    }

    #[test]
    fn equal_states_are_interned_and_duplicate_positions_keep_the_last_state() {
        let area = region((0, 64, 0), (15, 64, 15));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        for index in 0..1000u32 {
            let pos = BlockPos::new((index % 16) as i32, 64, ((index / 16) % 16) as i32);
            batch.set_block(pos, stone()).expect("stages");
        }
        // Last write wins at one position.
        batch
            .set_block(BlockPos::new(0, 64, 0), dirt())
            .expect("stages");
        assert_eq!(batch.len(), 256, "one entry per distinct position");
        let lease = live_lease(&host, 0);
        assert_eq!(lease.lock().states.len(), 2, "one clone per distinct state");
        host.flush_batch(&owner("worldedit"), batch)
            .expect("flushes");
        assert_eq!(
            read(&host, BlockPos::new(0, 64, 0)),
            dirt(),
            "last write wins"
        );

        let (writes, slots, states) = {
            let lease = live_lease(&host, 0);
            let buffer = lease.lock();
            (
                buffer.writes.capacity(),
                buffer.slots.capacity(),
                buffer.states.len(),
            )
        };
        let bytes_per_entry = (writes * std::mem::size_of::<StagedWrite>()
            + slots * std::mem::size_of::<(u64, u32)>())
            / 256;
        println!("batch-buffer: bytes_per_entry={bytes_per_entry} (index capacity included)");
        assert!(
            bytes_per_entry <= 96,
            "the flat buffer stays well under 100 B/entry"
        );
        let _ = states;
    }

    // -----------------------------------------------------------------------------------------
    // 6/7/10. report, revoke, out-of-region staging
    // -----------------------------------------------------------------------------------------

    #[test]
    fn the_report_counts_applied_unchanged_and_entities() {
        let area = region((0, 64, 0), (2, 64, 0));
        let mut host = host_with(&area, &[(0, 0)], |world| {
            world
                .set_block(BlockPos::new(0, 64, 0), stone())
                .expect("prefill");
            world.set_block_entity(BlockPos::new(2, 64, 0), PersistentDataContainer::new());
        });
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(0, 64, 0), stone())
            .expect("stages an unchanged write");
        batch
            .set_block(BlockPos::new(1, 64, 0), dirt())
            .expect("stages");
        let report = host
            .flush_batch(&owner("worldedit"), batch)
            .expect("flushes");
        assert_eq!(report.applied, 1);
        assert_eq!(report.unchanged, 1);
        assert_eq!(report.block_entities_replaced, 0);
        assert!(report.elapsed.as_nanos() > 0);

        // A staged position holding a block entity is refused by default.
        let blocked = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let mut blocked = blocked;
        blocked
            .set_block(BlockPos::new(2, 64, 0), stone())
            .expect("stages");
        let refused = host.flush_batch(&owner("worldedit"), blocked);
        assert!(matches!(refused, Err(SdkError::PluginError(_))));
        assert_eq!(read(&host, BlockPos::new(2, 64, 0)), BlockState::air());

        // This host cannot drop a block entity, so asking it to replace one is Unsupported.
        let replace = BatchOptions {
            replace_block_entities: true,
            ..BatchOptions::default()
        };
        let asked = host
            .open_batch(&owner("worldedit"), area, replace)
            .expect("opens");
        let mut asked = asked;
        asked
            .set_block(BlockPos::new(2, 64, 0), stone())
            .expect("stages");
        assert!(matches!(
            host.flush_batch(&owner("worldedit"), asked),
            Err(SdkError::Unsupported(_))
        ));
    }

    #[test]
    fn revoke_drops_pending_batches_and_stales_surviving_handles() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area.clone(), BatchOptions::default())
            .expect("opens");
        let other = host
            .open_batch(
                &owner("chunky"),
                region((100, 64, 100), (110, 64, 110)),
                BatchOptions::default(),
            )
            .expect("opens");
        assert_eq!(host.revoke_batches(&owner("worldedit")), 1);
        let mut batch = batch;
        assert!(batch.set_block(BlockPos::new(0, 64, 0), stone()).is_err());
        assert!(matches!(
            host.flush_batch(&owner("worldedit"), batch),
            Err(SdkError::PluginError(_))
        ));
        assert_eq!(host.revoke_batches(&owner("chunky")), 1);
        assert_eq!(host.revoke_batches(&owner("chunky")), 0);
        drop(other);
        // The revoked region is free again.
        assert!(
            host.open_batch(&owner("worldedit"), area, BatchOptions::default())
                .is_ok()
        );
    }

    #[test]
    fn revoke_plugin_batches_revokes_every_generation() -> SdkResult<()> {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let old = owner("worldedit");
        let new = owner("worldedit");
        let old_batch = host
            .open_batch(&old, area.clone(), BatchOptions::default())
            .expect("opens");
        let new_batch = host
            .open_batch(
                &new,
                region((10, 64, 0), (13, 64, 3)),
                BatchOptions::default(),
            )
            .expect("opens");
        assert_eq!(
            host.revoke_plugin_batches(&HostTeardownToken::new(), "worldedit"),
            2
        );
        let mut old_batch = old_batch;
        let mut new_batch = new_batch;
        assert!(
            old_batch
                .set_block(BlockPos::new(0, 64, 0), stone())
                .is_err()
        );
        assert!(
            new_batch
                .set_block(BlockPos::new(10, 64, 0), stone())
                .is_err()
        );
        assert!(matches!(
            host.flush_batch(&old, old_batch),
            Err(SdkError::PluginError(_))
        ));
        assert!(matches!(
            host.flush_batch(&new, new_batch),
            Err(SdkError::PluginError(_))
        ));
        assert_eq!(
            host.revoke_plugin_batches(&HostTeardownToken::new(), "worldedit"),
            0
        );
        Ok(())
    }

    #[test]
    fn staging_outside_the_region_is_refused_without_growing_the_buffer() {
        let area = region((0, 64, 0), (3, 64, 3));
        let mut host = host_with(&area, &[(0, 0)], |_| {});
        let batch = host
            .open_batch(&owner("worldedit"), area, BatchOptions::default())
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(1, 64, 1), stone())
            .expect("stages");
        assert!(matches!(
            batch.set_block(BlockPos::new(4, 64, 0), stone()),
            Err(SdkError::InvalidArgument(_))
        ));
        assert_eq!(batch.len(), 1, "the refused call staged nothing");
    }

    #[test]
    fn region_limits_and_the_entry_cap_are_refused() {
        let too_wide = BatchRegion::new(
            world_id(),
            BlockPos::new(0, 0, 0),
            BlockPos::new(1 << 21, 0, 0),
        )
        .expect("ordered corners");
        let mut host = host_with(&region((0, 0, 0), (1, 1, 1)), &[(0, 0)], |_| {});
        assert!(matches!(
            host.open_batch(&owner("worldedit"), too_wide, BatchOptions::default()),
            Err(SdkError::InvalidArgument(_))
        ));
        let area = region((0, 64, 0), (3, 64, 3));
        let tiny = BatchOptions {
            max_entries: Some(1),
            ..BatchOptions::default()
        };
        let batch = host
            .open_batch(&owner("worldedit"), area, tiny)
            .expect("opens");
        let mut batch = batch;
        batch
            .set_block(BlockPos::new(0, 64, 0), stone())
            .expect("stages one");
        assert!(matches!(
            batch.set_block(BlockPos::new(1, 64, 0), stone()),
            Err(SdkError::InvalidArgument(_))
        ));
    }

    #[test]
    fn a_batch_of_a_missing_world_is_refused_and_writes_nothing() {
        let mut host = ReferenceBatchHost::new();
        let outcome = host.open_batch(
            &owner("worldedit"),
            region((0, 0, 0), (1, 1, 1)),
            BatchOptions::default(),
        );
        assert!(matches!(outcome, Err(SdkError::InvalidArgument(_))));
    }
}
