use crate::identity::WorldId;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub const fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
            z: self.z.saturating_add(dz),
        }
    }

    pub const fn chunk_pos(self) -> ChunkPos {
        ChunkPos {
            x: self.x.div_euclid(16),
            z: self.z.div_euclid(16),
        }
    }

    pub const fn distance_squared(self, other: Self) -> i64 {
        let dx = (self.x as i64) - (other.x as i64);
        let dy = (self.y as i64) - (other.y as i64);
        let dz = (self.z as i64) - (other.z as i64);
        dx.saturating_mul(dx)
            .saturating_add(dy.saturating_mul(dy))
            .saturating_add(dz.saturating_mul(dz))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    pub const fn region_coords(self) -> (i32, i32) {
        (self.x.div_euclid(32), self.z.div_euclid(32))
    }

    pub const fn distance_squared(self, other: Self) -> i64 {
        let dx = (self.x as i64) - (other.x as i64);
        let dz = (self.z as i64) - (other.z as i64);
        dx.saturating_mul(dx).saturating_add(dz.saturating_mul(dz))
    }
}

impl From<BlockPos> for ChunkPos {
    fn from(pos: BlockPos) -> Self {
        pos.chunk_pos()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn block_pos(self) -> BlockPos {
        BlockPos {
            x: self.x.floor() as i32,
            y: self.y.floor() as i32,
            z: self.z.floor() as i32,
        }
    }

    pub fn distance_squared(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        dx * dx + dy * dy + dz * dz
    }

    pub fn distance(self, other: Self) -> f64 {
        self.distance_squared(other).sqrt()
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Location {
    pub world: WorldId,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Location {
    pub const fn new(world: WorldId, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) -> Self {
        Self {
            world,
            x,
            y,
            z,
            yaw,
            pitch,
        }
    }

    pub const fn at(world: WorldId, x: f64, y: f64, z: f64) -> Self {
        Self {
            world,
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    pub const fn vec3(&self) -> Vec3 {
        Vec3 {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }

    pub fn block_pos(&self) -> BlockPos {
        self.vec3().block_pos()
    }

    pub fn chunk_pos(&self) -> ChunkPos {
        self.block_pos().chunk_pos()
    }

    pub fn distance_to(&self, other: &Self) -> Option<f64> {
        if self.world != other.world {
            return None;
        }
        Some(self.vec3().distance(other.vec3()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;

    #[test]
    fn block_pos_basic_and_offset() {
        assert_eq!(BlockPos::default(), BlockPos::new(0, 0, 0));
        let p = BlockPos::new(10, 64, -20);
        assert_eq!(p.offset(5, -4, 20), BlockPos::new(15, 60, 0));
    }

    #[test]
    fn block_pos_offset_saturates_at_i32_bounds() {
        let max = BlockPos::new(i32::MAX, i32::MAX, i32::MIN);
        assert_eq!(
            max.offset(1, 10, -1),
            BlockPos::new(i32::MAX, i32::MAX, i32::MIN)
        );
        let min = BlockPos::new(i32::MIN, i32::MIN, i32::MAX);
        assert_eq!(
            min.offset(-1, -10, 1),
            BlockPos::new(i32::MIN, i32::MIN, i32::MAX)
        );
    }

    #[test]
    fn block_pos_chunk_pos_positive_and_negative() {
        assert_eq!(BlockPos::new(0, 64, 0).chunk_pos(), ChunkPos::new(0, 0));
        assert_eq!(BlockPos::new(15, 64, 15).chunk_pos(), ChunkPos::new(0, 0));
        assert_eq!(BlockPos::new(16, 64, 16).chunk_pos(), ChunkPos::new(1, 1));
        assert_eq!(BlockPos::new(-1, 64, -1).chunk_pos(), ChunkPos::new(-1, -1));
        assert_eq!(
            BlockPos::new(-16, 64, -16).chunk_pos(),
            ChunkPos::new(-1, -1)
        );
        assert_eq!(
            BlockPos::new(-17, 64, -17).chunk_pos(),
            ChunkPos::new(-2, -2)
        );
    }

    #[test]
    fn block_pos_distance_squared_no_i32_overflow() {
        let a = BlockPos::new(0, 0, 0);
        let b = BlockPos::new(3, 4, 12);
        assert_eq!(a.distance_squared(b), 169);

        let far_a = BlockPos::new(100_000, 0, 0);
        let far_b = BlockPos::new(-100_000, 0, 0);
        assert_eq!(far_a.distance_squared(far_b), 40_000_000_000);
    }

    #[test]
    fn chunk_pos_from_block_pos_and_region_coords() {
        assert_eq!(ChunkPos::default(), ChunkPos::new(0, 0));
        assert_eq!(
            ChunkPos::from(BlockPos::new(-1, 0, 31)),
            ChunkPos::new(-1, 1)
        );
        assert_eq!(ChunkPos::new(0, 0).region_coords(), (0, 0));
        assert_eq!(ChunkPos::new(31, 31).region_coords(), (0, 0));
        assert_eq!(ChunkPos::new(32, 32).region_coords(), (1, 1));
        assert_eq!(ChunkPos::new(-1, -1).region_coords(), (-1, -1));
        assert_eq!(ChunkPos::new(-32, -32).region_coords(), (-1, -1));
        assert_eq!(ChunkPos::new(-33, -33).region_coords(), (-2, -2));
        assert_eq!(
            ChunkPos::new(1, 2).distance_squared(ChunkPos::new(4, 6)),
            25
        );
    }

    #[test]
    fn vec3_block_pos_floor_and_distance() {
        assert_eq!(Vec3::default(), Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(
            Vec3::new(1.9, 64.0, 0.1).block_pos(),
            BlockPos::new(1, 64, 0)
        );
        assert_eq!(
            Vec3::new(-0.1, -1.0, -1.01).block_pos(),
            BlockPos::new(-1, -1, -2)
        );

        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(4.0, 6.0, 3.0);
        assert!((a.distance_squared(b) - 25.0).abs() < 1e-12);
        assert!((a.distance(b) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn location_conversions_and_world_distance() -> SdkResult<()> {
        let overworld = WorldId::new("overworld")?;
        let nether = WorldId::new("nether")?;

        let loc_a = Location::at(overworld.clone(), -0.5, 64.2, -16.1);
        assert_eq!(loc_a.yaw, 0.0);
        assert_eq!(loc_a.pitch, 0.0);
        assert_eq!(loc_a.vec3(), Vec3::new(-0.5, 64.2, -16.1));
        assert_eq!(loc_a.block_pos(), BlockPos::new(-1, 64, -17));
        assert_eq!(loc_a.chunk_pos(), ChunkPos::new(-1, -2));

        let loc_b = Location::new(overworld, 2.5, 68.2, -16.1, 90.0, -15.0);
        assert_eq!(loc_b.yaw, 90.0);
        assert_eq!(loc_b.pitch, -15.0);
        let dist = loc_a.distance_to(&loc_b);
        assert!(matches!(dist, Some(d) if (d - 5.0).abs() < 1e-12));

        let loc_nether = Location::at(nether, -0.5, 64.2, -16.1);
        assert_eq!(loc_a.distance_to(&loc_nether), None);
        Ok(())
    }
}
