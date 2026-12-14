use std::collections::BTreeMap;

use crate::attribute::{AttributeModifier, AttributeOperation};
use crate::component::Component;
use crate::component_json::{from_mc_json, to_mc_json};
use crate::data_components::{
    ConsumableProperties, DataComponentMap, EquippableProperties, FireworksData, FoodProperties,
    ItemRarity, LodestoneTracker, MapData, PotionContents, SkullProfile, ToolProperties,
    WrittenBookContent,
};
use crate::entity::{EquipmentSlot, EquipmentSlotGroup};
use crate::identity::{PlayerId, WorldId};
use crate::item::{ItemStack, MaterialId};
use crate::item_meta::{ArmorTrim, BannerPattern, BookGeneration, FireworkEffect, ItemFlag};
use crate::pdc::{NamespacedKey, PdcValue, PersistentDataContainer};
use crate::potion::{PotionEffect, PotionEffectType};
use crate::spatial::Location;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
#[non_exhaustive]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BisectedHalf {
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(clippy::large_enum_variant)]
#[non_exhaustive]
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

const BLOCK_ENTITY_DATA_NAMESPACE: &str = "sunrise";
const BLOCK_ENTITY_DATA_KEY: &str = "block_entity_data";

impl BlockEntityData {
    /// Serializes this snapshot into `pdc` under `sunrise:block_entity_data`.
    ///
    /// Round-trips through [`BlockEntityData::decode_from`], so plugins can persist block-entity
    /// contents through [`crate::world::World::with_block_entity`].
    pub fn encode_into(&self, pdc: &mut PersistentDataContainer) {
        let mut writer = Writer::default();
        self.encode(&mut writer);
        let bytes = writer.bytes.into_iter().map(|byte| byte as i8).collect();
        pdc.set(block_entity_data_key(), PdcValue::ByteArray(bytes));
    }

    /// Decodes a snapshot previously written by [`BlockEntityData::encode_into`].
    pub fn decode_from(pdc: &PersistentDataContainer) -> Option<Self> {
        let PdcValue::ByteArray(raw) = pdc.get(&block_entity_data_key())? else {
            return None;
        };
        let bytes: Vec<u8> = raw.iter().map(|&byte| byte as u8).collect();
        let mut reader = Reader::new(&bytes);
        let decoded = <Self as Codec>::decode(&mut reader)?;
        if reader.is_eof() { Some(decoded) } else { None }
    }
}

