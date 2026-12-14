//! Atomic inventory transactions with total-order locking and stale-inventory detection.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::capabilities::HostTeardownToken;
use crate::entity::EntityId;
use crate::identity::PlayerId;
use crate::inventory::Inventory;
use crate::item::ItemStack;
use crate::plugin::owner_generation_ceiling;
use crate::spatial::BlockPos;
use crate::world::WorldUuid;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged inventory transaction token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::inventory_tx::InventoryTxOwner;
    /// let _ = InventoryTxOwner::new("rogue");
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::inventory_tx::InventoryTxOwner;
    /// let _ = InventoryTxOwner::default();
    /// ```
    ///
    /// ```compile_fail
    /// use sunrise_plugin_sdk::prelude::*;
    /// fn takes(_: InventoryTxOwner) {}
    /// ```
    InventoryTxOwner
);

/// One inventory addressed by the transaction host.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum InventoryRef {
    Player(PlayerId),
    Container(WorldUuid, BlockPos),
    Entity(EntityId),
}

impl InventoryRef {
    const fn order_rank(self) -> u8 {
        match self {
            Self::Player(_) => 0,
            Self::Container(_, _) => 1,
            Self::Entity(_) => 2,
        }
    }
}

impl PartialOrd for InventoryRef {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for InventoryRef {
    fn cmp(&self, other: &Self) -> Ordering {
        let rank = self.order_rank().cmp(&other.order_rank());
        if rank != Ordering::Equal {
            return rank;
        }
        match (self, other) {
            (Self::Player(left), Self::Player(right)) => left.cmp(right),
            (Self::Container(left_world, left), Self::Container(right_world, right)) => {
                left_world.cmp(right_world).then_with(|| {
                    (left.x, left.y, left.z).cmp(&(right.x, right.y, right.z))
                })
            }
            (Self::Entity(left), Self::Entity(right)) => left.cmp(right),
            _ => Ordering::Equal,
        }
    }
}

/// One slot in a transaction; slot numbers include cursor/open-view slots.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct InventorySlot {
    pub inventory: InventoryRef,
    pub slot: u16,
}

impl InventorySlot {
    pub fn new(inventory: InventoryRef, slot: u16) -> Self {
        Self { inventory, slot }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TxError {
    TxConflict,
    OwnerRevoked,
    StaleInventory,
    InsufficientItems,
    CapacityExceeded,
}

impl fmt::Display for TxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TxConflict => write!(f, "inventory transaction conflict"),
            Self::OwnerRevoked => write!(f, "inventory transaction owner was revoked"),
            Self::StaleInventory => write!(f, "inventory is stale or no longer loaded"),
            Self::InsufficientItems => write!(f, "insufficient items for transaction"),
            Self::CapacityExceeded => write!(f, "transaction exceeds inventory capacity"),
        }
    }
}

impl std::error::Error for TxError {}

/// One open, lock-and-validate inventory transaction.
pub trait InventoryTx {
    /// Locks the touched inventories in total order and validates availability/capacity.
    fn reserve(&mut self, slots: &[InventorySlot]) -> Result<(), TxError>;

    /// Stages an item transfer; nothing moves until [`commit`](Self::commit).
    fn transfer(
        &mut self,
        from: InventorySlot,
        to: InventorySlot,
        amount: u16,
    ) -> Result<(), TxError>;

    /// Applies every staged transfer atomically.
    fn commit(&mut self) -> Result<(), TxError>;

    /// Aborts and releases every lock.
    fn abort(&mut self);
}

/// Host capability for anti-dupe inventory transactions.
pub trait InventoryTxHost {
    fn begin_transaction(
        &mut self,
        owner: &InventoryTxOwner,
    ) -> Result<Box<dyn InventoryTx>, TxError>;

    fn transaction_count(&self, owner: &InventoryTxOwner) -> usize;

