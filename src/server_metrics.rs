//! Host telemetry contracts: tick timing, memory, and world census snapshots.

use crate::identity::WorldId;
use crate::server::TickPhase;

/// Coarse category of a server tick phase.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TickPhaseKind {
    #[default]
    Idle,
    PreTick,
    Tick,
    PostTick,
}

impl TickPhaseKind {
    pub const fn new() -> Self {
        Self::Idle
    }

    pub const fn from_phase(phase: TickPhase) -> Self {
        match phase {
            TickPhase::Idle => Self::Idle,
            TickPhase::PreTick => Self::PreTick,
            TickPhase::Tick => Self::Tick,
            TickPhase::PostTick => Self::PostTick,
        }
    }
}

/// Time spent in one phase of a server tick.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TickPhaseSample {
    pub kind: TickPhaseKind,
    pub duration_nanos: u64,
}

impl TickPhaseSample {
    pub const fn new(kind: TickPhaseKind, duration_nanos: u64) -> Self {
        Self {
            kind,
            duration_nanos,
        }
    }
}

/// Timing of one complete server tick split by phase.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ServerTickSample {
    pub tick: u64,
    pub duration_nanos: u64,
    pub phases: Vec<TickPhaseSample>,
}

impl ServerTickSample {
    pub fn new(tick: u64, duration_nanos: u64, phases: Vec<TickPhaseSample>) -> Self {
        Self {
            tick,
            duration_nanos,
            phases,
        }
    }
}

/// Aggregate tick timing over the host's recent window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct TickStats {
    pub sample_count: u64,
    pub total_nanos: u64,
    pub average_nanos: u64,
    pub min_nanos: u64,
    pub max_nanos: u64,
    pub p50_nanos: u64,
    pub p95_nanos: u64,
    pub p99_nanos: u64,
}

impl TickStats {
    pub const fn new(
        sample_count: u64,
        average_nanos: u64,
        min_nanos: u64,
        max_nanos: u64,
        p50_nanos: u64,
        p95_nanos: u64,
        p99_nanos: u64,
    ) -> Self {
        Self {
            sample_count,
            total_nanos: average_nanos.saturating_mul(sample_count),
            average_nanos,
            min_nanos,
            max_nanos,
            p50_nanos,
            p95_nanos,
            p99_nanos,
        }
    }
}

/// Host memory counters. Sizes are bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MemoryStats {
    pub heap_used_bytes: u64,
    pub heap_committed_bytes: u64,
    pub heap_max_bytes: u64,
    pub non_heap_used_bytes: u64,
    pub gc_count: u64,
    pub gc_time_millis: u64,
}

impl MemoryStats {
    pub const fn new(
        heap_used_bytes: u64,
        heap_committed_bytes: u64,
        heap_max_bytes: u64,
        non_heap_used_bytes: u64,
        gc_count: u64,
        gc_time_millis: u64,
    ) -> Self {
        Self {
            heap_used_bytes,
            heap_committed_bytes,
            heap_max_bytes,
            non_heap_used_bytes,
            gc_count,
            gc_time_millis,
        }
    }
}

/// Loaded chunk and entity counts for one world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ChunkCensus {
    pub loaded_chunks: u64,
    pub ticket_chunks: u64,
    pub entity_count: u64,
    pub block_entity_count: u64,
}

impl ChunkCensus {
    pub const fn new(
        loaded_chunks: u64,
        ticket_chunks: u64,
        entity_count: u64,
        block_entity_count: u64,
    ) -> Self {
        Self {
            loaded_chunks,
            ticket_chunks,
            entity_count,
            block_entity_count,
        }
    }
}

/// Census entry for one world.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct WorldCensusEntry {
    pub world: WorldId,
    pub census: ChunkCensus,
}

impl WorldCensusEntry {
    pub fn new(world: WorldId, census: ChunkCensus) -> Self {
        Self { world, census }
    }
}

/// Census across every loaded world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct WorldCensus {
    pub worlds: Vec<WorldCensusEntry>,
}

impl WorldCensus {
    pub fn new(worlds: Vec<WorldCensusEntry>) -> Self {
        Self { worlds }
    }

    pub fn total_loaded_chunks(&self) -> u64 {
        self.worlds
            .iter()
            .map(|entry| entry.census.loaded_chunks)
            .sum()
    }

    pub fn total_entities(&self) -> u64 {
        self.worlds
            .iter()
            .map(|entry| entry.census.entity_count)
            .sum()
    }

    pub fn get(&self, world: &WorldId) -> Option<&ChunkCensus> {
        self.worlds
            .iter()
            .find(|entry| &entry.world == world)
            .map(|entry| &entry.census)
    }
}

/// Read-only host telemetry surface.
pub trait ServerMetricsHost {
    fn tick_stats(&self) -> TickStats;

    /// The most recent tick samples, newest first, capped to `limit`.
    fn tick_times_nanos(&self, limit: usize) -> Vec<ServerTickSample>;

    fn latest_tick(&self) -> Option<ServerTickSample>;

    fn memory_stats(&self) -> Option<MemoryStats>;

    fn world_census(&self) -> WorldCensus;
}