fn block_entity_data_key() -> NamespacedKey {
    NamespacedKey::from_static(BLOCK_ENTITY_DATA_NAMESPACE, BLOCK_ENTITY_DATA_KEY)
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn bool(&mut self, value: bool) {
        self.bytes.push(u8::from(value));
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u128(&mut self, value: u128) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn f64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn count(&mut self, len: usize) {
        self.u32(len as u32);
    }

    fn str(&mut self, value: &str) {
        self.count(value.len());
        self.bytes.extend_from_slice(value.as_bytes());
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn is_eof(&self) -> bool {
        self.pos == self.bytes.len()
    }

    fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn count(&mut self) -> Option<usize> {
        Some(self.u32()? as usize)
    }

    fn str(&mut self) -> Option<String> {
        let len = self.count()?;
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }
}

trait Codec: Sized {
    fn encode(&self, writer: &mut Writer);
    fn decode(reader: &mut Reader<'_>) -> Option<Self>;
}

fn encode_option<T: Codec>(value: &Option<T>, writer: &mut Writer) {
    match value {
        Some(inner) => {
            writer.bool(true);
            inner.encode(writer);
        }
        None => writer.bool(false),
    }
}

fn decode_option<T: Codec>(reader: &mut Reader<'_>) -> Option<Option<T>> {
    if reader.bool()? {
        Some(Some(T::decode(reader)?))
    } else {
        Some(None)
    }
}

fn encode_list<T: Codec>(values: &[T], writer: &mut Writer) {
    writer.count(values.len());
    for value in values {
        value.encode(writer);
    }
}

fn decode_list<T: Codec>(reader: &mut Reader<'_>) -> Option<Vec<T>> {
    let len = reader.count()?;
    let mut values = Vec::with_capacity(len.min(1024));
    for _ in 0..len {
        values.push(T::decode(reader)?);
    }
    Some(values)
}

impl Codec for bool {
    fn encode(&self, writer: &mut Writer) {
        writer.bool(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.bool()
    }
}

impl Codec for u8 {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.u8()
    }
}

impl Codec for i8 {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(*self as u8);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(reader.u8()? as i8)
    }
}

impl Codec for u16 {
    fn encode(&self, writer: &mut Writer) {
        writer.u16(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.u16()
    }
}

impl Codec for i16 {
    fn encode(&self, writer: &mut Writer) {
        writer.u16(*self as u16);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(reader.u16()? as i16)
    }
}

impl Codec for u32 {
    fn encode(&self, writer: &mut Writer) {
        writer.u32(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.u32()
    }
}

impl Codec for i32 {
    fn encode(&self, writer: &mut Writer) {
        writer.u32(*self as u32);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(reader.u32()? as i32)
    }
}

impl Codec for u64 {
    fn encode(&self, writer: &mut Writer) {
        writer.u64(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.u64()
    }
}

impl Codec for i64 {
    fn encode(&self, writer: &mut Writer) {
        writer.u64(*self as u64);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(reader.u64()? as i64)
    }
}

impl Codec for u128 {
    fn encode(&self, writer: &mut Writer) {
        writer.u128(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.u128()
    }
}

impl Codec for f32 {
    fn encode(&self, writer: &mut Writer) {
        writer.f32(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.f32()
    }
}

impl Codec for f64 {
    fn encode(&self, writer: &mut Writer) {
        writer.f64(*self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.f64()
    }
}

impl Codec for String {
    fn encode(&self, writer: &mut Writer) {
        writer.str(self);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        reader.str()
    }
}

impl Codec for (u8, u8, u8) {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(self.0);
        writer.u8(self.1);
        writer.u8(self.2);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some((reader.u8()?, reader.u8()?, reader.u8()?))
    }
}

impl Codec for NamespacedKey {
    fn encode(&self, writer: &mut Writer) {
        writer.str(&self.to_string());
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        NamespacedKey::parse(&reader.str()?).ok()
    }
}

impl Codec for Component {
    fn encode(&self, writer: &mut Writer) {
        writer.str(&to_mc_json(self));
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        from_mc_json(&reader.str()?).ok()
    }
}

impl Codec for WorldId {
    fn encode(&self, writer: &mut Writer) {
        writer.str(self.as_str());
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        WorldId::new(reader.str()?).ok()
    }
}

impl Codec for PlayerId {
    fn encode(&self, writer: &mut Writer) {
        writer.u128(self.as_u128());
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(PlayerId::new(reader.u128()?))
    }
}

impl Codec for Location {
    fn encode(&self, writer: &mut Writer) {
        self.world.encode(writer);
        writer.f64(self.x);
        writer.f64(self.y);
        writer.f64(self.z);
        writer.f32(self.yaw);
        writer.f32(self.pitch);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            world: WorldId::decode(reader)?,
            x: reader.f64()?,
            y: reader.f64()?,
            z: reader.f64()?,
            yaw: reader.f32()?,
            pitch: reader.f32()?,
        })
    }
}

impl Codec for ItemRarity {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::Common => 0,
            Self::Uncommon => 1,
            Self::Rare => 2,
            Self::Epic => 3,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Common,
            1 => Self::Uncommon,
            2 => Self::Rare,
            3 => Self::Epic,
            _ => return None,
        })
    }
}

impl Codec for ItemFlag {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::HideEnchants => 0,
            Self::HideAttributes => 1,
            Self::HideUnbreakable => 2,
            Self::HideDestroys => 3,
            Self::HidePlacedOn => 4,
            Self::HideAdditionalTooltip => 5,
            Self::HideDye => 6,
            Self::HideArmorTrim => 7,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::HideEnchants,
            1 => Self::HideAttributes,
            2 => Self::HideUnbreakable,
            3 => Self::HideDestroys,
            4 => Self::HidePlacedOn,
            5 => Self::HideAdditionalTooltip,
            6 => Self::HideDye,
            7 => Self::HideArmorTrim,
            _ => return None,
        })
    }
}

