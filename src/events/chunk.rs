//! Chunk lifecycle event payloads.

use crate::identity::WorldId;
use crate::spatial::ChunkPos;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChunkLoadEvent {
    pub world: WorldId,
    pub chunk: ChunkPos,
    pub is_new_chunk: bool,
}

impl ChunkLoadEvent {
    pub fn new(world: WorldId, chunk: ChunkPos, is_new_chunk: bool) -> Self {
        Self {
            world,
            chunk,
            is_new_chunk,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChunkUnloadEvent {
    pub world: WorldId,
    pub chunk: ChunkPos,
    pub save_chunk: bool,
}

impl ChunkUnloadEvent {
    pub fn new(world: WorldId, chunk: ChunkPos, save_chunk: bool) -> Self {
        Self {
            world,
            chunk,
            save_chunk,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChunkPopulateEvent {
    pub world: WorldId,
    pub chunk: ChunkPos,
}

impl ChunkPopulateEvent {
    pub fn new(world: WorldId, chunk: ChunkPos) -> Self {
        Self { world, chunk }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::event::{EventPriority, dispatch_event_observe};
    use crate::live_host::LiveServerHost;

    #[test]
    fn chunk_events_construct_with_expected_payloads() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let chunk = ChunkPos::new(-4, 7);

        let load = ChunkLoadEvent::new(world.clone(), chunk, true);
        assert_eq!(load.world, world);
        assert_eq!(load.chunk, chunk);
        assert!(load.is_new_chunk);

        let mut unload = ChunkUnloadEvent::new(world.clone(), chunk, true);
        unload.save_chunk = false;
        assert!(!unload.save_chunk);

        let populate = ChunkPopulateEvent::new(world.clone(), chunk);
        assert_eq!(populate.chunk, chunk);
        Ok(())
    }

    #[test]
    fn chunk_events_dispatch_through_host_event_bus() -> SdkResult<()> {
        let world = WorldId::new("overworld")?;
        let chunk = ChunkPos::new(2, -3);
        let mut host = LiveServerHost::new();
        host.subscribe(
            "chunky",
            EventPriority::Normal,
            |e: &mut ChunkLoadEvent, _| {
                e.is_new_chunk = false;
            },
        );

        let mut load = ChunkLoadEvent::new(world.clone(), chunk, true);
        let _ = dispatch_event_observe(&mut host, &mut load);
        assert!(!load.is_new_chunk);

        let mut unload = ChunkUnloadEvent::new(world.clone(), chunk, true);
        let _ = dispatch_event_observe(&mut host, &mut unload);
        assert!(unload.save_chunk);

        let mut populate = ChunkPopulateEvent::new(world, chunk);
        let _ = dispatch_event_observe(&mut host, &mut populate);
        assert_eq!(populate.chunk, chunk);
        Ok(())
    }
}
