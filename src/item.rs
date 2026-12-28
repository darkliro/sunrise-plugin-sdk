//! Item stacks and material identifiers.
//!
//! Vanilla materials, enchantments and trim keys are exposed as allocation-free constants
//! (backed by [`NamespacedKey::from_static`]) so plugins avoid fallible parsing.

use std::fmt;
use std::str::FromStr;

use crate::attribute::AttributeModifier;
use crate::component::Component;
use crate::data_components::{
    DataComponentMap, EquippableProperties, FoodProperties, ToolProperties,
};
use crate::error::{SdkError, SdkResult};
use crate::item_meta::{ArmorTrim, ItemFlag, ItemMetaData};
use crate::nbt::NbtCompound;
use crate::pdc::NamespacedKey;

pub const MAX_STACK_SIZE: u8 = 99;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MaterialId(NamespacedKey);

impl MaterialId {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
    }

    /// Wraps a trusted vanilla material name without allocating or validating.
    pub const fn vanilla(key: &'static str) -> Self {
        Self(NamespacedKey::minecraft_static(key))
    }

    pub fn minecraft(key: &str) -> SdkResult<Self> {
        NamespacedKey::minecraft(key).map(Self)
    }

    pub fn parse(raw: &str) -> SdkResult<Self> {
        NamespacedKey::parse(raw).map(Self)
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.0
    }
}

/// Common vanilla materials as allocation-free constants.
impl MaterialId {
    pub const AIR: Self = Self::vanilla("air");
    pub const STONE: Self = Self::vanilla("stone");
    pub const DIRT: Self = Self::vanilla("dirt");
    pub const GRASS_BLOCK: Self = Self::vanilla("grass_block");
    pub const COBBLESTONE: Self = Self::vanilla("cobblestone");
    pub const OAK_LOG: Self = Self::vanilla("oak_log");
    pub const OAK_PLANKS: Self = Self::vanilla("oak_planks");
    pub const STICK: Self = Self::vanilla("stick");
    pub const COAL: Self = Self::vanilla("coal");
    pub const IRON_INGOT: Self = Self::vanilla("iron_ingot");
    pub const GOLD_INGOT: Self = Self::vanilla("gold_ingot");
    pub const DIAMOND: Self = Self::vanilla("diamond");
    pub const EMERALD: Self = Self::vanilla("emerald");
    pub const NETHERITE_INGOT: Self = Self::vanilla("netherite_ingot");
    pub const IRON_SWORD: Self = Self::vanilla("iron_sword");
    pub const DIAMOND_SWORD: Self = Self::vanilla("diamond_sword");
    pub const BOW: Self = Self::vanilla("bow");
    pub const ARROW: Self = Self::vanilla("arrow");
    pub const SHIELD: Self = Self::vanilla("shield");
    pub const BREAD: Self = Self::vanilla("bread");
    pub const GOLDEN_APPLE: Self = Self::vanilla("golden_apple");
    pub const ENDER_PEARL: Self = Self::vanilla("ender_pearl");
    pub const LEATHER_CHESTPLATE: Self = Self::vanilla("leather_chestplate");
    pub const IRON_CHESTPLATE: Self = Self::vanilla("iron_chestplate");
    pub const DIAMOND_CHESTPLATE: Self = Self::vanilla("diamond_chestplate");
    pub const NETHERITE_CHESTPLATE: Self = Self::vanilla("netherite_chestplate");
    pub const ELYTRA: Self = Self::vanilla("elytra");
    pub const TOTEM_OF_UNDYING: Self = Self::vanilla("totem_of_undying");
    pub const EXPERIENCE_BOTTLE: Self = Self::vanilla("experience_bottle");
}

/// Builds a vanilla [`MaterialId`] from an ident without fallible parsing, e.g. `material!(stone)`.
#[macro_export]
macro_rules! material {
    ($name:ident) => {
        $crate::item::MaterialId::vanilla(stringify!($name))
    };
}

/// Vanilla enchantment keys as allocation-free constants.
pub mod enchantment {
    use super::NamespacedKey;