    fn abort_plugin_transactions(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;

    fn on_player_disconnect(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TxStatus {
    Open,
    Revoked,
    Stale,
}

struct OpenTx {
    plugin: String,
    generation: u64,
    locks: BTreeSet<InventoryRef>,
    status: TxStatus,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ClickKind {
    Click,
    Drag,
}

struct ClickScope {
    kind: ClickKind,
    #[allow(dead_code)]
    player: PlayerId,
    slots: BTreeSet<InventorySlot>,
    suppressed: bool,
}

struct EngineState {
    inventories: BTreeMap<InventoryRef, BTreeMap<u16, ItemStack>>,
    double_chests: BTreeMap<InventoryRef, InventoryRef>,
    stale: BTreeSet<InventoryRef>,
    locks: BTreeSet<InventoryRef>,
    open_txs: BTreeMap<u64, OpenTx>,
    next_tx_id: u64,
    revoked_before: BTreeMap<String, u64>,
    dispatch_depth: usize,
    committing: bool,
    click_scopes: Vec<ClickScope>,
    click_suppressed: bool,
    panic_on_commit: bool,
}

impl Default for EngineState {
    fn default() -> Self {
        Self {
            inventories: BTreeMap::new(),
            double_chests: BTreeMap::new(),
            stale: BTreeSet::new(),
            locks: BTreeSet::new(),
            open_txs: BTreeMap::new(),
            next_tx_id: 1,
            revoked_before: BTreeMap::new(),
            dispatch_depth: 0,
            committing: false,
            click_scopes: Vec::new(),
            click_suppressed: false,
            panic_on_commit: false,
        }
    }
}

impl EngineState {
    fn canonical(&self, reference: InventoryRef) -> InventoryRef {
        let mut current = reference;
        for _ in 0..64 {
            let Some(&next) = self.double_chests.get(&current) else {
                break;
            };
            if next == current {
                break;
            }
            current = next;
        }
        current
    }

    fn canonical_slot(&self, slot: InventorySlot) -> InventorySlot {
        InventorySlot {
            inventory: self.canonical(slot.inventory),
            slot: slot.slot,
        }
    }

    fn is_revoked(&self, plugin: &str, generation: u64) -> bool {
        self.revoked_before
            .get(plugin)
            .is_some_and(|cutoff| generation <= *cutoff)
    }

    fn abort_matching(&mut self, predicate: impl Fn(&OpenTx) -> bool, status: TxStatus) -> usize {
        let mut released = Vec::new();
        let mut count = 0;
        for tx in self.open_txs.values_mut() {
            if tx.status == TxStatus::Open && predicate(tx) {
                released.push(std::mem::take(&mut tx.locks));
                tx.status = status;
                count += 1;
            }
        }
        for locks in released {
            for reference in locks {
                self.locks.remove(&reference);
            }
        }
        count
    }
}

fn read_virtual(
    state: &EngineState,
    working: &BTreeMap<InventorySlot, Option<ItemStack>>,
    slot: InventorySlot,
) -> Option<ItemStack> {
    match working.get(&slot) {
        Some(entry) => entry.clone(),
        None => state
            .inventories
            .get(&slot.inventory)
            .and_then(|inventory| inventory.get(&slot.slot))
            .cloned(),
    }
}

fn write_slot(state: &mut EngineState, slot: InventorySlot, entry: &Option<ItemStack>) {
    match entry {
        Some(item) => {
            state
                .inventories
                .entry(slot.inventory)
                .or_default()
                .insert(slot.slot, item.clone());
        }
        None => {
            if let Some(inventory) = state.inventories.get_mut(&slot.inventory) {
                inventory.remove(&slot.slot);
            }
        }
    }
}

fn apply_moves(
    state: &EngineState,
    moves: &[StagedMove],
) -> Result<BTreeMap<InventorySlot, Option<ItemStack>>, TxError> {
    let mut working: BTreeMap<InventorySlot, Option<ItemStack>> = BTreeMap::new();
    for movement in moves {
        if movement.from == movement.to {
            let available = read_virtual(state, &working, movement.from)
                .map_or(0, |item| u16::from(item.amount));
            if available < movement.amount {
                return Err(TxError::InsufficientItems);
            }
            continue;
        }
        let Some(source) = read_virtual(state, &working, movement.from) else {
            return Err(TxError::InsufficientItems);
        };
        if u16::from(source.amount) < movement.amount {
            return Err(TxError::InsufficientItems);
        }
        let amount = u8::try_from(movement.amount).map_err(|_| TxError::InsufficientItems)?;
        let destination = read_virtual(state, &working, movement.to);
        match destination {
            Some(mut target) => {
                if !target.can_stack_with(&source) {
                    return Err(TxError::CapacityExceeded);
                }
                let total = u16::from(target.amount)
                    .checked_add(movement.amount)
                    .ok_or(TxError::CapacityExceeded)?;
                if total > u16::from(target.max_stack_size()) {
                    return Err(TxError::CapacityExceeded);
                }
                target.amount = u8::try_from(total).map_err(|_| TxError::CapacityExceeded)?;
                working.insert(movement.to, Some(target));
            }
            None => {
                if movement.amount > u16::from(source.max_stack_size()) {
                    return Err(TxError::CapacityExceeded);
                }
                let mut target = source.clone();
                target.amount = amount;
                working.insert(movement.to, Some(target));
            }
        }
        let remaining = source.amount - amount;
        if remaining == 0 {
            working.insert(movement.from, None);
        } else {
            let mut source_item = source;
            source_item.amount = remaining;
            working.insert(movement.from, Some(source_item));
        }
    }
    Ok(working)
}

#[derive(Clone)]
struct StagedMove {
    from: InventorySlot,
    to: InventorySlot,
    amount: u16,
}

/// Reference owner-scoped engine for lock-and-validate inventory transactions.
///
/// `reserve` locks whole inventories in canonical total order; `transfer` only stages moves
/// against a virtual snapshot and never mutates or escrows live items. `commit` revalidates and
/// applies every staged move atomically, with a rollback snapshot if the host panics mid-apply.
#[derive(Clone, Default)]
pub struct InventoryTxEngine {
    state: Arc<Mutex<EngineState>>,
}

impl InventoryTxEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, EngineState> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Maps the non-primary half of a double chest to its primary block position.
    pub fn register_double_chest(
        &mut self,
        world: WorldUuid,
        primary: BlockPos,
        secondary: BlockPos,
    ) {
        let mut state = self.lock();
        let primary_ref = state.canonical(InventoryRef::Container(world, primary));
        let secondary_ref = state.canonical(InventoryRef::Container(world, secondary));
        if primary_ref == secondary_ref {
            return;
        }
        state.double_chests.insert(secondary_ref, primary_ref);
        if state.stale.remove(&secondary_ref) {
            state.stale.insert(primary_ref);
        }
        if let Some(secondary_inventory) = state.inventories.remove(&secondary_ref) {
            let primary_inventory = state.inventories.entry(primary_ref).or_default();
            for (slot, item) in secondary_inventory {
                let mut target = slot;
                while primary_inventory.contains_key(&target) {
                    let Some(next) = target.checked_add(1) else {
                        break;
                    };
                    target = next;
                }
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    primary_inventory.entry(target)
                {
                    slot.insert(item);
                }
            }
        }
    }

    #[must_use]
    pub fn canonical_inventory(&self, reference: InventoryRef) -> InventoryRef {
        self.lock().canonical(reference)
    }

    /// Replaces one canonical slot; `None` or an empty stack clears it.
    pub fn set_item(&mut self, slot: InventorySlot, item: Option<ItemStack>) {
        let mut state = self.lock();
        let slot = state.canonical_slot(slot);
        match item.filter(|stack| !stack.is_empty()) {
            Some(item) => {
                state
                    .inventories
                    .entry(slot.inventory)
                    .or_default()
                    .insert(slot.slot, item);
            }
            None => {
                if let Some(inventory) = state.inventories.get_mut(&slot.inventory) {
                    inventory.remove(&slot.slot);
                }
            }
        }
    }

    #[must_use]
    pub fn get_item(&self, slot: &InventorySlot) -> Option<ItemStack> {
        let state = self.lock();
        let slot = state.canonical_slot(*slot);
        state
            .inventories
            .get(&slot.inventory)
            .and_then(|inventory| inventory.get(&slot.slot))
            .cloned()
    }

    /// Loads the non-empty slots of `inventory` into a canonical reference and clears stale state.
    pub fn load_inventory(&mut self, reference: InventoryRef, inventory: &Inventory) {
        let mut state = self.lock();
        let reference = state.canonical(reference);
        state.stale.remove(&reference);
        let mut contents = BTreeMap::new();
        for (index, item) in inventory.get_contents().into_iter().enumerate() {
            if let Some(item) = item.filter(|stack| !stack.is_empty()) {
                let Ok(slot) = u16::try_from(index) else {
                    break;
                };
                contents.insert(slot, item);
            }
        }
        state.inventories.insert(reference, contents);
    }

    /// Marks one inventory stale, aborts every open transaction touching it, and returns the count.
    pub fn invalidate(&mut self, reference: InventoryRef) -> usize {
        let mut state = self.lock();
        let reference = state.canonical(reference);
        state.stale.insert(reference);
        state.abort_matching(|tx| tx.locks.contains(&reference), TxStatus::Stale)
    }

    /// Clears stale state for one inventory, e.g. after a container reload.
    pub fn restore(&mut self, reference: InventoryRef) {
        let mut state = self.lock();
        let reference = state.canonical(reference);
        state.stale.remove(&reference);
    }

    #[must_use]
    pub fn is_stale(&self, reference: InventoryRef) -> bool {
        let state = self.lock();
        let reference = state.canonical(reference);
        state.stale.contains(&reference)
    }

    /// Marks a container stale after its block is broken or replaced.
    pub fn on_block_change(&mut self, world: WorldUuid, pos: BlockPos) -> usize {
        self.invalidate(InventoryRef::Container(world, pos))
    }

    /// Marks an unloaded container stale.
    pub fn on_container_unload(&mut self, world: WorldUuid, pos: BlockPos) -> usize {
        self.invalidate(InventoryRef::Container(world, pos))
    }

    /// Marks every loaded container in `world` stale.
    pub fn on_world_unload(&mut self, world: WorldUuid) -> usize {
        let mut state = self.lock();
        let mut targets: BTreeSet<InventoryRef> = state
            .inventories
            .keys()
            .copied()
            .filter(|reference| matches!(reference, InventoryRef::Container(id, _) if *id == world))
            .collect();
        targets.extend(
            state
                .locks
                .iter()
                .copied()
                .filter(|reference| matches!(reference, InventoryRef::Container(id, _) if *id == world)),
        );
        let mut aborted = 0;
        for reference in targets {
            state.stale.insert(reference);
            aborted += state.abort_matching(
                |tx| tx.locks.contains(&reference),
                TxStatus::Stale,
            );
        }
        aborted
    }

    /// Marks an entity inventory stale when that entity dies or is removed.
    pub fn on_entity_death(&mut self, entity: EntityId) -> usize {
        self.invalidate(InventoryRef::Entity(entity))
    }

    /// Marks a player inventory stale when that player dies.
    pub fn on_player_death(&mut self, player: PlayerId) -> usize {
        self.invalidate(InventoryRef::Player(player))
    }

    /// Aliases disconnect for quit handlers.
    pub fn on_player_quit(&mut self, player: PlayerId) -> usize {
        self.invalidate(InventoryRef::Player(player))
    }

    /// Clears stale state when a player joins again.
    pub fn on_player_join(&mut self, player: PlayerId) {
        self.restore(InventoryRef::Player(player));
    }

    #[must_use]
    pub fn dispatch_depth(&self) -> usize {
        self.lock().dispatch_depth
    }

    pub fn set_dispatch_depth(&mut self, depth: usize) {
        self.lock().dispatch_depth = depth;
    }

    pub fn enter_dispatch(&mut self) -> Result<(), TxError> {
        let mut state = self.lock();
        state.dispatch_depth = state.dispatch_depth.saturating_add(1);
        Ok(())
    }

    pub fn exit_dispatch(&mut self) {
        let mut state = self.lock();
        state.dispatch_depth = state.dispatch_depth.saturating_sub(1);
    }

    pub fn begin_click_event(&mut self, player: PlayerId, slots: &[InventorySlot]) {
        self.begin_click_scope(ClickKind::Click, player, slots);
    }

    pub fn begin_drag_event(&mut self, player: PlayerId, slots: &[InventorySlot]) {
        self.begin_click_scope(ClickKind::Drag, player, slots);
    }

    fn begin_click_scope(&mut self, kind: ClickKind, player: PlayerId, slots: &[InventorySlot]) {
        let mut state = self.lock();
        let slots: BTreeSet<InventorySlot> = slots
            .iter()
            .map(|slot| state.canonical_slot(*slot))
            .collect();
        state.click_scopes.push(ClickScope {
            kind,
            player,
            slots,
            suppressed: false,
        });
    }

    pub fn end_click_event(&mut self) -> bool {
        self.end_click_scope(ClickKind::Click)
    }

    pub fn end_drag_event(&mut self) -> bool {
        self.end_click_scope(ClickKind::Drag)
    }

    fn end_click_scope(&mut self, kind: ClickKind) -> bool {
        let mut state = self.lock();
        let Some(index) = state
            .click_scopes
            .iter()
            .rposition(|scope| scope.kind == kind)
        else {
            return false;
        };
        let scope = state.click_scopes.remove(index);
        if scope.suppressed {
            state.click_suppressed = true;
        }
        scope.suppressed
    }

    #[must_use]
    pub fn click_suppressed(&self) -> bool {
        self.lock().click_suppressed
    }

    pub fn take_click_suppressed(&mut self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.click_suppressed)
    }

    #[must_use]
    pub fn locked_inventories(&self) -> Vec<InventoryRef> {
        self.lock().locks.iter().copied().collect()
    }

    #[must_use]
    pub fn open_transaction_count(&self) -> usize {
        self.lock()
            .open_txs
            .values()
            .filter(|tx| tx.status == TxStatus::Open)
            .count()
    }

    /// Revokes `plugin`'s generation and aborts only that plugin's open transactions.
    pub fn abort_plugin_transactions_direct(&mut self, plugin: &str) -> usize {
        let mut state = self.lock();
        let cutoff = owner_generation_ceiling();
        state.revoked_before.insert(plugin.to_owned(), cutoff);
        state.abort_matching(|tx| tx.plugin == plugin, TxStatus::Revoked)
    }

    /// Test hook: panics after the first slot write during `commit`, exercising rollback.
    pub fn set_panic_on_commit(&mut self, panic: bool) {
        self.lock().panic_on_commit = panic;
    }
}

fn lock_shared(shared: &Mutex<EngineState>) -> MutexGuard<'_, EngineState> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn release_tx(id: u64, state: &mut EngineState) {
    if let Some(tx) = state.open_txs.remove(&id) {
        for reference in tx.locks {
            state.locks.remove(&reference);
        }
    }
}

struct EngineTx {
    shared: Arc<Mutex<EngineState>>,
    id: u64,
    plugin: String,
    generation: u64,
    reserved: bool,
    finished: bool,
    reserved_slots: BTreeSet<InventorySlot>,
    moves: Vec<StagedMove>,
}

impl EngineTx {
    fn open_status_error(&self, state: &EngineState) -> Option<TxError> {
        if state.is_revoked(&self.plugin, self.generation) {
            return Some(TxError::OwnerRevoked);
        }
        let tx = match state.open_txs.get(&self.id) {
            Some(tx) => tx,
            None => return Some(TxError::TxConflict),
        };
        match tx.status {
            TxStatus::Open => {
                if tx.locks.iter().any(|reference| state.stale.contains(reference)) {
                    Some(TxError::StaleInventory)
                } else {
                    None
                }
            }
            TxStatus::Revoked => Some(TxError::OwnerRevoked),
            TxStatus::Stale => Some(TxError::StaleInventory),
        }
    }
}

impl Drop for EngineTx {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if self.reserved {
            let mut state = lock_shared(&self.shared);
            release_tx(self.id, &mut state);
        }
        self.reserved = false;
        self.reserved_slots.clear();
        self.finished = true;
    }
}

