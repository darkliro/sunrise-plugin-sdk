//! Shared SMP host contracts, grouped by domain and re-exported together.
//!
//! The chat, escrow, profile, and provenance contracts each live in their own
//! module so a host can implement one without importing the others. This
//! module is the convenience surface for plugins that touch several SMP
//! features at once and want a single import path.

pub use crate::chat::{ChatChannel, ChatDelivery, ChatDeliveryHost};
pub use crate::escrow::{EscrowHost, EscrowState, EscrowTx};
pub use crate::profile::{PlayerProfile, PlayerProfileHost, ProfileProperty};
pub use crate::provenance::{ActorProvenance, ActorProvenanceHost};

pub use crate::{chat, escrow, profile, provenance};
