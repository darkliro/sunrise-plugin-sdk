use std::collections::{BTreeMap, BTreeSet};

use crate::error::SdkResult;
use crate::identity::WorldId;
use crate::item::MaterialId;
use crate::pdc::NamespacedKey;
use crate::spatial::{BlockPos, ChunkPos, Location};
use crate::world_services::BoundingBox;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockState {
    pub material: MaterialId,
    pub properties: BTreeMap<String, String>,
}

impl BlockState {
    pub fn new(material: MaterialId) -> Self {
        Self {
            material,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    pub fn air() -> Self {
        match MaterialId::minecraft("air") {
            Ok(material) => Self::new(material),
            Err(_) => unreachable!("minecraft:air is always a valid material id"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntitySnapshot {
    pub id: u64,
    pub kind: NamespacedKey,
    pub location: Location,
}

impl EntitySnapshot {
    pub fn new(id: u64, kind: NamespacedKey, location: Location) -> Self {
        Self { id, kind, location }
    }
}

pub trait World {
    fn id(&self) -> &WorldId;
    fn get_block(&self, pos: BlockPos) -> BlockState;
    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()>;
    fn highest_block_y(&self, x: i32, z: i32) -> i32;
    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool;
    fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<EntitySnapshot>;
}

#[derive(Clone, Debug)]
pub struct MockWorld {
    id: WorldId,
    blocks: BTreeMap<(i32, i32, i32), BlockState>,
    loaded_chunks: BTreeSet<(i32, i32)>,
    entities: Vec<EntitySnapshot>,
}

impl MockWorld {
    pub fn new(id: WorldId) -> Self {
        Self {
            id,
            blocks: BTreeMap::new(),
            loaded_chunks: BTreeSet::new(),
            entities: Vec::new(),
        }
    }

    pub fn load_chunk(&mut self, chunk: ChunkPos) {
        self.loaded_chunks.insert((chunk.x, chunk.z));
    }

    pub fn unload_chunk(&mut self, chunk: ChunkPos) {
        self.loaded_chunks.remove(&(chunk.x, chunk.z));
    }

    pub fn spawn_entity(&mut self, entity: EntitySnapshot) {
        self.entities.push(entity);
    }

    pub fn entities(&self) -> &[EntitySnapshot] {
        &self.entities
    }
}

impl World for MockWorld {
    fn id(&self) -> &WorldId {
        &self.id
    }

    fn get_block(&self, pos: BlockPos) -> BlockState {
        self.blocks
            .get(&(pos.x, pos.y, pos.z))
            .cloned()
            .unwrap_or_else(BlockState::air)
    }

    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
        let key = (pos.x, pos.y, pos.z);
        if state == BlockState::air() {
            self.blocks.remove(&key);
        } else {
            self.blocks.insert(key, state);
        }
        Ok(())
    }

    fn highest_block_y(&self, x: i32, z: i32) -> i32 {
        let air = BlockState::air();
        self.blocks
            .iter()
            .filter(|&(&(bx, _, bz), state)| bx == x && bz == z && state != &air)
            .map(|(&(_, by, _), _)| by)
            .max()
            .unwrap_or(0)
    }

    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
        self.loaded_chunks.contains(&(chunk.x, chunk.z))
    }

    fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<EntitySnapshot> {
        self.entities
            .iter()
            .filter(|entity| bounds.contains(entity.location.block_pos()))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_state_air_and_properties() -> SdkResult<()> {
        let air = BlockState::air();
        assert_eq!(air.material.key().key(), "air");
        assert!(air.properties.is_empty());

        let door = BlockState::new(MaterialId::minecraft("oak_door")?)
            .with_property("facing", "north")
            .with_property("open", "true");
        assert_eq!(
            door.properties.get("facing").map(String::as_str),
            Some("north")
        );
        assert_eq!(
            door.properties.get("open").map(String::as_str),
            Some("true")
        );
        Ok(())
    }

    #[test]
    fn mock_world_blocks_and_highest_y() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        assert_eq!(world.id(), &world_id);
        assert_eq!(world.get_block(BlockPos::new(1, 64, 2)), BlockState::air());
        assert_eq!(world.highest_block_y(1, 2), 0);

        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        world.set_block(BlockPos::new(1, 64, 2), stone.clone())?;
        world.set_block(BlockPos::new(1, 70, 2), stone.clone())?;
        assert_eq!(world.get_block(BlockPos::new(1, 64, 2)), stone);
        assert_eq!(world.highest_block_y(1, 2), 70);

        world.set_block(BlockPos::new(1, 70, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), 64);
        Ok(())
    }

    #[test]
    fn mock_world_chunks_and_entities() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let chunk = ChunkPos::new(2, -3);
        assert!(!world.is_chunk_loaded(chunk));
        world.load_chunk(chunk);
        assert!(world.is_chunk_loaded(chunk));
        world.unload_chunk(chunk);
        assert!(!world.is_chunk_loaded(chunk));

        let inside = EntitySnapshot::new(
            1,
            NamespacedKey::minecraft("zombie")?,
            Location::at(world_id.clone(), 5.5, 64.0, 5.5),
        );
        let outside = EntitySnapshot::new(
            2,
            NamespacedKey::minecraft("skeleton")?,
            Location::at(world_id, 50.0, 64.0, 50.0),
        );
        world.spawn_entity(inside.clone());
        world.spawn_entity(outside);

        let bounds = BoundingBox::new(BlockPos::new(0, 60, 0), BlockPos::new(10, 70, 10));
        let found = world.entities_in_box(&bounds);
        assert_eq!(found, vec![inside]);
        Ok(())
    }
}