impl InventoryTx for EngineTx {
    fn reserve(&mut self, slots: &[InventorySlot]) -> Result<(), TxError> {
        if self.finished || self.reserved {
            return Err(TxError::TxConflict);
        }
        let mut state = lock_shared(&self.shared);
        if state.is_revoked(&self.plugin, self.generation) {
            return Err(TxError::OwnerRevoked);
        }
        if state.committing {
            return Err(TxError::TxConflict);
        }
        let canonical_slots: Vec<InventorySlot> = slots
            .iter()
            .map(|slot| state.canonical_slot(*slot))
            .collect();
        let references: BTreeSet<InventoryRef> =
            canonical_slots.iter().map(|slot| slot.inventory).collect();
        if references
            .iter()
            .any(|reference| state.stale.contains(reference))
        {
            return Err(TxError::StaleInventory);
        }
        if references
            .iter()
            .any(|reference| state.locks.contains(reference))
        {
            return Err(TxError::TxConflict);
        }
        // Iterating the BTreeSet acquires locks in the canonical total order.
        for reference in &references {
            state.locks.insert(*reference);
        }
        state.open_txs.insert(
            self.id,
            OpenTx {
                plugin: self.plugin.clone(),
                generation: self.generation,
                locks: references,
                status: TxStatus::Open,
            },
        );
        self.reserved_slots = canonical_slots.into_iter().collect();
        self.reserved = true;
        Ok(())
    }

