use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use crate::component::Component;
use crate::error::{SdkError, SdkResult};
use crate::item_meta::{ItemFlag, ItemMetaData};
use crate::pdc::{NamespacedKey, PersistentDataContainer};

pub const MAX_STACK_SIZE: u8 = 99;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MaterialId(NamespacedKey);

impl MaterialId {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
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
    pub display_name: Option<Component>,
    pub lore: Vec<Component>,
    pub enchantments: BTreeMap<NamespacedKey, u16>,
    pub custom_model_data: Option<i32>,
    pub unbreakable: bool,
    pub pdc: PersistentDataContainer,
    pub flags: BTreeSet<ItemFlag>,
    pub meta: Option<ItemMetaData>,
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
            display_name: None,
            lore: Vec::new(),
            enchantments: BTreeMap::new(),
            custom_model_data: None,
            unbreakable: false,
            pdc: PersistentDataContainer::new(),
            flags: BTreeSet::new(),
            meta: None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.amount == 0
    }

    pub fn with_display_name(mut self, name: Component) -> Self {
        self.display_name = Some(name);
        self
    }

    pub fn with_lore(mut self, lore: Vec<Component>) -> Self {
        self.lore = lore;
        self
    }

    pub fn with_enchantment(mut self, key: NamespacedKey, level: u16) -> Self {
        self.enchantments.insert(key, level);
        self
    }

    pub fn with_custom_model_data(mut self, data: i32) -> Self {
        self.custom_model_data = Some(data);
        self
    }

    pub fn with_unbreakable(mut self, unbreakable: bool) -> Self {
        self.unbreakable = unbreakable;
        self
    }

    pub fn with_flag(mut self, flag: ItemFlag) -> Self {
        self.flags.insert(flag);
        self
    }

    pub fn with_meta(mut self, meta: ItemMetaData) -> Self {
        self.meta = Some(meta);
        self
    }

    pub fn can_stack_with(&self, other: &Self) -> bool {
        self.material == other.material
            && self.display_name == other.display_name
            && self.lore == other.lore
            && self.enchantments == other.enchantments
            && self.custom_model_data == other.custom_model_data
            && self.unbreakable == other.unbreakable
            && self.pdc == other.pdc
            && self.flags == other.flags
            && self.meta == other.meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

        let normal = ItemStack::new(stone.clone(), 64)?;
        assert!(!normal.is_empty());

        let max_cap = ItemStack::new(stone.clone(), MAX_STACK_SIZE)?;
        assert!(!max_cap.is_empty());

        let overflow = ItemStack::new(stone, MAX_STACK_SIZE + 1);
        assert!(matches!(overflow, Err(SdkError::InvalidArgument(_))));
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
            .pdc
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
}