impl Codec for BookGeneration {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::Original => 0,
            Self::CopyOfOriginal => 1,
            Self::CopyOfCopy => 2,
            Self::Tattered => 3,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Original,
            1 => Self::CopyOfOriginal,
            2 => Self::CopyOfCopy,
            3 => Self::Tattered,
            _ => return None,
        })
    }
}

impl Codec for EquipmentSlot {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::Hand => 0,
            Self::OffHand => 1,
            Self::Feet => 2,
            Self::Legs => 3,
            Self::Chest => 4,
            Self::Head => 5,
            Self::Body => 6,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Hand,
            1 => Self::OffHand,
            2 => Self::Feet,
            3 => Self::Legs,
            4 => Self::Chest,
            5 => Self::Head,
            6 => Self::Body,
            _ => return None,
        })
    }
}

impl Codec for EquipmentSlotGroup {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::Any => 0,
            Self::MainHand => 1,
            Self::OffHand => 2,
            Self::Hand => 3,
            Self::Feet => 4,
            Self::Legs => 5,
            Self::Chest => 6,
            Self::Head => 7,
            Self::Armor => 8,
            Self::Body => 9,
            Self::Saddle => 10,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Any,
            1 => Self::MainHand,
            2 => Self::OffHand,
            3 => Self::Hand,
            4 => Self::Feet,
            5 => Self::Legs,
            6 => Self::Chest,
            7 => Self::Head,
            8 => Self::Armor,
            9 => Self::Body,
            10 => Self::Saddle,
            _ => return None,
        })
    }
}

impl Codec for AttributeOperation {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(match self {
            Self::AddNumber => 0,
            Self::AddScalar => 1,
            Self::MultiplyScalar1 => 2,
        });
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::AddNumber,
            1 => Self::AddScalar,
            2 => Self::MultiplyScalar1,
            _ => return None,
        })
    }
}

impl Codec for AttributeModifier {
    fn encode(&self, writer: &mut Writer) {
        self.key().encode(writer);
        writer.f64(self.amount());
        self.operation().encode(writer);
        self.slot().encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Self::new(
            NamespacedKey::decode(reader)?,
            reader.f64()?,
            AttributeOperation::decode(reader)?,
            EquipmentSlotGroup::decode(reader)?,
        )
        .ok()
    }
}

impl Codec for ArmorTrim {
    fn encode(&self, writer: &mut Writer) {
        self.material.encode(writer);
        self.pattern.encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            material: NamespacedKey::decode(reader)?,
            pattern: NamespacedKey::decode(reader)?,
        })
    }
}

impl Codec for BannerPattern {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(self.color);
        self.pattern.encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            color: reader.u8()?,
            pattern: NamespacedKey::decode(reader)?,
        })
    }
}

impl Codec for FireworkEffect {
    fn encode(&self, writer: &mut Writer) {
        writer.bool(self.flicker);
        writer.bool(self.trail);
        encode_list(&self.colors, writer);
        encode_list(&self.fade_colors, writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            flicker: reader.bool()?,
            trail: reader.bool()?,
            colors: decode_list(reader)?,
            fade_colors: decode_list(reader)?,
        })
    }
}

impl Codec for FireworksData {
    fn encode(&self, writer: &mut Writer) {
        writer.u8(self.power);
        encode_list(&self.effects, writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            power: reader.u8()?,
            effects: decode_list(reader)?,
        })
    }
}

impl Codec for PotionEffectType {
    fn encode(&self, writer: &mut Writer) {
        self.key().encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self::new(NamespacedKey::decode(reader)?))
    }
}

impl Codec for PotionEffect {
    fn encode(&self, writer: &mut Writer) {
        self.effect_type().encode(writer);
        writer.u32(self.duration_ticks() as u32);
        writer.u8(self.amplifier());
        writer.bool(self.ambient());
        writer.bool(self.particles());
        writer.bool(self.icon());
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Self::new(
            PotionEffectType::decode(reader)?,
            reader.u32()? as i32,
            reader.u8()?,
            reader.bool()?,
            reader.bool()?,
            reader.bool()?,
        )
        .ok()
    }
}