    fn transfer(
        &mut self,
        from: InventorySlot,
        to: InventorySlot,
        amount: u16,
    ) -> Result<(), TxError> {
        if self.finished || !self.reserved {
            return Err(TxError::TxConflict);
        }
        let state = lock_shared(&self.shared);
        if let Some(error) = self.open_status_error(&state) {
            return Err(error);
        }
        let from = state.canonical_slot(from);
        let to = state.canonical_slot(to);
        let Some(tx) = state.open_txs.get(&self.id) else {
            return Err(TxError::TxConflict);
        };
        if !tx.locks.contains(&from.inventory) || !tx.locks.contains(&to.inventory) {
            return Err(TxError::TxConflict);
        }
        if amount == 0 {
            return Ok(());
        }
        let mut candidate = self.moves.clone();
        candidate.push(StagedMove { from, to, amount });
        let _ = apply_moves(&state, &candidate)?;
        drop(state);
        self.moves.push(StagedMove { from, to, amount });
        Ok(())
    }

    fn commit(&mut self) -> Result<(), TxError> {
        if self.finished {
            return Err(TxError::TxConflict);
        }
        if !self.reserved {
            self.finished = true;
            return Err(TxError::TxConflict);
        }
        let mut state = lock_shared(&self.shared);
        if state.committing {
            return Err(TxError::TxConflict);
        }
        if let Some(error) = self.open_status_error(&state) {
            release_tx(self.id, &mut state);
            self.reserved = false;
            self.reserved_slots.clear();
            self.finished = true;
            return Err(error);
        }
        let working = match apply_moves(&state, &self.moves) {
            Ok(working) => working,
            Err(error) => {
                release_tx(self.id, &mut state);
                self.reserved = false;
                self.reserved_slots.clear();
                self.finished = true;
                return Err(error);
            }
        };
        let originals: Vec<(InventorySlot, Option<ItemStack>)> = working
            .keys()
            .map(|slot| {
                (
                    *slot,
                    state
                        .inventories
                        .get(&slot.inventory)
                        .and_then(|inventory| inventory.get(&slot.slot))
                        .cloned(),
                )
            })
            .collect();
        let panic_on_commit = state.panic_on_commit;
        state.committing = true;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            for (index, (slot, entry)) in working.iter().enumerate() {
                write_slot(&mut state, *slot, entry);
                if panic_on_commit && index == 0 {
                    panic!("simulated inventory commit panic");
                }
            }
        }));
        state.committing = false;
        if outcome.is_err() {
            for (slot, original) in originals {
                write_slot(&mut state, slot, &original);
            }
            release_tx(self.id, &mut state);
            self.reserved = false;
            self.reserved_slots.clear();
            self.finished = true;
            return Err(TxError::TxConflict);
        }
        let mut touched = self.reserved_slots.clone();
        for movement in &self.moves {
            touched.insert(movement.from);
            touched.insert(movement.to);
        }
        let mut suppressed = state.click_suppressed;
        for scope in &mut state.click_scopes {
            if !scope.slots.is_disjoint(&touched) {
                scope.suppressed = true;
                suppressed = true;
            }
        }
        state.click_suppressed = suppressed;
        release_tx(self.id, &mut state);
        self.reserved = false;
        self.reserved_slots.clear();
        self.finished = true;
        Ok(())
    }

    fn abort(&mut self) {
        if self.finished {
            return;
        }
        let mut state = lock_shared(&self.shared);
        release_tx(self.id, &mut state);
        self.reserved = false;
        self.reserved_slots.clear();
        self.finished = true;
    }
}

impl InventoryTxHost for InventoryTxEngine {
    fn begin_transaction(
        &mut self,
        owner: &InventoryTxOwner,
    ) -> Result<Box<dyn InventoryTx>, TxError> {
        let mut state = self.lock();
        if state.is_revoked(owner.plugin_name(), owner.generation()) {
            return Err(TxError::OwnerRevoked);
        }
        let id = state.next_tx_id;
        state.next_tx_id = state.next_tx_id.saturating_add(1);
        drop(state);
        Ok(Box::new(EngineTx {
            shared: Arc::clone(&self.state),
            id,
            plugin: owner.plugin_name().to_owned(),
            generation: owner.generation(),
            reserved: false,
            finished: false,
            reserved_slots: BTreeSet::new(),
            moves: Vec::new(),
        }))
    }

