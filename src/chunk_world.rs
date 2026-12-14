//! Chunk, world lifecycle, ticket and pre-generation capability.

use crate::error::{SdkError, SdkResult};
use crate::identity::WorldId;
use crate::spatial::ChunkPos;
use crate::world::{World, WorldUuid};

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

    fn cleanup_plugin(&mut self, plugin: &str) -> usize;
}