impl Codec for FoodProperties {
    fn encode(&self, writer: &mut Writer) {
        writer.u32(self.nutrition);
        writer.f32(self.saturation);
        writer.bool(self.can_always_eat);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            nutrition: reader.u32()?,
            saturation: reader.f32()?,
            can_always_eat: reader.bool()?,
        })
    }
}

impl Codec for ConsumableProperties {
    fn encode(&self, writer: &mut Writer) {
        writer.f32(self.consume_seconds);
        writer.bool(self.has_consume_particles);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            consume_seconds: reader.f32()?,
            has_consume_particles: reader.bool()?,
        })
    }
}

impl Codec for EquippableProperties {
    fn encode(&self, writer: &mut Writer) {
        self.slot.encode(writer);
        writer.bool(self.dispensable);
        writer.bool(self.swappable);
        writer.bool(self.damage_on_hurt);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            slot: EquipmentSlot::decode(reader)?,
            dispensable: reader.bool()?,
            swappable: reader.bool()?,
            damage_on_hurt: reader.bool()?,
        })
    }
}

impl Codec for ToolProperties {
    fn encode(&self, writer: &mut Writer) {
        writer.f32(self.default_mining_speed);
        writer.u32(self.damage_per_block);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            default_mining_speed: reader.f32()?,
            damage_per_block: reader.u32()?,
        })
    }
}

impl Codec for WrittenBookContent {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.title, writer);
        encode_option(&self.author, writer);
        encode_list(&self.pages, writer);
        self.generation.encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            title: decode_option(reader)?,
            author: decode_option(reader)?,
            pages: decode_list(reader)?,
            generation: BookGeneration::decode(reader)?,
        })
    }
}

impl Codec for PotionContents {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.base_potion, writer);
        encode_list(&self.custom_effects, writer);
        encode_option(&self.color, writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            base_potion: decode_option(reader)?,
            custom_effects: decode_list(reader)?,
            color: decode_option(reader)?,
        })
    }
}

impl Codec for SkullProfile {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.owning_player, writer);
        encode_option(&self.profile_textures, writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            owning_player: decode_option(reader)?,
            profile_textures: decode_option(reader)?,
        })
    }
}

impl Codec for MapData {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.map_id, writer);
        writer.bool(self.scaling);
        encode_option(&self.color, writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            map_id: decode_option(reader)?,
            scaling: reader.bool()?,
            color: decode_option(reader)?,
        })
    }
}

impl Codec for LodestoneTracker {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.lodestone, writer);
        writer.bool(self.tracked);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            lodestone: decode_option(reader)?,
            tracked: reader.bool()?,
        })
    }
}

impl Codec for PersistentDataContainer {
    fn encode(&self, writer: &mut Writer) {
        let entries: Vec<(&NamespacedKey, &PdcValue)> = self
            .keys()
            .filter_map(|key| self.get(key).map(|value| (key, value)))
            .collect();
        writer.count(entries.len());
        for (key, value) in entries {
            key.encode(writer);
            value.encode(writer);
        }
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        let len = reader.count()?;
        let mut pdc = Self::new();
        for _ in 0..len {
            pdc.set(NamespacedKey::decode(reader)?, PdcValue::decode(reader)?);
        }
        Some(pdc)
    }
}

impl Codec for PdcValue {
    fn encode(&self, writer: &mut Writer) {
        match self {
            Self::Byte(value) => {
                writer.u8(0);
                value.encode(writer);
            }
            Self::Short(value) => {
                writer.u8(1);
                value.encode(writer);
            }
            Self::Int(value) => {
                writer.u8(2);
                value.encode(writer);
            }
            Self::Long(value) => {
                writer.u8(3);
                value.encode(writer);
            }
            Self::Float(value) => {
                writer.u8(4);
                value.encode(writer);
            }
            Self::Double(value) => {
                writer.u8(5);
                value.encode(writer);
            }
            Self::String(value) => {
                writer.u8(6);
                value.encode(writer);
            }
            Self::ByteArray(value) => {
                writer.u8(7);
                encode_list(value, writer);
            }
            Self::IntArray(value) => {
                writer.u8(8);
                encode_list(value, writer);
            }
            Self::LongArray(value) => {
                writer.u8(9);
                encode_list(value, writer);
            }
            Self::Container(value) => {
                writer.u8(10);
                value.encode(writer);
            }
        }
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Byte(i8::decode(reader)?),
            1 => Self::Short(i16::decode(reader)?),
            2 => Self::Int(i32::decode(reader)?),
            3 => Self::Long(i64::decode(reader)?),
            4 => Self::Float(f32::decode(reader)?),
            5 => Self::Double(f64::decode(reader)?),
            6 => Self::String(String::decode(reader)?),
            7 => Self::ByteArray(decode_list::<i8>(reader)?),
            8 => Self::IntArray(decode_list::<i32>(reader)?),
            9 => Self::LongArray(decode_list::<i64>(reader)?),
            10 => Self::Container(PersistentDataContainer::decode(reader)?),
            _ => return None,
        })
    }
}