    fn transaction_count(&self, owner: &InventoryTxOwner) -> usize {
        let state = self.lock();
        if state.is_revoked(owner.plugin_name(), owner.generation()) {
            return 0;
        }
        state
            .open_txs
            .values()
            .filter(|tx| {
                tx.status == TxStatus::Open
                    && tx.plugin == owner.plugin_name()
                    && tx.generation == owner.generation()
            })
            .count()
    }

    fn abort_plugin_transactions(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.abort_plugin_transactions_direct(plugin)
    }

    fn on_player_disconnect(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize {
        self.invalidate(InventoryRef::Player(player))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::collections::{BTreeMap, BTreeSet};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::identity::PlayerId;
    use crate::plugin::{next_owner_generation, owner_generation_ceiling};
    use crate::spatial::BlockPos;

    #[derive(Default)]
    struct TxState {
        items: BTreeMap<(u32, u16), u32>,
        locks: BTreeSet<(u32, u16)>,
        open: usize,
        revoked_before: BTreeMap<String, u64>,
        stale_players: BTreeSet<PlayerId>,
        panic_commit: bool,
    }

    fn ref_key(inventory: &InventoryRef) -> u32 {
        match inventory {
            InventoryRef::Player(player) => (player.as_u128() & 0xffff_ffff) as u32,
            InventoryRef::Container(_, _) => 1,
            InventoryRef::Entity(entity) => entity.as_u64() as u32,
        }
    }

    fn slot_key(slot: &InventorySlot) -> (u32, u16) {
        (ref_key(&slot.inventory), slot.slot)
    }

    struct MockTx {
        state: Arc<Mutex<TxState>>,
        plugin: String,
        generation: u64,
        reserved: bool,
        finished: bool,
        moves: Vec<(InventorySlot, InventorySlot, u16)>,
    }

    impl Drop for MockTx {
        fn drop(&mut self) {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if self.reserved && !self.finished {
                state.locks.clear();
                state.open = state.open.saturating_sub(1);
            }
        }
    }

    impl InventoryTx for MockTx {
        fn reserve(&mut self, slots: &[InventorySlot]) -> Result<(), TxError> {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state
                .revoked_before
                .get(&self.plugin)
                .is_some_and(|cutoff| self.generation <= *cutoff)
            {
                return Err(TxError::OwnerRevoked);
            }
            if slots.iter().any(|slot| match &slot.inventory {
                InventoryRef::Player(player) => state.stale_players.contains(player),
                _ => false,
            }) {
                return Err(TxError::StaleInventory);
            }
            if self.reserved {
                return Err(TxError::TxConflict);
            }
            for slot in slots {
                state.locks.insert(slot_key(slot));
            }
            self.reserved = true;
            state.open += 1;
            Ok(())
        }

        fn transfer(
            &mut self,
            from: InventorySlot,
            to: InventorySlot,
            amount: u16,
        ) -> Result<(), TxError> {
            if self.finished {
                return Err(TxError::TxConflict);
            }
            self.moves.push((from, to, amount));
            Ok(())
        }

        fn commit(&mut self) -> Result<(), TxError> {
            if self.finished {
                return Err(TxError::TxConflict);
            }
            let snapshot = {
                let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state
                    .revoked_before
                    .get(&self.plugin)
                    .is_some_and(|cutoff| self.generation <= *cutoff)
                {
                    return Err(TxError::OwnerRevoked);
                }
                if state.stale_players.iter().any(|player| {
                    self.moves.iter().any(|(from, _, _)| {
                        matches!(from.inventory, InventoryRef::Player(id) if id == *player)
                    })
                }) {
                    return Err(TxError::StaleInventory);
                }
                for (from, _, amount) in &self.moves {
                    if state.items.get(&slot_key(from)).copied().unwrap_or(0) < u32::from(*amount) {
                        return Err(TxError::InsufficientItems);
                    }
                }
                state.items.clone()
            };
            let state_handle = Arc::clone(&self.state);
            let moves = self.moves.clone();
            let result = catch_unwind(AssertUnwindSafe(move || {
                let mut state = state_handle.lock().unwrap_or_else(|e| e.into_inner());
                let mut applied = 0;
                for (from, to, amount) in moves {
                    let from_key = slot_key(&from);
                    let to_key = slot_key(&to);
                    let available = state.items.get(&from_key).copied().unwrap_or(0);
                    if available < u32::from(amount) {
                        return Err(TxError::InsufficientItems);
                    }
                    state.items.insert(from_key, available - u32::from(amount));
                    let target = state.items.get(&to_key).copied().unwrap_or(0) + u32::from(amount);
                    state.items.insert(to_key, target);
                    applied += 1;
                    if state.panic_commit && applied == 1 {
                        panic!("mid-tx panic");
                    }
                }
                Ok(())
            }));
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(_) => {
                    state.items = snapshot;
                    Err(TxError::TxConflict)
                }
            };
            self.finished = true;
            if self.reserved {
                state.locks.clear();
                state.open = state.open.saturating_sub(1);
            }
            outcome
        }

        fn abort(&mut self) {
            if self.finished {
                return;
            }
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if self.reserved {
                state.locks.clear();
                state.open = state.open.saturating_sub(1);
            }
            self.finished = true;
        }
    }

    struct MockTxHost {
        state: Arc<Mutex<TxState>>,
    }

    impl MockTxHost {
        fn new() -> Self {
            Self {
                state: Arc::new(Mutex::new(TxState::default())),
            }
        }

        fn put(&self, slot: InventorySlot, amount: u32) {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .insert(slot_key(&slot), amount);
        }

        fn amount(&self, slot: &InventorySlot) -> u32 {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .get(&slot_key(slot))
                .copied()
                .unwrap_or(0)
        }

        fn assert_released(&self) {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            assert!(state.locks.is_empty(), "all locks must be released");
            assert_eq!(state.open, 0, "no open transactions may remain");
        }
    }

    impl InventoryTxHost for MockTxHost {
        fn begin_transaction(
            &mut self,
            owner: &InventoryTxOwner,
        ) -> Result<Box<dyn InventoryTx>, TxError> {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state
                .revoked_before
                .get(owner.plugin_name())
                .is_some_and(|cutoff| owner.generation() <= *cutoff)
            {
                return Err(TxError::OwnerRevoked);
            }
            drop(state);
            Ok(Box::new(MockTx {
                state: Arc::clone(&self.state),
                plugin: owner.plugin_name().to_owned(),
                generation: owner.generation(),
                reserved: false,
                finished: false,
                moves: Vec::new(),
            }))
        }

        fn transaction_count(&self, owner: &InventoryTxOwner) -> usize {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state
                .revoked_before
                .get(owner.plugin_name())
                .is_some_and(|cutoff| owner.generation() <= *cutoff)
            {
                0
            } else {
                state.open
            }
        }

        fn abort_plugin_transactions(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let cutoff = owner_generation_ceiling();
            let before = state.open;
            state.revoked_before.insert(plugin.to_owned(), cutoff);
            state.locks.clear();
            state.open = 0;
            before
        }

        fn on_player_disconnect(&mut self, _token: &HostTeardownToken, player: PlayerId) -> usize {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.stale_players.insert(player);
            let before = state.open;
            state.locks.clear();
            state.open = 0;
            before
        }
    }

    fn player_slot(player: u128, slot: u16) -> InventorySlot {
        InventorySlot::new(InventoryRef::Player(PlayerId::new(player)), slot)
    }

    #[test]
    fn panic_mid_tx_rolls_back_and_releases_locks() {
        let mut host = MockTxHost::new();
        let owner = InventoryTxOwner::with_generation("shop", next_owner_generation());
        let from = player_slot(1, 0);
        let to = player_slot(2, 0);
        host.put(from, 5);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 3).expect("stage");
        host.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .panic_commit = true;
        assert_eq!(tx.commit(), Err(TxError::TxConflict));
        assert_eq!(host.amount(&from), 5);
        assert_eq!(host.amount(&to), 0);
        host.assert_released();
    }

