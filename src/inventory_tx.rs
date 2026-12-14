//! Atomic inventory transactions with total-order locking and stale-inventory detection.

use std::fmt;

use crate::entity::EntityId;
use crate::identity::PlayerId;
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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum InventoryRef {
    Player(PlayerId),
    Container(WorldUuid, BlockPos),
    Entity(EntityId),
}

/// One slot in a transaction; slot numbers include cursor/open-view slots.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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

    fn abort_plugin_transactions(&mut self, plugin: &str) -> usize;

    fn on_player_disconnect(&mut self, player: PlayerId) -> usize;
}

#[cfg(test)]
mod tests {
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

        fn abort_plugin_transactions(&mut self, plugin: &str) -> usize {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let cutoff = owner_generation_ceiling();
            let before = state.open;
            state.revoked_before.insert(plugin.to_owned(), cutoff);
            state.locks.clear();
            state.open = 0;
            before
        }

        fn on_player_disconnect(&mut self, player: PlayerId) -> usize {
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
        host.put(from.clone(), 5);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from.clone(), to.clone()]).expect("reserve");
        tx.transfer(from.clone(), to.clone(), 3).expect("stage");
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
        host.put(from.clone(), 4);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from.clone(), to.clone()]).expect("reserve");
        tx.transfer(from.clone(), to.clone(), 2).expect("stage");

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
        host.put(from.clone(), 6);
        let mut tx = host.begin_transaction(&owner).expect("begin");
        tx.reserve(&[from.clone(), to.clone()]).expect("reserve");
        tx.transfer(from.clone(), to.clone(), 6).expect("stage");
        host.on_player_disconnect(alice);
        assert_eq!(tx.commit(), Err(TxError::StaleInventory));
        assert_eq!(host.amount(&from), 6);
        assert_eq!(host.amount(&to), 0);
        host.assert_released();
    }

    #[test]
    fn revoked_generation_rejects_begin_and_fresh_generation_is_accepted() {
        let mut host = MockTxHost::new();
        let old = InventoryTxOwner::with_generation("shop", next_owner_generation());
        host.abort_plugin_transactions("shop");
        assert!(matches!(
            host.begin_transaction(&old),
            Err(TxError::OwnerRevoked)
        ));
        let fresh = InventoryTxOwner::with_generation("shop", next_owner_generation());
        assert!(host.begin_transaction(&fresh).is_ok());
        let _ = InventoryRef::Container(WorldUuid::new(1), BlockPos::new(0, 64, 0));
        let _ = InventoryRef::Entity(EntityId::new(9));
    }
}