impl Codec for ItemStack {
    fn encode(&self, writer: &mut Writer) {
        self.material.key().encode(writer);
        writer.u8(self.amount);
        self.components.encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        let material = MaterialId::new(NamespacedKey::decode(reader)?);
        let amount = reader.u8()?;
        let components = DataComponentMap::decode(reader)?;
        let mut stack = ItemStack::new(material, amount).ok()?;
        stack.components = components;
        Some(stack)
    }
}

fn encode_enchantments(values: &BTreeMap<NamespacedKey, u16>, writer: &mut Writer) {
    writer.count(values.len());
    for (key, level) in values {
        key.encode(writer);
        level.encode(writer);
    }
}

fn decode_enchantments(reader: &mut Reader<'_>) -> Option<BTreeMap<NamespacedKey, u16>> {
    let len = reader.count()?;
    let mut values = BTreeMap::new();
    for _ in 0..len {
        values.insert(NamespacedKey::decode(reader)?, u16::decode(reader)?);
    }
    Some(values)
}

impl Codec for DataComponentMap {
    fn encode(&self, writer: &mut Writer) {
        encode_option(&self.custom_name, writer);
        encode_option(&self.item_name, writer);
        encode_list(&self.lore, writer);
        encode_option(&self.item_model, writer);
        encode_option(&self.tooltip_style, writer);
        encode_option(&self.rarity, writer);
        encode_option(&self.custom_model_data, writer);
        writer.bool(self.hide_tooltip);
        let flags: Vec<ItemFlag> = self.flags.iter().copied().collect();
        encode_list(&flags, writer);
        encode_option(&self.damage, writer);
        encode_option(&self.max_damage, writer);
        encode_option(&self.max_stack_size, writer);
        writer.bool(self.unbreakable);
        encode_option(&self.repair_cost, writer);
        encode_enchantments(&self.enchantments, writer);
        encode_enchantments(&self.stored_enchantments, writer);
        encode_list(&self.attribute_modifiers, writer);
        encode_option(&self.dyed_color, writer);
        encode_option(&self.trim, writer);
        encode_option(&self.food, writer);
        encode_option(&self.consumable, writer);
        encode_option(&self.equippable, writer);
        encode_option(&self.tool, writer);
        encode_option(&self.written_book, writer);
        encode_option(&self.potion_contents, writer);
        encode_option(&self.profile, writer);
        encode_option(&self.fireworks, writer);
        encode_list(&self.banner_patterns, writer);
        encode_option(&self.map_data, writer);
        encode_option(&self.lodestone_tracker, writer);
        encode_list(&self.bundle_contents, writer);
        self.custom_data.encode(writer);
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            custom_name: decode_option(reader)?,
            item_name: decode_option(reader)?,
            lore: decode_list(reader)?,
            item_model: decode_option(reader)?,
            tooltip_style: decode_option(reader)?,
            rarity: decode_option(reader)?,
            custom_model_data: decode_option(reader)?,
            hide_tooltip: reader.bool()?,
            flags: decode_list::<ItemFlag>(reader)?.into_iter().collect(),
            damage: decode_option(reader)?,
            max_damage: decode_option(reader)?,
            max_stack_size: decode_option(reader)?,
            unbreakable: reader.bool()?,
            repair_cost: decode_option(reader)?,
            enchantments: decode_enchantments(reader)?,
            stored_enchantments: decode_enchantments(reader)?,
            attribute_modifiers: decode_list(reader)?,
            dyed_color: decode_option(reader)?,
            trim: decode_option(reader)?,
            food: decode_option(reader)?,
            consumable: decode_option(reader)?,
            equippable: decode_option(reader)?,
            tool: decode_option(reader)?,
            written_book: decode_option(reader)?,
            potion_contents: decode_option(reader)?,
            profile: decode_option(reader)?,
            fireworks: decode_option(reader)?,
            banner_patterns: decode_list(reader)?,
            map_data: decode_option(reader)?,
            lodestone_tracker: decode_option(reader)?,
            bundle_contents: decode_list(reader)?,
            custom_data: PersistentDataContainer::decode(reader)?,
        })
    }
}