    #[test]
    fn concurrent_revoke_aborts_open_tx_without_mutation() {
        let mut host = MockTxHost::new();
        let owner = InventoryTxOwner::with_generation("shop", next_owner_generation());
        let from = player_slot(1, 0);
        let to = player_slot(2, 0);
        host.put(from, 4);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 2).expect("stage");

        let shared = Arc::clone(&host.state);
        let revoker = std::thread::spawn(move || {
            let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
            state
                .revoked_before
                .insert("shop".to_owned(), owner_generation_ceiling());
            state.locks.clear();
            state.open = 0;
        });
        revoker.join().expect("revoker thread");
        assert_eq!(tx.commit(), Err(TxError::OwnerRevoked));
        assert_eq!(host.amount(&from), 4);
        host.assert_released();
    }

    #[test]
    fn disconnect_mid_reserve_marks_tx_stale_and_conserves_items() {
        let mut host = MockTxHost::new();
        let owner = InventoryTxOwner::with_generation("shop", next_owner_generation());
        let alice = PlayerId::new(1);
        let from = InventorySlot::new(InventoryRef::Player(alice), 0);
        let to = player_slot(2, 0);
        host.put(from, 6);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 6).expect("stage");
        host.on_player_disconnect(&HostTeardownToken::new(), alice);
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(host.amount(&from), 6);
        assert_eq!(host.amount(&to), 0);
        host.assert_released();
    }

    #[test]
    fn revoked_generation_rejects_begin_and_fresh_generation_is_accepted() {
        let mut host = MockTxHost::new();
        let old = InventoryTxOwner::with_generation("shop", next_owner_generation());
        host.abort_plugin_transactions(&HostTeardownToken::new(), "shop");
        assert!(matches!(
            host.begin_transaction(&old),
            Err(TxError::OwnerRevoked)
        ));
        let fresh = InventoryTxOwner::with_generation("shop", next_owner_generation());
        assert!(host.begin_transaction(&fresh).is_ok());
        let _ = InventoryRef::Container(WorldUuid::new(1), BlockPos::new(0, 64, 0));
        let _ = InventoryRef::Entity(EntityId::new(9));
    }

    fn engine_item(name: &str, amount: u8) -> ItemStack {
        let material = crate::item::MaterialId::minecraft(name)
            .unwrap_or(crate::item::MaterialId::IRON_INGOT);
        ItemStack::new(material, amount).unwrap_or_else(|_| {
            ItemStack::new(crate::item::MaterialId::IRON_INGOT, 1)
                .unwrap_or_else(|_| unreachable!())
        })
    }

    fn engine_owner(plugin: &str) -> InventoryTxOwner {
        InventoryTxOwner::with_generation(plugin, next_owner_generation())
    }

    fn engine_slot(player: u128, slot: u16) -> InventorySlot {
        InventorySlot::new(InventoryRef::Player(PlayerId::new(player)), slot)
    }

    #[test]
    fn engine_locks_in_total_order_and_rejects_overlapping_reserve() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let container = InventorySlot::new(
            InventoryRef::Container(WorldUuid::new(7), BlockPos::new(1, 64, 2)),
            0,
        );
        let player = engine_slot(9, 0);
        let entity = InventorySlot::new(InventoryRef::Entity(EntityId::new(3)), 0);
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[container, entity, player])
            .expect("reserve");
        let locked = engine.locked_inventories();
        let mut expected = vec![
            player.inventory,
            container.inventory,
            entity.inventory,
        ];
        expected.sort();
        assert_eq!(locked, expected);
        assert_eq!(engine.open_transaction_count(), 1);

        let mut conflict = engine.begin_transaction(&owner).expect("begin");
        assert_eq!(
            conflict.reserve(&[player]),
            Err(TxError::TxConflict)
        );
        tx.abort();
        assert!(engine.locked_inventories().is_empty());
        assert_eq!(engine.open_transaction_count(), 0);
        conflict.reserve(&[player]).expect("lock released");
        conflict.abort();
    }

    #[test]
    fn engine_canonicalizes_double_chests_to_primary_block() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let world = WorldUuid::new(11);
        let primary = BlockPos::new(10, 64, 5);
        let secondary = BlockPos::new(11, 64, 5);
        engine.register_double_chest(world, primary, secondary);

        let secondary_slot = InventorySlot::new(
            InventoryRef::Container(world, secondary),
            0,
        );
        let player_slot = engine_slot(5, 0);
        engine.set_item(secondary_slot, Some(engine_item("diamond", 3)));
        assert_eq!(
            engine.canonical_inventory(InventoryRef::Container(world, secondary)),
            InventoryRef::Container(world, primary)
        );
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[secondary_slot, player_slot])
            .expect("reserve");
        assert_eq!(
            engine.locked_inventories(),
            vec![
                InventoryRef::Player(PlayerId::new(5)),
                InventoryRef::Container(world, primary),
            ]
        );
        tx.transfer(secondary_slot, player_slot, 2)
            .expect("stage");
        tx.commit().expect("commit");
        let primary_slot = InventorySlot::new(
            InventoryRef::Container(world, primary),
            0,
        );
        assert_eq!(
            engine.get_item(&primary_slot).map(|item| item.amount),
            Some(1)
        );
        assert_eq!(
            engine.get_item(&player_slot).map(|item| item.amount),
            Some(2)
        );
        assert!(engine.locked_inventories().is_empty());
    }

    #[test]
    fn engine_stages_without_escrow_and_conserves_items_across_disconnect() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let alice = PlayerId::new(1);
        let from = InventorySlot::new(InventoryRef::Player(alice), 0);
        let to = engine_slot(2, 0);
        engine.set_item(from, Some(engine_item("iron_ingot", 8)));
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 6).expect("stage");
        // Still reserved, no escrow: the source stack has not moved yet.
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(8));
        assert_eq!(engine.get_item(&to), None);
        assert_eq!(engine.on_player_disconnect(&HostTeardownToken::new(), alice), 1);
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(8));
        assert_eq!(engine.get_item(&to), None);
        assert!(engine.locked_inventories().is_empty());
        assert_eq!(engine.open_transaction_count(), 0);

        engine.on_player_join(alice);
        let mut retry = engine.begin_transaction(&owner).expect("begin");
        retry.reserve(&[from, to]).expect("reserve");
        retry.transfer(from, to, 6).expect("stage");
        retry.commit().expect("commit");
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(2));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(6));
    }

    #[test]
    fn engine_commit_is_atomic_and_reports_availability_and_capacity() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let from = engine_slot(1, 0);
        let to = engine_slot(2, 0);
        engine.set_item(from, Some(engine_item("emerald", 10)));
        engine.set_item(to, Some(engine_item("emerald", 2)));
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 4).expect("stage");
        tx.commit().expect("commit");
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(6));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(6));

        let mut insufficient = engine.begin_transaction(&owner).expect("begin");
        insufficient.reserve(&[from, to]).expect("reserve");
        assert_eq!(
            insufficient.transfer(from, to, 7),
            Err(TxError::InsufficientItems)
        );
        insufficient.abort();
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(6));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(6));

        engine.set_item(to, Some(engine_item("emerald", 63)));
        let mut full = engine.begin_transaction(&owner).expect("begin");
        full.reserve(&[from, to]).expect("reserve");
        assert_eq!(full.transfer(from, to, 1), Ok(()));
        assert_eq!(
            full.transfer(from, to, 1),
            Err(TxError::CapacityExceeded)
        );
        full.abort();
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(6));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(63));

        engine.set_item(to, Some(engine_item("diamond", 1)));
        let mut mismatch = engine.begin_transaction(&owner).expect("begin");
        mismatch.reserve(&[from, to]).expect("reserve");
        assert_eq!(
            mismatch.transfer(from, to, 1),
            Err(TxError::CapacityExceeded)
        );
        mismatch.abort();
    }

    #[test]
    fn engine_allows_dispatch_depth_and_rejects_nested_commit() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let from = engine_slot(1, 0);
        let to = engine_slot(2, 0);
        engine.set_item(from, Some(engine_item("gold_ingot", 5)));
        engine.set_dispatch_depth(1);
        engine.enter_dispatch().expect("enter");
        assert_eq!(engine.dispatch_depth(), 2);
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 2).expect("stage");
        tx.commit().expect("commit inside dispatch");
        assert_eq!(tx.commit(), Err(TxError::TxConflict));
        engine.exit_dispatch();
        engine.set_dispatch_depth(0);
        assert_eq!(engine.dispatch_depth(), 0);
    }

    #[test]
    fn engine_click_and_drag_commit_suppresses_vanilla_mutation() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let from = engine_slot(1, 0);
        let to = engine_slot(1, 1);
        engine.set_item(from, Some(engine_item("bread", 5)));

        engine.begin_click_event(PlayerId::new(1), &[from]);
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 2).expect("stage");
        tx.commit().expect("commit");
        assert!(engine.click_suppressed());
        assert!(engine.end_click_event());
        assert!(engine.take_click_suppressed());
        assert!(!engine.click_suppressed());

        engine.begin_drag_event(PlayerId::new(1), &[to]);
        let mut aborted = engine.begin_transaction(&owner).expect("begin");
        aborted.reserve(&[from, to]).expect("reserve");
        aborted.abort();
        assert!(!engine.end_drag_event());
        assert!(!engine.click_suppressed());

        engine.begin_click_event(PlayerId::new(1), &[to]);
        let mut drag = engine.begin_transaction(&owner).expect("begin");
        drag.reserve(&[from]).expect("reserve");
        drag.transfer(from, from, 1).expect("stage");
        drag.commit().expect("commit");
        assert!(!engine.end_click_event());
        assert!(!engine.click_suppressed());

        engine.begin_drag_event(PlayerId::new(1), &[from]);
        let mut drag_tx = engine.begin_transaction(&owner).expect("begin");
        drag_tx.reserve(&[from, to]).expect("reserve");
        drag_tx.transfer(from, to, 1).expect("stage");
        drag_tx.commit().expect("commit");
        assert!(engine.end_drag_event());
        assert!(engine.take_click_suppressed());
    }

    #[test]
    fn engine_stale_inventory_on_block_change_and_unload_conserves_items() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let world = WorldUuid::new(4);
        let chest = InventorySlot::new(
            InventoryRef::Container(world, BlockPos::new(2, 64, 2)),
            0,
        );
        let player = engine_slot(8, 0);
        engine.set_item(chest, Some(engine_item("stone", 12)));

        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[chest, player]).expect("reserve");
        tx.transfer(chest, player, 4).expect("stage");
        assert_eq!(engine.on_block_change(world, BlockPos::new(2, 64, 2)), 1);
        assert!(engine.is_stale(chest.inventory));
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(engine.get_item(&chest).map(|item| item.amount), Some(12));
        assert_eq!(engine.get_item(&player), None);
        assert!(engine.locked_inventories().is_empty());

        let mut rejected = engine.begin_transaction(&owner).expect("begin");
        assert_eq!(
            rejected.reserve(&[chest]),
            Err(TxError::StaleInventory)
        );
        engine.restore(chest.inventory);
        let mut reloaded = engine.begin_transaction(&owner).expect("begin");
        reloaded.reserve(&[chest]).expect("reserve after restore");
        reloaded.abort();

        engine.set_item(chest, Some(engine_item("stone", 12)));
        let mut unloading = engine.begin_transaction(&owner).expect("begin");
        unloading.reserve(&[chest, player]).expect("reserve");
        unloading.transfer(chest, player, 3).expect("stage");
        assert_eq!(
            engine.on_container_unload(world, BlockPos::new(2, 64, 2)),
            1
        );
        assert_eq!(unloading.commit(), Err(TxError::StaleInventory));
        assert_eq!(engine.get_item(&chest).map(|item| item.amount), Some(12));
        assert_eq!(engine.get_item(&player), None);
    }

    #[test]
    fn engine_stale_inventory_on_entity_death_and_player_quit() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let entity = InventorySlot::new(InventoryRef::Entity(EntityId::new(42)), 1);
        let player = engine_slot(3, 0);
        engine.set_item(entity, Some(engine_item("arrow", 9)));

        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[entity, player]).expect("reserve");
        tx.transfer(entity, player, 2).expect("stage");
        assert_eq!(engine.on_entity_death(EntityId::new(42)), 1);
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(engine.get_item(&entity).map(|item| item.amount), Some(9));
        assert_eq!(engine.get_item(&player), None);

        let mut quit = engine.begin_transaction(&owner).expect("begin");
        quit.reserve(&[player]).expect("reserve");
        quit.transfer(player, entity, 1).ok();
        assert_eq!(engine.on_player_quit(PlayerId::new(3)), 1);
        assert_eq!(quit.commit(), Err(TxError::StaleInventory));
        assert!(engine.locked_inventories().is_empty());
    }

    #[test]
    fn engine_panic_mid_commit_rolls_back_and_conserves_exactly() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let from = engine_slot(1, 0);
        let to = engine_slot(2, 0);
        engine.set_item(from, Some(engine_item("coal", 20)));
        engine.set_item(to, Some(engine_item("coal", 5)));
        engine.set_panic_on_commit(true);
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 10).expect("stage");
        assert_eq!(tx.commit(), Err(TxError::TxConflict));
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(20));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(5));
        assert!(engine.locked_inventories().is_empty());
        assert_eq!(engine.open_transaction_count(), 0);

        engine.set_panic_on_commit(false);
        let mut retry = engine.begin_transaction(&owner).expect("begin");
        retry.reserve(&[from, to]).expect("reserve");
        retry.transfer(from, to, 10).expect("stage");
        retry.commit().expect("commit");
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(10));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(15));
    }

    #[test]
    fn engine_direct_abort_revokes_only_target_plugin() {
        let mut engine = InventoryTxEngine::new();
        let shop = engine_owner("shop");
        let bank = engine_owner("bank");
        let shop_from = engine_slot(1, 0);
        let shop_to = engine_slot(2, 0);
        engine.set_item(shop_from, Some(engine_item("stone", 8)));
        let mut shop_tx = engine.begin_transaction(&shop).expect("begin");
        shop_tx.reserve(&[shop_from, shop_to]).expect("reserve");
        shop_tx.transfer(shop_from, shop_to, 2).expect("stage");
        let bank_from = engine_slot(3, 0);
        let bank_to = engine_slot(3, 1);
        engine.set_item(bank_from, Some(engine_item("dirt", 4)));
        let mut bank_tx = engine.begin_transaction(&bank).expect("begin");
        bank_tx.reserve(&[bank_from, bank_to]).expect("reserve");
        bank_tx.transfer(bank_from, bank_to, 2).expect("stage");

        assert_eq!(engine.abort_plugin_transactions_direct("shop"), 1);
        assert_eq!(shop_tx.commit(), Err(TxError::OwnerRevoked));
        bank_tx.commit().expect("other plugin unaffected");
        assert_eq!(engine.get_item(&bank_from).map(|item| item.amount), Some(2));
        assert_eq!(engine.get_item(&bank_to).map(|item| item.amount), Some(2));
        assert!(engine.locked_inventories().is_empty());
    }

    #[test]
    fn engine_revocation_aborts_open_transactions_and_accepts_fresh_generation() {
        let mut engine = InventoryTxEngine::new();
        let old = engine_owner("shop");
        let from = engine_slot(1, 0);
        let to = engine_slot(2, 0);
        engine.set_item(from, Some(engine_item("stone", 4)));
        let mut tx = engine.begin_transaction(&old).expect("begin");
        tx.reserve(&[from, to]).expect("reserve");
        tx.transfer(from, to, 2).expect("stage");
        assert_eq!(engine.abort_plugin_transactions(&HostTeardownToken::new(), "shop"), 1);
        assert_eq!(tx.commit(), Err(TxError::OwnerRevoked));
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(4));
        assert_eq!(engine.get_item(&to), None);
        assert!(engine.locked_inventories().is_empty());
        assert!(matches!(
            engine.begin_transaction(&old),
            Err(TxError::OwnerRevoked)
        ));
        let fresh = engine_owner("shop");
        let mut retry = engine.begin_transaction(&fresh).expect("fresh generation");
        retry.reserve(&[from, to]).expect("reserve");
        retry.transfer(from, to, 2).expect("stage");
        retry.commit().expect("commit");
        assert_eq!(engine.get_item(&from).map(|item| item.amount), Some(2));
        assert_eq!(engine.get_item(&to).map(|item| item.amount), Some(2));
    }

    #[test]
    fn engine_load_inventory_and_world_unload_mark_all_containers_stale() {
        let mut engine = InventoryTxEngine::new();
        let owner = engine_owner("shop");
        let world = WorldUuid::new(99);
        let chest = InventoryRef::Container(world, BlockPos::new(0, 64, 0));
        let mut inventory = crate::inventory::Inventory::new(crate::inventory::InventoryKind::Chest(1));
        let _ = inventory.set(0, Some(engine_item("bread", 3)));
        engine.load_inventory(chest, &inventory);
        assert_eq!(
            engine
                .get_item(&InventorySlot::new(chest, 0))
                .map(|item| item.amount),
            Some(3)
        );
        let mut tx = engine.begin_transaction(&owner).expect("begin");
        tx.reserve(&[InventorySlot::new(chest, 0)]).expect("reserve");
        assert_eq!(engine.on_world_unload(world), 1);
        assert!(engine.is_stale(chest));
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(
            engine
                .get_item(&InventorySlot::new(chest, 0))
                .map(|item| item.amount),
            Some(3)
        );
    }
}
