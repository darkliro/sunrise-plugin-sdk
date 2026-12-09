use crate::entity::EntityId;
use crate::event::Cancellable;
use crate::identity::WorldId;
use crate::spatial::{BlockPos, ChunkPos, Location};

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorldLoadEvent {
    pub world: WorldId,
}

impl WorldLoadEvent {
    pub fn new(world: WorldId) -> Self {
        Self { world }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorldUnloadEvent {
    pub world: WorldId,
    cancelled: bool,
}

impl WorldUnloadEvent {
    pub fn new(world: WorldId) -> Self {
        Self {
            world,
            cancelled: false,
        }
    }
}

impl Cancellable for WorldUnloadEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorldSaveEvent {
    pub world: WorldId,
}

impl WorldSaveEvent {
    pub fn new(world: WorldId) -> Self {
        Self { world }
    }
}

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

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SpawnChangeEvent {
    pub world: WorldId,
    pub previous_location: Location,
    pub new_location: Location,
}

impl SpawnChangeEvent {
    pub fn new(world: WorldId, previous_location: Location, new_location: Location) -> Self {
        Self {
            world,
            previous_location,
            new_location,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PortalCreateReason {
    Fire,
    NetherPair,
    EndPlatform,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PortalCreateEvent {
    pub world: WorldId,
    pub blocks: Vec<BlockPos>,
    pub reason: PortalCreateReason,
    pub entity: Option<EntityId>,
    cancelled: bool,
}

impl PortalCreateEvent {
    pub fn new(
        world: WorldId,
        blocks: Vec<BlockPos>,
        reason: PortalCreateReason,
        entity: Option<EntityId>,
    ) -> Self {
        Self {
            world,
            blocks,
            reason,
            entity,
            cancelled: false,
        }
    }
}

impl Cancellable for PortalCreateEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WeatherChangeEvent {
    pub world: WorldId,
    pub to_weather_state: bool,
    cancelled: bool,
}

impl WeatherChangeEvent {
    pub fn new(world: WorldId, to_weather_state: bool) -> Self {
        Self {
            world,
            to_weather_state,
            cancelled: false,
        }
    }
}

impl Cancellable for WeatherChangeEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ThunderChangeEvent {
    pub world: WorldId,
    pub to_thunder_state: bool,
    cancelled: bool,
}

impl ThunderChangeEvent {
    pub fn new(world: WorldId, to_thunder_state: bool) -> Self {
        Self {
            world,
            to_thunder_state,
            cancelled: false,
        }
    }
}

impl Cancellable for ThunderChangeEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LightningStrikeCause {
    Weather,
    Command,
    Trident,
    Trap,
    Spawner,
    Custom,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LightningStrikeEvent {
    pub world: WorldId,
    pub lightning: EntityId,
    pub location: Location,
    pub cause: LightningStrikeCause,
    cancelled: bool,
}

impl LightningStrikeEvent {
    pub fn new(
        world: WorldId,
        lightning: EntityId,
        location: Location,
        cause: LightningStrikeCause,
    ) -> Self {
        Self {
            world,
            lightning,
            location,
            cause,
            cancelled: false,
        }
    }
}

impl Cancellable for LightningStrikeEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventPriority, dispatch_event};
    use crate::live_host::LiveServerHost;

    fn world(name: &str) -> WorldId {
        match WorldId::new(name) {
            Ok(id) => id,
            Err(err) => panic!("valid world id: {err}"),
        }
    }

    #[test]
    fn world_lifecycle_and_chunk_events_construct_and_dispatch() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut()
            .subscribe("w", EventPriority::Normal, |e: &mut ChunkLoadEvent, _| {
                e.is_new_chunk = false;
            });

        let load = WorldLoadEvent::new(world("overworld"));
        assert_eq!(load.world.as_str(), "overworld");

        let save = WorldSaveEvent::new(world("overworld"));
        assert_eq!(save.world.as_str(), "overworld");

        let mut chunk_load = ChunkLoadEvent::new(world("overworld"), ChunkPos::new(3, -2), true);
        let _ = dispatch_event(&mut host, &mut chunk_load);
        assert_eq!(chunk_load.chunk, ChunkPos::new(3, -2));
        assert!(!chunk_load.is_new_chunk);

        let chunk_unload = ChunkUnloadEvent::new(world("overworld"), ChunkPos::new(3, -2), true);
        assert!(chunk_unload.save_chunk);

        let chunk_pop = ChunkPopulateEvent::new(world("overworld"), ChunkPos::new(1, 1));
        assert_eq!(chunk_pop.chunk, ChunkPos::new(1, 1));

        let prev = Location::new(world("overworld"), 0.0, 64.0, 0.0, 0.0, 0.0);
        let next = Location::new(world("overworld"), 10.0, 70.0, -5.0, 0.0, 0.0);
        let spawn = SpawnChangeEvent::new(world("overworld"), prev.clone(), next.clone());
        assert_eq!(spawn.previous_location, prev);
        assert_eq!(spawn.new_location, next);
    }

    #[test]
    fn cancellable_world_events_respect_bus_cancellation() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable(
            "w",
            EventPriority::Normal,
            false,
            |e: &mut WorldUnloadEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "w",
            EventPriority::Normal,
            false,
            |e: &mut PortalCreateEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "w",
            EventPriority::Normal,
            false,
            |e: &mut WeatherChangeEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "w",
            EventPriority::Normal,
            false,
            |e: &mut ThunderChangeEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "w",
            EventPriority::Normal,
            false,
            |e: &mut LightningStrikeEvent, _| {
                e.set_cancelled(true);
            },
        );

        let mut unload = WorldUnloadEvent::new(world("nether"));
        assert!(!unload.is_cancelled());
        let _ = dispatch_event(&mut host, &mut unload);
        assert!(unload.is_cancelled());

        let mut portal = PortalCreateEvent::new(
            world("overworld"),
            vec![BlockPos::new(0, 64, 0)],
            PortalCreateReason::Fire,
            Some(EntityId(7)),
        );
        let _ = dispatch_event(&mut host, &mut portal);
        assert!(portal.is_cancelled());

        let mut weather = WeatherChangeEvent::new(world("overworld"), true);
        let _ = dispatch_event(&mut host, &mut weather);
        assert!(weather.is_cancelled());

        let mut thunder = ThunderChangeEvent::new(world("overworld"), true);
        let _ = dispatch_event(&mut host, &mut thunder);
        assert!(thunder.is_cancelled());

        let mut strike = LightningStrikeEvent::new(
            world("overworld"),
            EntityId(99),
            Location::new(world("overworld"), 1.0, 64.0, 2.0, 0.0, 0.0),
            LightningStrikeCause::Weather,
        );
        let _ = dispatch_event(&mut host, &mut strike);
        assert!(strike.is_cancelled());
    }
}
