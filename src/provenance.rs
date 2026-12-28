//! Actor provenance host contract.

use crate::entity::EntityId;
use crate::error::SdkResult;
use crate::events::ActionSource;

/// Provenance recorded for an action or entity spawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ActorProvenance {
    pub actor: ActionSource,
    pub plugin: Option<String>,
    pub detail: Option<String>,
}

impl ActorProvenance {
    pub fn new(actor: ActionSource) -> Self {
        Self {
            actor,
            plugin: None,
            detail: None,
        }
    }

    pub fn with_plugin(mut self, plugin: impl Into<String>) -> Self {
        self.plugin = Some(plugin.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// Host surface for attributing an action or entity to its originating actor.
pub trait ActorProvenanceHost {
    fn current_provenance(&self) -> Option<ActorProvenance>;

    fn record_provenance(&mut self, provenance: ActorProvenance) -> SdkResult<()>;

    fn clear_provenance(&mut self);

    fn entity_provenance(&self, entity: EntityId) -> Option<ActorProvenance> {
        let _ = entity;
        None
    }
}
