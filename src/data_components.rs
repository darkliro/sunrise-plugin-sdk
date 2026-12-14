use std::collections::{BTreeMap, BTreeSet};

use crate::attribute::AttributeModifier;
use crate::component::Component;
use crate::entity::EquipmentSlot;
use crate::error::{SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::item::{ItemStack, MAX_STACK_SIZE};
use crate::item_meta::{
    ArmorTrim, BannerPattern, BookGeneration, FireworkEffect, ItemFlag, ItemMetaData,
};
use crate::pdc::{NamespacedKey, PersistentDataContainer};
use crate::potion::PotionEffect;
use crate::spatial::Location;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ItemRarity {
    #[default]
    Common,
    Uncommon,
    Rare,
    Epic,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FoodProperties {
    pub nutrition: u32,
    pub saturation: f32,
    pub can_always_eat: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ConsumableProperties {
    pub consume_seconds: f32,
    pub has_consume_particles: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EquippableProperties {
    pub slot: EquipmentSlot,
    pub dispensable: bool,
    pub swappable: bool,
    pub damage_on_hurt: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ToolProperties {
    pub default_mining_speed: f32,
    pub damage_per_block: u32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WrittenBookContent {
    pub title: Option<String>,
    pub author: Option<String>,
    pub pages: Vec<Component>,
    pub generation: BookGeneration,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PotionContents {
    pub base_potion: Option<NamespacedKey>,
    pub custom_effects: Vec<PotionEffect>,
    pub color: Option<(u8, u8, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SkullProfile {
    pub owning_player: Option<PlayerId>,
    pub profile_textures: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FireworksData {
    pub power: u8,
    pub effects: Vec<FireworkEffect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MapData {
    pub map_id: Option<i32>,
    pub scaling: bool,
    pub color: Option<(u8, u8, u8)>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LodestoneTracker {
    pub lodestone: Option<Location>,
    pub tracked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DataComponentMap {
    #[cfg_attr(feature = "serde", serde(default))]
    pub custom_name: Option<Component>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub item_name: Option<Component>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub lore: Vec<Component>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub item_model: Option<NamespacedKey>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub tooltip_style: Option<NamespacedKey>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub rarity: Option<ItemRarity>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub custom_model_data: Option<i32>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub hide_tooltip: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub flags: BTreeSet<ItemFlag>,

    #[cfg_attr(feature = "serde", serde(default))]
    pub damage: Option<u32>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub max_damage: Option<u32>,
    #[cfg_attr(feature = "serde", serde(default))]
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "deserialize_max_stack_size")
    )]
    pub max_stack_size: Option<u8>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub unbreakable: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub repair_cost: Option<u32>,

    #[cfg_attr(feature = "serde", serde(default))]
    pub enchantments: BTreeMap<NamespacedKey, u16>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub stored_enchantments: BTreeMap<NamespacedKey, u16>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub attribute_modifiers: Vec<AttributeModifier>,

    #[cfg_attr(feature = "serde", serde(default))]
    pub dyed_color: Option<(u8, u8, u8)>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub trim: Option<ArmorTrim>,

    #[cfg_attr(feature = "serde", serde(default))]
    pub food: Option<FoodProperties>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub consumable: Option<ConsumableProperties>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub equippable: Option<EquippableProperties>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub tool: Option<ToolProperties>,

    #[cfg_attr(feature = "serde", serde(default))]
    pub written_book: Option<WrittenBookContent>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub potion_contents: Option<PotionContents>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub profile: Option<SkullProfile>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub fireworks: Option<FireworksData>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub banner_patterns: Vec<BannerPattern>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub map_data: Option<MapData>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub lodestone_tracker: Option<LodestoneTracker>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub bundle_contents: Vec<ItemStack>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub custom_data: PersistentDataContainer,
}

impl DataComponentMap {
    pub fn set_max_stack_size(&mut self, size: u8) -> SdkResult<()> {
        if !(1..=MAX_STACK_SIZE).contains(&size) {
            return Err(SdkError::InvalidArgument(format!(
                "max stack size {size} must be in 1..={MAX_STACK_SIZE}"
            )));
        }
        self.max_stack_size = Some(size);
        Ok(())
    }

    pub fn apply_meta(&mut self, meta: ItemMetaData) {
        match meta {
            ItemMetaData::Damageable { damage, max_damage } => {
                self.damage = Some(damage);
                self.max_damage = max_damage;
            }
            ItemMetaData::Book {
                title,
                author,
                pages,
                generation,
            } => {
                self.written_book = Some(WrittenBookContent {
                    title,
                    author,
                    pages,
                    generation,
                });
            }
            ItemMetaData::Potion {
                base_potion,
                custom_effects,
                color,
            } => {
                self.potion_contents = Some(PotionContents {
                    base_potion,
                    custom_effects,
                    color,
                });
            }
            ItemMetaData::Skull {
                owning_player,
                profile_textures,
            } => {
                self.profile = Some(SkullProfile {
                    owning_player,
                    profile_textures,
                });
            }
            ItemMetaData::LeatherArmor { color } => {
                self.dyed_color = Some(color);
            }
            ItemMetaData::Firework { power, effects } => {
                self.fireworks = Some(FireworksData { power, effects });
            }
            ItemMetaData::Banner { patterns } => {
                self.banner_patterns = patterns;
            }
            ItemMetaData::Map {
                map_id,
                scaling,
                color,
            } => {
                self.map_data = Some(MapData {
                    map_id,
                    scaling,
                    color,
                });
            }
            ItemMetaData::Compass {
                lodestone,
                lodestone_tracked,
            } => {
                self.lodestone_tracker = Some(LodestoneTracker {
                    lodestone,
                    tracked: lodestone_tracked,
                });
            }
            ItemMetaData::Bundle { items } => {
                self.bundle_contents = items;
            }
            ItemMetaData::Armor { trim } => {
                self.trim = trim;
            }
            ItemMetaData::EnchantmentStorage { stored_enchants } => {
                self.stored_enchantments = stored_enchants;
            }
        }
    }
}

#[cfg(feature = "serde")]
fn deserialize_max_stack_size<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    let val = Option::<u8>::deserialize(deserializer)?;
    if let Some(size) = val
        && !(1..=MAX_STACK_SIZE).contains(&size)
    {
        return Err(serde::de::Error::custom(format!(
            "max_stack_size must be in 1..={MAX_STACK_SIZE}, got {size}"
        )));
    }
    Ok(val)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::WorldId;
    use crate::item::MaterialId;
    use crate::potion::PotionEffectType;

    #[test]
    fn max_stack_size_validation() -> SdkResult<()> {
        let mut map = DataComponentMap::default();
        assert!(matches!(
            map.set_max_stack_size(0),
            Err(SdkError::InvalidArgument(_))
        ));
        assert!(matches!(
            map.set_max_stack_size(MAX_STACK_SIZE + 1),
            Err(SdkError::InvalidArgument(_))
        ));

        map.set_max_stack_size(1)?;
        assert_eq!(map.max_stack_size, Some(1));
        map.set_max_stack_size(MAX_STACK_SIZE)?;
        assert_eq!(map.max_stack_size, Some(MAX_STACK_SIZE));
        Ok(())
    }

    #[test]
    fn apply_meta_maps_all_twelve_variants() -> SdkResult<()> {
        let mut map = DataComponentMap::default();

        map.apply_meta(ItemMetaData::Damageable {
            damage: 14,
            max_damage: Some(80),
        });
        assert_eq!(map.damage, Some(14));
        assert_eq!(map.max_damage, Some(80));

        map.apply_meta(ItemMetaData::Book {
            title: Some("Codex".to_string()),
            author: Some("Sunrise".to_string()),
            pages: vec![Component::text("Page 1")],
            generation: BookGeneration::CopyOfOriginal,
        });
        assert_eq!(
            map.written_book,
            Some(WrittenBookContent {
                title: Some("Codex".to_string()),
                author: Some("Sunrise".to_string()),
                pages: vec![Component::text("Page 1")],
                generation: BookGeneration::CopyOfOriginal,
            })
        );

        let effect = PotionEffect::new(PotionEffectType::speed(), 200, 1, false, true, true)?;
        map.apply_meta(ItemMetaData::Potion {
            base_potion: Some(NamespacedKey::minecraft("swiftness")?),
            custom_effects: vec![effect.clone()],
            color: Some((10, 20, 30)),
        });
        assert_eq!(
            map.potion_contents,
            Some(PotionContents {
                base_potion: Some(NamespacedKey::minecraft("swiftness")?),
                custom_effects: vec![effect],
                color: Some((10, 20, 30)),
            })
        );

        map.apply_meta(ItemMetaData::Skull {
            owning_player: Some(PlayerId::new(7)),
            profile_textures: Some("tex".to_string()),
        });
        assert_eq!(
            map.profile,
            Some(SkullProfile {
                owning_player: Some(PlayerId::new(7)),
                profile_textures: Some("tex".to_string()),
            })
        );

        map.apply_meta(ItemMetaData::LeatherArmor {
            color: (200, 50, 25),
        });
        assert_eq!(map.dyed_color, Some((200, 50, 25)));

        let fw_effect = FireworkEffect {
            flicker: true,
            trail: true,
            colors: vec![(255, 0, 0)],
            fade_colors: vec![(0, 255, 0)],
        };
        map.apply_meta(ItemMetaData::Firework {
            power: 3,
            effects: vec![fw_effect.clone()],
        });
        assert_eq!(
            map.fireworks,
            Some(FireworksData {
                power: 3,
                effects: vec![fw_effect],
            })
        );

        let pattern = BannerPattern {
            color: 11,
            pattern: NamespacedKey::minecraft("cross")?,
        };
        map.apply_meta(ItemMetaData::Banner {
            patterns: vec![pattern.clone()],
        });
        assert_eq!(map.banner_patterns, vec![pattern]);

        map.apply_meta(ItemMetaData::Map {
            map_id: Some(42),
            scaling: true,
            color: Some((1, 2, 3)),
        });
        assert_eq!(
            map.map_data,
            Some(MapData {
                map_id: Some(42),
                scaling: true,
                color: Some((1, 2, 3)),
            })
        );

        let loc = Location::new(WorldId::new("overworld")?, 1.0, 64.0, 2.0, 0.0, 0.0);
        map.apply_meta(ItemMetaData::Compass {
            lodestone: Some(loc.clone()),
            lodestone_tracked: true,
        });
        assert_eq!(
            map.lodestone_tracker,
            Some(LodestoneTracker {
                lodestone: Some(loc),
                tracked: true,
            })
        );

        let item = ItemStack::new(MaterialId::minecraft("emerald")?, 2)?;
        map.apply_meta(ItemMetaData::Bundle {
            items: vec![item.clone()],
        });
        assert_eq!(map.bundle_contents, vec![item]);

        let trim = ArmorTrim {
            material: NamespacedKey::minecraft("gold")?,
            pattern: NamespacedKey::minecraft("rib")?,
        };
        map.apply_meta(ItemMetaData::Armor {
            trim: Some(trim.clone()),
        });
        assert_eq!(map.trim, Some(trim));

        let mut stored = BTreeMap::new();
        stored.insert(NamespacedKey::minecraft("mending")?, 1);
        map.apply_meta(ItemMetaData::EnchantmentStorage {
            stored_enchants: stored.clone(),
        });
        assert_eq!(map.stored_enchantments, stored);

        Ok(())
    }
}
