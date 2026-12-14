use std::collections::BTreeMap;

use crate::component::Component;
use crate::identity::PlayerId;
use crate::item::ItemStack;
use crate::pdc::NamespacedKey;
use crate::potion::PotionEffect;
use crate::spatial::Location;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ItemFlag {
    HideEnchants,
    HideAttributes,
    HideUnbreakable,
    HideDestroys,
    HidePlacedOn,
    HideAdditionalTooltip,
    HideDye,
    HideArmorTrim,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ArmorTrim {
    pub material: NamespacedKey,
    pub pattern: NamespacedKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FireworkEffect {
    pub flicker: bool,
    pub trail: bool,
    pub colors: Vec<(u8, u8, u8)>,
    pub fade_colors: Vec<(u8, u8, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BannerPattern {
    pub color: u8,
    pub pattern: NamespacedKey,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BookGeneration {
    #[default]
    Original,
    CopyOfOriginal,
    CopyOfCopy,
    Tattered,
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ItemMetaData {
    Damageable {
        damage: u32,
        max_damage: Option<u32>,
    },
    Book {
        title: Option<String>,
        author: Option<String>,
        pages: Vec<Component>,
        generation: BookGeneration,
    },
    Potion {
        base_potion: Option<NamespacedKey>,
        custom_effects: Vec<PotionEffect>,
        color: Option<(u8, u8, u8)>,
    },
    Skull {
        owning_player: Option<PlayerId>,
        profile_textures: Option<String>,
    },
    LeatherArmor {
        color: (u8, u8, u8),
    },
    Firework {
        power: u8,
        effects: Vec<FireworkEffect>,
    },
    Banner {
        patterns: Vec<BannerPattern>,
    },
    Map {
        map_id: Option<i32>,
        scaling: bool,
        color: Option<(u8, u8, u8)>,
    },
    Compass {
        lodestone: Option<Location>,
        lodestone_tracked: bool,
    },
    Bundle {
        items: Vec<ItemStack>,
    },
    Armor {
        trim: Option<ArmorTrim>,
    },
    EnchantmentStorage {
        stored_enchants: BTreeMap<NamespacedKey, u16>,
    },
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::error::SdkResult;
    use crate::identity::WorldId;
    use crate::item::MaterialId;
    use crate::potion::PotionEffectType;

    #[test]
    fn item_flag_ordering_and_set_dedup() {
        let mut flags = BTreeSet::new();
        flags.insert(ItemFlag::HideArmorTrim);
        flags.insert(ItemFlag::HideEnchants);
        flags.insert(ItemFlag::HideEnchants);
        flags.insert(ItemFlag::HideDye);

        assert_eq!(flags.len(), 3);
        assert!(flags.contains(&ItemFlag::HideEnchants));
        assert!(flags.contains(&ItemFlag::HideDye));
        assert!(flags.contains(&ItemFlag::HideArmorTrim));
        assert!(ItemFlag::HideEnchants < ItemFlag::HideArmorTrim);
    }

    #[test]
    fn item_meta_variants_construct_and_compare() -> SdkResult<()> {
        let damageable = ItemMetaData::Damageable {
            damage: 12,
            max_damage: Some(1561),
        };
        assert_eq!(damageable, damageable.clone());

        let book = ItemMetaData::Book {
            title: Some("Guide".to_string()),
            author: Some("Sunrise".to_string()),
            pages: vec![Component::text("Page 1")],
            generation: BookGeneration::default(),
        };
        assert_eq!(
            book,
            ItemMetaData::Book {
                title: Some("Guide".to_string()),
                author: Some("Sunrise".to_string()),
                pages: vec![Component::text("Page 1")],
                generation: BookGeneration::Original,
            }
        );

        let potion = ItemMetaData::Potion {
            base_potion: Some(NamespacedKey::minecraft("healing")?),
            custom_effects: vec![PotionEffect::new(
                PotionEffectType::speed(),
                200,
                1,
                false,
                true,
                true,
            )?],
            color: Some((255, 0, 128)),
        };
        assert_ne!(potion, damageable);

        let skull = ItemMetaData::Skull {
            owning_player: Some(PlayerId::new(42)),
            profile_textures: Some("base64-texture".to_string()),
        };
        assert_eq!(skull, skull.clone());

        let leather = ItemMetaData::LeatherArmor {
            color: (10, 20, 30),
        };
        assert_eq!(
            leather,
            ItemMetaData::LeatherArmor {
                color: (10, 20, 30)
            }
        );

        let firework = ItemMetaData::Firework {
            power: 2,
            effects: vec![FireworkEffect {
                flicker: true,
                trail: false,
                colors: vec![(255, 255, 0)],
                fade_colors: vec![(0, 0, 255)],
            }],
        };
        assert_eq!(firework, firework.clone());

        let banner = ItemMetaData::Banner {
            patterns: vec![BannerPattern {
                color: 14,
                pattern: NamespacedKey::minecraft("stripe_top")?,
            }],
        };
        assert_eq!(banner, banner.clone());

        let map = ItemMetaData::Map {
            map_id: Some(7),
            scaling: true,
            color: Some((100, 150, 200)),
        };
        assert_eq!(map, map.clone());

        let compass = ItemMetaData::Compass {
            lodestone: Some(Location::new(
                WorldId::new("overworld")?,
                10.0,
                64.0,
                -5.0,
                0.0,
                0.0,
            )),
            lodestone_tracked: true,
        };
        assert_eq!(compass, compass.clone());

        let bundle = ItemMetaData::Bundle {
            items: vec![ItemStack::new(MaterialId::minecraft("emerald")?, 4)?],
        };
        assert_eq!(bundle, bundle.clone());

        let armor = ItemMetaData::Armor {
            trim: Some(ArmorTrim {
                material: NamespacedKey::minecraft("diamond")?,
                pattern: NamespacedKey::minecraft("sentry")?,
            }),
        };
        assert_eq!(armor, armor.clone());

        let mut stored_enchants = BTreeMap::new();
        stored_enchants.insert(NamespacedKey::minecraft("mending")?, 1);
        let ench_storage = ItemMetaData::EnchantmentStorage { stored_enchants };
        assert_eq!(ench_storage, ench_storage.clone());

        Ok(())
    }
}