    pub const PROTECTION: NamespacedKey = NamespacedKey::minecraft_static("protection");
    pub const FIRE_PROTECTION: NamespacedKey = NamespacedKey::minecraft_static("fire_protection");
    pub const FEATHER_FALLING: NamespacedKey = NamespacedKey::minecraft_static("feather_falling");
    pub const RESPIRATION: NamespacedKey = NamespacedKey::minecraft_static("respiration");
    pub const AQUA_AFFINITY: NamespacedKey = NamespacedKey::minecraft_static("aqua_affinity");
    pub const THORNS: NamespacedKey = NamespacedKey::minecraft_static("thorns");
    pub const SHARPNESS: NamespacedKey = NamespacedKey::minecraft_static("sharpness");
    pub const SMITE: NamespacedKey = NamespacedKey::minecraft_static("smite");
    pub const KNOCKBACK: NamespacedKey = NamespacedKey::minecraft_static("knockback");
    pub const FIRE_ASPECT: NamespacedKey = NamespacedKey::minecraft_static("fire_aspect");
    pub const LOOTING: NamespacedKey = NamespacedKey::minecraft_static("looting");
    pub const EFFICIENCY: NamespacedKey = NamespacedKey::minecraft_static("efficiency");
    pub const SILK_TOUCH: NamespacedKey = NamespacedKey::minecraft_static("silk_touch");
    pub const UNBREAKING: NamespacedKey = NamespacedKey::minecraft_static("unbreaking");
    pub const FORTUNE: NamespacedKey = NamespacedKey::minecraft_static("fortune");
    pub const POWER: NamespacedKey = NamespacedKey::minecraft_static("power");
    pub const PUNCH: NamespacedKey = NamespacedKey::minecraft_static("punch");
    pub const FLAME: NamespacedKey = NamespacedKey::minecraft_static("flame");
    pub const INFINITY: NamespacedKey = NamespacedKey::minecraft_static("infinity");
    pub const MENDING: NamespacedKey = NamespacedKey::minecraft_static("mending");
    pub const VANISHING_CURSE: NamespacedKey = NamespacedKey::minecraft_static("vanishing_curse");
    pub const SWIFT_SNEAK: NamespacedKey = NamespacedKey::minecraft_static("swift_sneak");
}

/// Vanilla armor trim keys as allocation-free constants.
pub mod trim {
    use super::NamespacedKey;

    /// Trim pattern keys.
    pub mod pattern {
        use super::NamespacedKey;

        pub const COAST: NamespacedKey = NamespacedKey::minecraft_static("coast");
        pub const DUNE: NamespacedKey = NamespacedKey::minecraft_static("dune");
        pub const EYE: NamespacedKey = NamespacedKey::minecraft_static("eye");
        pub const HOST: NamespacedKey = NamespacedKey::minecraft_static("host");
        pub const RAISER: NamespacedKey = NamespacedKey::minecraft_static("raiser");
        pub const RIB: NamespacedKey = NamespacedKey::minecraft_static("rib");
        pub const SENTRY: NamespacedKey = NamespacedKey::minecraft_static("sentry");
        pub const SHAPER: NamespacedKey = NamespacedKey::minecraft_static("shaper");
        pub const SILENCE: NamespacedKey = NamespacedKey::minecraft_static("silence");
        pub const SNOUT: NamespacedKey = NamespacedKey::minecraft_static("snout");
        pub const SPIRE: NamespacedKey = NamespacedKey::minecraft_static("spire");
        pub const TIDE: NamespacedKey = NamespacedKey::minecraft_static("tide");
        pub const VEX: NamespacedKey = NamespacedKey::minecraft_static("vex");
        pub const WARD: NamespacedKey = NamespacedKey::minecraft_static("ward");
        pub const WAYFINDER: NamespacedKey = NamespacedKey::minecraft_static("wayfinder");
        pub const WILD: NamespacedKey = NamespacedKey::minecraft_static("wild");
        pub const FLOW: NamespacedKey = NamespacedKey::minecraft_static("flow");
        pub const BOLT: NamespacedKey = NamespacedKey::minecraft_static("bolt");
    }

    /// Trim material keys.
    pub mod material {
        use super::NamespacedKey;

        pub const AMETHYST: NamespacedKey = NamespacedKey::minecraft_static("amethyst");
        pub const COPPER: NamespacedKey = NamespacedKey::minecraft_static("copper");
        pub const DIAMOND: NamespacedKey = NamespacedKey::minecraft_static("diamond");
        pub const EMERALD: NamespacedKey = NamespacedKey::minecraft_static("emerald");
        pub const GOLD: NamespacedKey = NamespacedKey::minecraft_static("gold");
        pub const IRON: NamespacedKey = NamespacedKey::minecraft_static("iron");
        pub const LAPIS: NamespacedKey = NamespacedKey::minecraft_static("lapis");
        pub const NETHERITE: NamespacedKey = NamespacedKey::minecraft_static("netherite");
        pub const QUARTZ: NamespacedKey = NamespacedKey::minecraft_static("quartz");
        pub const REDSTONE: NamespacedKey = NamespacedKey::minecraft_static("redstone");
        pub const RESIN: NamespacedKey = NamespacedKey::minecraft_static("resin");
    }
}

