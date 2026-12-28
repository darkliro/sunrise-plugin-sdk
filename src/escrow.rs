//! Atomic escrow transaction host contract.

use crate::error::SdkResult;
use crate::identity::PlayerId;
use crate::pdc::NamespacedKey;

/// Lifecycle state of an escrow transaction.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EscrowState {
    #[default]
    Pending,
    Committed,
    Cancelled,
    Failed,
}

impl EscrowState {
    pub const fn new() -> Self {
        Self::Pending
    }

    pub const fn is_final(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

/// One escrow transfer between two players.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct EscrowTx {
    pub id: u64,
    pub from: PlayerId,
    pub to: PlayerId,
    pub amount: u64,
    pub currency: NamespacedKey,
    pub memo: Option<String>,
    pub state: EscrowState,
}

impl EscrowTx {
    pub fn new(from: PlayerId, to: PlayerId, amount: u64, currency: NamespacedKey) -> Self {
        Self {
            id: 0,
            from,
            to,
            amount,
            currency,
            memo: None,
            state: EscrowState::Pending,
        }
    }

    pub fn with_id(mut self, id: u64) -> Self {
        self.id = id;
        self
    }

    pub fn with_memo(mut self, memo: impl Into<String>) -> Self {
        self.memo = Some(memo.into());
        self
    }
}

/// Host surface for creating and resolving escrow transactions.
pub trait EscrowHost {
    /// Locks the transfer and returns its assigned transaction id.
    fn begin_escrow(&mut self, tx: EscrowTx) -> SdkResult<u64>;

    fn commit_escrow(&mut self, tx_id: u64) -> SdkResult<bool>;

    fn cancel_escrow(&mut self, tx_id: u64) -> SdkResult<bool>;

    fn escrow(&self, tx_id: u64) -> Option<EscrowTx>;
}