impl Codec for BlockEntityData {
    fn encode(&self, writer: &mut Writer) {
        match self {
            Self::Sign {
                front_lines,
                back_lines,
                glowing,
            } => {
                writer.u8(0);
                for line in front_lines {
                    line.encode(writer);
                }
                for line in back_lines {
                    line.encode(writer);
                }
                writer.bool(*glowing);
            }
            Self::Chest { custom_name, items } => {
                writer.u8(1);
                encode_option(custom_name, writer);
                writer.count(items.len());
                for (slot, item) in items {
                    writer.count(*slot);
                    item.encode(writer);
                }
            }
            Self::Spawner { entity_kind, delay } => {
                writer.u8(2);
                entity_kind.encode(writer);
                writer.u16(*delay);
            }
            Self::Beacon {
                primary_effect,
                tier,
            } => {
                writer.u8(3);
                encode_option(primary_effect, writer);
                writer.u8(*tier);
            }
        }
    }

    fn decode(reader: &mut Reader<'_>) -> Option<Self> {
        Some(match reader.u8()? {
            0 => Self::Sign {
                front_lines: [
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                ],
                back_lines: [
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                    Component::decode(reader)?,
                ],
                glowing: reader.bool()?,
            },
            1 => {
                let custom_name = decode_option(reader)?;
                let len = reader.count()?;
                let mut items = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    items.push((reader.count()?, ItemStack::decode(reader)?));
                }
                Self::Chest { custom_name, items }
            }
            2 => Self::Spawner {
                entity_kind: NamespacedKey::decode(reader)?,
                delay: reader.u16()?,
            },
            3 => Self::Beacon {
                primary_effect: decode_option(reader)?,
                tier: reader.u8()?,
            },
            _ => return None,
        })
    }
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

    #[test]
    fn block_entity_data_round_trips_through_pdc() -> SdkResult<()> {
        let sign = BlockEntityData::Sign {
            front_lines: [
                Component::text("L1"),
                Component::text("L2"),
                Component::text("L3"),
                Component::text("L4"),
            ],
            back_lines: [
                Component::empty(),
                Component::text("Back"),
                Component::empty(),
                Component::empty(),
            ],
            glowing: true,
        };
        let chest = BlockEntityData::Chest {
            custom_name: Some(Component::text("Loot")),
            items: vec![
                (
                    0,
                    ItemStack::new(
                        MaterialId::new(NamespacedKey::new("minecraft", "diamond")?),
                        3,
                    )?
                    .with_display_name(Component::text("Gem"))
                    .with_enchantment(NamespacedKey::new("minecraft", "sharpness")?, 5),
                ),
                (
                    26,
                    ItemStack::new(
                        MaterialId::new(NamespacedKey::new("minecraft", "stick")?),
                        64,
                    )?,
                ),
            ],
        };
        let spawner = BlockEntityData::Spawner {
            entity_kind: NamespacedKey::new("minecraft", "zombie")?,
            delay: 20,
        };
        let beacon = BlockEntityData::Beacon {
            primary_effect: Some(NamespacedKey::new("minecraft", "speed")?),
            tier: 4,
        };

        for snapshot in [sign, chest, spawner, beacon] {
            let mut pdc = PersistentDataContainer::new();
            snapshot.encode_into(&mut pdc);
            assert_eq!(BlockEntityData::decode_from(&pdc), Some(snapshot));
        }

        assert_eq!(
            BlockEntityData::decode_from(&PersistentDataContainer::new()),
            None
        );
        Ok(())
    }
}