impl fmt::Display for MaterialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for MaterialId {
    type Err = SdkError;

    fn from_str(s: &str) -> SdkResult<Self> {
        Self::parse(s)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ItemStack {
    pub material: MaterialId,
    pub amount: u8,
    #[cfg_attr(feature = "serde", serde(default))]
    pub components: DataComponentMap,
    #[cfg_attr(feature = "serde", serde(default, skip))]
    pub raw_components: NbtCompound,
}

impl ItemStack {
    pub fn new(material: MaterialId, amount: u8) -> SdkResult<Self> {
        if amount > MAX_STACK_SIZE {
            return Err(SdkError::InvalidArgument(format!(
                "item stack amount {amount} exceeds max stack size {MAX_STACK_SIZE}"
            )));
        }
        Ok(Self {
            material,
            amount,
            components: DataComponentMap::default(),
            raw_components: NbtCompound::new(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.amount == 0
    }

    pub fn raw_components(&self) -> &NbtCompound {
        &self.raw_components
    }

    pub fn raw_components_mut(&mut self) -> &mut NbtCompound {
        &mut self.raw_components
    }

    pub fn set_raw_components(&mut self, raw_components: NbtCompound) {
        self.raw_components = raw_components;
    }

    pub fn with_raw_components(mut self, raw_components: NbtCompound) -> Self {
        self.raw_components = raw_components;
        self
    }

    pub fn max_stack_size(&self) -> u8 {
        self.components.max_stack_size.unwrap_or(64)
    }

    pub fn with_display_name(mut self, name: Component) -> Self {
        self.components.custom_name = Some(name);
        self
    }

    pub fn with_lore(mut self, lore: Vec<Component>) -> Self {
        self.components.lore = lore;
        self
    }

    pub fn with_enchantment(mut self, key: NamespacedKey, level: u16) -> Self {
        self.components.enchantments.insert(key, level);
        self
    }

    pub fn with_custom_model_data(mut self, data: i32) -> Self {
        self.components.custom_model_data = Some(data);
        self
    }

    pub fn with_unbreakable(mut self, unbreakable: bool) -> Self {
        self.components.unbreakable = unbreakable;
        self
    }

    pub fn with_flag(mut self, flag: ItemFlag) -> Self {
        self.components.flags.insert(flag);
        self
    }

    pub fn with_meta(mut self, meta: ItemMetaData) -> Self {
        self.components.apply_meta(meta);
        self
    }

    pub fn with_dyed_color(mut self, color: (u8, u8, u8)) -> Self {
        self.components.dyed_color = Some(color);
        self
    }

    pub fn with_trim(mut self, trim: ArmorTrim) -> Self {
        self.components.trim = Some(trim);
        self
    }

    pub fn with_damage(mut self, damage: u32) -> Self {
        self.components.damage = Some(damage);
        self
    }

    pub fn with_max_damage(mut self, max_damage: u32) -> Self {
        self.components.max_damage = Some(max_damage);
        self
    }

    pub fn with_max_stack_size(mut self, size: u8) -> SdkResult<Self> {
        self.components.set_max_stack_size(size)?;
        Ok(self)
    }

    pub fn with_food(mut self, food: FoodProperties) -> Self {
        self.components.food = Some(food);
        self
    }

    pub fn with_tool(mut self, tool: ToolProperties) -> Self {
        self.components.tool = Some(tool);
        self
    }

    pub fn with_equippable(mut self, equippable: EquippableProperties) -> Self {
        self.components.equippable = Some(equippable);
        self
    }

    pub fn with_attribute_modifier(mut self, modifier: AttributeModifier) -> Self {
        self.components.attribute_modifiers.push(modifier);
        self
    }

    pub fn can_stack_with(&self, other: &Self) -> bool {
        self.material == other.material
            && self.components == other.components
            && self.raw_components == other.raw_components
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribute::AttributeOperation;
    use crate::entity::{EquipmentSlot, EquipmentSlotGroup};
    use crate::pdc::PdcValue;

    #[test]
    fn material_id_constructors_and_display() -> SdkResult<()> {
        let from_mc = MaterialId::minecraft("diamond_sword")?;
        assert_eq!(from_mc.to_string(), "minecraft:diamond_sword");
        assert_eq!(from_mc.key().namespace(), "minecraft");
        assert_eq!(from_mc.key().key(), "diamond_sword");

        let parsed_default = MaterialId::parse("stone")?;
        assert_eq!(parsed_default.to_string(), "minecraft:stone");

        let parsed_custom = MaterialId::parse("sunrise:ruby")?;
        assert_eq!(parsed_custom.to_string(), "sunrise:ruby");

        let from_key = MaterialId::new(NamespacedKey::new("custom", "wand")?);
        assert_eq!(from_key.to_string(), "custom:wand");

        assert!(matches!(
            MaterialId::minecraft("INVALID"),
            Err(SdkError::InvalidNamespacedKey(_))
        ));
        Ok(())
    }

    #[test]
    fn item_stack_bounds_and_empty() -> SdkResult<()> {
        let stone = MaterialId::minecraft("stone")?;

        let empty = ItemStack::new(stone.clone(), 0)?;
        assert!(empty.is_empty());
        assert_eq!(empty.max_stack_size(), 64);

        let normal = ItemStack::new(stone.clone(), 64)?;
        assert!(!normal.is_empty());

        let max_cap = ItemStack::new(stone.clone(), MAX_STACK_SIZE)?;
        assert!(!max_cap.is_empty());

        let overflow = ItemStack::new(stone.clone(), MAX_STACK_SIZE + 1);
        assert!(matches!(overflow, Err(SdkError::InvalidArgument(_))));

        let custom_cap = ItemStack::new(stone.clone(), 1)?.with_max_stack_size(16)?;
        assert_eq!(custom_cap.max_stack_size(), 16);

        assert!(matches!(
            ItemStack::new(stone, 1)?.with_max_stack_size(0),
            Err(SdkError::InvalidArgument(_))
        ));
        Ok(())
    }

    #[test]
    fn item_stack_builders_and_can_stack_with() -> SdkResult<()> {
        let sword = MaterialId::minecraft("diamond_sword")?;
        let sharpness = NamespacedKey::minecraft("sharpness")?;

        let a = ItemStack::new(sword.clone(), 1)?
            .with_display_name(Component::text("Excalibur"))
            .with_lore(vec![Component::text("Legendary")])
            .with_enchantment(sharpness.clone(), 5)
            .with_custom_model_data(42)
            .with_unbreakable(true);

        let b = ItemStack::new(sword.clone(), 3)?
            .with_display_name(Component::text("Excalibur"))
            .with_lore(vec![Component::text("Legendary")])
            .with_enchantment(sharpness.clone(), 5)
            .with_custom_model_data(42)
            .with_unbreakable(true);

        assert!(a.can_stack_with(&b));

        let diff_material = ItemStack::new(MaterialId::minecraft("iron_sword")?, 1)?;
        assert!(!a.can_stack_with(&diff_material));

        let diff_name = b.clone().with_display_name(Component::text("Other"));
        assert!(!a.can_stack_with(&diff_name));

        let diff_lore = b.clone().with_lore(vec![Component::text("Common")]);
        assert!(!a.can_stack_with(&diff_lore));

        let diff_ench = b.clone().with_enchantment(sharpness, 4);
        assert!(!a.can_stack_with(&diff_ench));

        let diff_cmd = b.clone().with_custom_model_data(7);
        assert!(!a.can_stack_with(&diff_cmd));

        let diff_unbreakable = b.clone().with_unbreakable(false);
        assert!(!a.can_stack_with(&diff_unbreakable));

        let mut diff_pdc = b.clone();
        diff_pdc
            .components
            .custom_data
            .set(NamespacedKey::new("plugin", "id")?, PdcValue::Int(1));
        assert!(!a.can_stack_with(&diff_pdc));

        let with_flag = b.clone().with_flag(ItemFlag::HideEnchants);
        assert!(!a.can_stack_with(&with_flag));
        assert!(with_flag.can_stack_with(&a.clone().with_flag(ItemFlag::HideEnchants)));

        let with_meta = b.clone().with_meta(ItemMetaData::Damageable {
            damage: 5,
            max_damage: Some(1561),
        });
        assert!(!a.can_stack_with(&with_meta));
        assert!(
            with_meta.can_stack_with(&a.clone().with_meta(ItemMetaData::Damageable {
                damage: 5,
                max_damage: Some(1561),
            }))
        );
        Ok(())
    }

    #[test]
    fn damaged_dyed_trimmed_leather_chestplate_composes_cleanly() -> SdkResult<()> {
        let trim = ArmorTrim {
            material: NamespacedKey::minecraft("amethyst")?,
            pattern: NamespacedKey::minecraft("silence")?,
        };
        let modifier = AttributeModifier::new(
            NamespacedKey::new("sunrise", "chest_armor")?,
            4.0,
            AttributeOperation::AddNumber,
            EquipmentSlotGroup::Chest,
        )?;

        let chestplate = ItemStack::new(MaterialId::minecraft("leather_chestplate")?, 1)?
            .with_damage(18)
            .with_max_damage(80)
            .with_dyed_color((140, 32, 220))
            .with_trim(trim.clone())
            .with_equippable(EquippableProperties {
                slot: EquipmentSlot::Chest,
                dispensable: true,
                swappable: true,
                damage_on_hurt: true,
            })
            .with_attribute_modifier(modifier.clone());

        assert_eq!(chestplate.components.damage, Some(18));
        assert_eq!(chestplate.components.max_damage, Some(80));
        assert_eq!(chestplate.components.dyed_color, Some((140, 32, 220)));
        assert_eq!(chestplate.components.trim, Some(trim));
        assert_eq!(
            chestplate.components.equippable,
            Some(EquippableProperties {
                slot: EquipmentSlot::Chest,
                dispensable: true,
                swappable: true,
                damage_on_hurt: true,
            })
        );
        assert_eq!(chestplate.components.attribute_modifiers, vec![modifier]);

        let via_meta = ItemStack::new(MaterialId::minecraft("leather_chestplate")?, 1)?
            .with_meta(ItemMetaData::Damageable {
                damage: 18,
                max_damage: Some(80),
            })
            .with_meta(ItemMetaData::LeatherArmor {
                color: (140, 32, 220),
            })
            .with_meta(ItemMetaData::Armor {
                trim: chestplate.components.trim.clone(),
            });

        assert_eq!(via_meta.components.damage, Some(18));
        assert_eq!(via_meta.components.max_damage, Some(80));
        assert_eq!(via_meta.components.dyed_color, Some((140, 32, 220)));
        assert_eq!(via_meta.components.trim, chestplate.components.trim);

        let food_tool = ItemStack::new(MaterialId::minecraft("golden_apple")?, 1)?
            .with_food(FoodProperties {
                nutrition: 4,
                saturation: 9.6,
                can_always_eat: true,
            })
            .with_tool(ToolProperties {
                default_mining_speed: 1.5,
                damage_per_block: 1,
            });
        assert!(food_tool.components.food.is_some());
        assert!(food_tool.components.tool.is_some());

        Ok(())
    }

    #[test]
    fn ergonomic_vanilla_item_stack_without_parsing() -> SdkResult<()> {
        let trim = ArmorTrim {
            material: trim::material::AMETHYST,
            pattern: trim::pattern::SILENCE,
        };

        let chestplate = ItemStack::new(crate::material!(leather_chestplate), 1)?
            .with_damage(18)
            .with_max_damage(80)
            .with_dyed_color((140, 32, 220))
            .with_trim(trim.clone())
            .with_enchantment(enchantment::PROTECTION, 4)
            .with_unbreakable(false);

        assert_eq!(chestplate.material, MaterialId::LEATHER_CHESTPLATE);
        assert_eq!(chestplate.components.damage, Some(18));
        assert_eq!(chestplate.components.max_damage, Some(80));
        assert_eq!(chestplate.components.dyed_color, Some((140, 32, 220)));
        assert_eq!(chestplate.components.trim, Some(trim));
        assert_eq!(
            chestplate
                .components
                .enchantments
                .get(&enchantment::PROTECTION),
            Some(&4)
        );
        Ok(())
    }

    #[test]
    fn vanilla_constants_round_trip_to_string_key() -> SdkResult<()> {
        let sharpness = NamespacedKey::parse(&enchantment::SHARPNESS.to_string())?;
        assert_eq!(sharpness, enchantment::SHARPNESS);
        assert_eq!(enchantment::SHARPNESS.to_string(), "minecraft:sharpness");

        assert_eq!(trim::pattern::SILENCE.namespace(), "minecraft");
        assert_eq!(trim::pattern::SILENCE.key(), "silence");
        assert_eq!(trim::material::AMETHYST.to_string(), "minecraft:amethyst");
        assert_eq!(
            MaterialId::DIAMOND_SWORD.to_string(),
            "minecraft:diamond_sword"
        );
        assert_eq!(crate::material!(diamond_sword), MaterialId::DIAMOND_SWORD);
        Ok(())
    }
}
