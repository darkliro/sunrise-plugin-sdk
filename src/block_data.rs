use crate::component::Component;
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BlockFace {
    North,
    East,
    South,
    West,
    Up,
    Down,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
    WestNorthWest,
    NorthNorthWest,
    NorthNorthEast,
    EastNorthEast,
    EastSouthEast,
    SouthSouthEast,
    SouthSouthWest,
    WestSouthWest,
    Self_,
}

impl BlockFace {
    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Self::North => (0, 0, -1),
            Self::East => (1, 0, 0),
            Self::South => (0, 0, 1),
            Self::West => (-1, 0, 0),
            Self::Up => (0, 1, 0),
            Self::Down => (0, -1, 0),
            Self::NorthEast => (1, 0, -1),
            Self::NorthWest => (-1, 0, -1),
            Self::SouthEast => (1, 0, 1),
            Self::SouthWest => (-1, 0, 1),
            Self::WestNorthWest => (-2, 0, -1),
            Self::NorthNorthWest => (-1, 0, -2),
            Self::NorthNorthEast => (1, 0, -2),
            Self::EastNorthEast => (2, 0, -1),
            Self::EastSouthEast => (2, 0, 1),
            Self::SouthSouthEast => (1, 0, 2),
            Self::SouthSouthWest => (-1, 0, 2),
            Self::WestSouthWest => (-2, 0, 1),
            Self::Self_ => (0, 0, 0),
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::East => Self::West,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::NorthEast => Self::SouthWest,
            Self::NorthWest => Self::SouthEast,
            Self::SouthEast => Self::NorthWest,
            Self::SouthWest => Self::NorthEast,
            Self::WestNorthWest => Self::EastSouthEast,
            Self::NorthNorthWest => Self::SouthSouthEast,
            Self::NorthNorthEast => Self::SouthSouthWest,
            Self::EastNorthEast => Self::WestSouthWest,
            Self::EastSouthEast => Self::WestNorthWest,
            Self::SouthSouthEast => Self::NorthNorthWest,
            Self::SouthSouthWest => Self::NorthNorthEast,
            Self::WestSouthWest => Self::EastNorthEast,
            Self::Self_ => Self::Self_,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BisectedHalf {
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(clippy::large_enum_variant)]
pub enum BlockEntityData {
    Sign {
        front_lines: [Component; 4],
        back_lines: [Component; 4],
        glowing: bool,
    },
    Chest {
        custom_name: Option<Component>,
        items: Vec<(usize, ItemStack)>,
    },
    Spawner {
        entity_kind: NamespacedKey,
        delay: u16,
    },
    Beacon {
        primary_effect: Option<NamespacedKey>,
        tier: u8,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;
    use crate::item::MaterialId;

    const ALL_FACES: [BlockFace; 19] = [
        BlockFace::North,
        BlockFace::East,
        BlockFace::South,
        BlockFace::West,
        BlockFace::Up,
        BlockFace::Down,
        BlockFace::NorthEast,
        BlockFace::NorthWest,
        BlockFace::SouthEast,
        BlockFace::SouthWest,
        BlockFace::WestNorthWest,
        BlockFace::NorthNorthWest,
        BlockFace::NorthNorthEast,
        BlockFace::EastNorthEast,
        BlockFace::EastSouthEast,
        BlockFace::SouthSouthEast,
        BlockFace::SouthSouthWest,
        BlockFace::WestSouthWest,
        BlockFace::Self_,
    ];

    #[test]
    fn block_face_opposite_is_involution_and_negates_offset() {
        for face in ALL_FACES {
            let opp = face.opposite();
            assert_eq!(opp.opposite(), face);
            let (x, y, z) = face.offset();
            let (ox, oy, oz) = opp.offset();
            assert_eq!((ox, oy, oz), (-x, -y, -z));
        }
    }

    #[test]
    fn block_face_cardinal_and_diagonal_offsets() {
        assert_eq!(BlockFace::North.offset(), (0, 0, -1));
        assert_eq!(BlockFace::South.offset(), (0, 0, 1));
        assert_eq!(BlockFace::East.offset(), (1, 0, 0));
        assert_eq!(BlockFace::West.offset(), (-1, 0, 0));
        assert_eq!(BlockFace::Up.offset(), (0, 1, 0));
        assert_eq!(BlockFace::Down.offset(), (0, -1, 0));
        assert_eq!(BlockFace::NorthEast.offset(), (1, 0, -1));
        assert_eq!(BlockFace::WestNorthWest.offset(), (-2, 0, -1));
        assert_eq!(BlockFace::Self_.offset(), (0, 0, 0));
    }

    #[test]
    fn block_entity_data_variants_construct() -> SdkResult<()> {
        let sign = BlockEntityData::Sign {
            front_lines: [
                Component::text("L1"),
                Component::text("L2"),
                Component::text("L3"),
                Component::text("L4"),
            ],
            back_lines: [
                Component::empty(),
                Component::empty(),
                Component::empty(),
                Component::empty(),
            ],
            glowing: true,
        };
        let chest = BlockEntityData::Chest {
            custom_name: Some(Component::text("Loot")),
            items: vec![(
                0,
                ItemStack::new(
                    MaterialId::new(NamespacedKey::new("minecraft", "diamond")?),
                    3,
                )?,
            )],
        };
        let spawner = BlockEntityData::Spawner {
            entity_kind: NamespacedKey::new("minecraft", "zombie")?,
            delay: 20,
        };
        let beacon = BlockEntityData::Beacon {
            primary_effect: Some(NamespacedKey::new("minecraft", "speed")?),
            tier: 4,
        };
        assert_ne!(sign, chest);
        assert_ne!(spawner, beacon);
        assert_eq!(Axis::X, Axis::X);
        assert_ne!(BisectedHalf::Top, BisectedHalf::Bottom);
        Ok(())
    }
}
