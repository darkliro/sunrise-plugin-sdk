use std::collections::BTreeMap;

use crate::error::{SdkError, SdkResult};
use crate::item::{ItemStack, MaterialId};
use crate::pdc::NamespacedKey;

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RecipeChoice {
    Material(Vec<MaterialId>),
    Exact(Vec<ItemStack>),
}

impl RecipeChoice {
    pub fn material(material: MaterialId) -> Self {
        Self::Material(vec![material])
    }

    pub fn exact(item: ItemStack) -> Self {
        Self::Exact(vec![item])
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawShapedRecipe"))]
pub struct ShapedRecipe {
    key: NamespacedKey,
    result: ItemStack,
    shape: Vec<String>,
    ingredients: BTreeMap<char, RecipeChoice>,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawShapedRecipe {
    key: NamespacedKey,
    result: ItemStack,
    shape: Vec<String>,
    ingredients: BTreeMap<char, RecipeChoice>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawShapedRecipe> for ShapedRecipe {
    type Error = SdkError;

    fn try_from(raw: RawShapedRecipe) -> Result<Self, Self::Error> {
        Self::new(raw.key, raw.result, raw.shape, raw.ingredients)
    }
}

impl ShapedRecipe {
    pub fn new(
        key: NamespacedKey,
        result: ItemStack,
        shape: Vec<String>,
        ingredients: BTreeMap<char, RecipeChoice>,
    ) -> SdkResult<Self> {
        if shape.is_empty() || shape.len() > 3 {
            return Err(SdkError::InvalidRecipe(format!(
                "shaped recipe must have 1..=3 rows, got {}",
                shape.len()
            )));
        }

        let Some(first_row) = shape.first() else {
            return Err(SdkError::InvalidRecipe(
                "shaped recipe must have 1..=3 rows, got 0".to_owned(),
            ));
        };
        let cols = first_row.chars().count();
        if cols == 0 || cols > 3 {
            return Err(SdkError::InvalidRecipe(format!(
                "shaped recipe must have 1..=3 columns, got {cols}"
            )));
        }

        for (row_idx, row) in shape.iter().enumerate() {
            let row_cols = row.chars().count();
            if row_cols != cols {
                return Err(SdkError::InvalidRecipe(format!(
                    "shaped recipe row {row_idx} has {row_cols} columns, expected {cols}"
                )));
            }
        }

        Ok(Self {
            key,
            result,
            shape,
            ingredients,
        })
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.key
    }

    pub fn result(&self) -> &ItemStack {
        &self.result
    }

    pub fn shape(&self) -> &[String] {
        &self.shape
    }

    pub fn ingredients(&self) -> &BTreeMap<char, RecipeChoice> {
        &self.ingredients
    }

    pub fn rows(&self) -> usize {
        self.shape.len()
    }

    pub fn cols(&self) -> usize {
        self.shape.first().map_or(0, |row| row.chars().count())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShapelessRecipe {
    pub key: NamespacedKey,
    pub result: ItemStack,
    pub ingredients: Vec<RecipeChoice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CookingKind {
    Furnace,
    Blasting,
    Smoking,
    Campfire,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CookingRecipe {
    pub key: NamespacedKey,
    pub kind: CookingKind,
    pub input: RecipeChoice,
    pub result: ItemStack,
    pub experience: f32,
    pub cooking_time_ticks: u32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StonecuttingRecipe {
    pub key: NamespacedKey,
    pub input: RecipeChoice,
    pub result: ItemStack,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SmithingTransformRecipe {
    pub key: NamespacedKey,
    pub template: RecipeChoice,
    pub base: RecipeChoice,
    pub addition: RecipeChoice,
    pub result: ItemStack,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SmithingTrimRecipe {
    pub key: NamespacedKey,
    pub template: RecipeChoice,
    pub base: RecipeChoice,
    pub addition: RecipeChoice,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Recipe {
    Shaped(ShapedRecipe),
    Shapeless(ShapelessRecipe),
    Cooking(CookingRecipe),
    Stonecutting(StonecuttingRecipe),
    SmithingTransform(SmithingTransformRecipe),
    SmithingTrim(SmithingTrimRecipe),
}

impl Recipe {
    pub fn key(&self) -> &NamespacedKey {
        match self {
            Self::Shaped(recipe) => recipe.key(),
            Self::Shapeless(recipe) => &recipe.key,
            Self::Cooking(recipe) => &recipe.key,
            Self::Stonecutting(recipe) => &recipe.key,
            Self::SmithingTransform(recipe) => &recipe.key,
            Self::SmithingTrim(recipe) => &recipe.key,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RecipeRegistry {
    recipes: BTreeMap<NamespacedKey, Recipe>,
}

impl RecipeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, recipe: Recipe) -> Option<Recipe> {
        self.recipes.insert(recipe.key().clone(), recipe)
    }

    pub fn get(&self, key: &NamespacedKey) -> Option<&Recipe> {
        self.recipes.get(key)
    }

    pub fn remove(&mut self, key: &NamespacedKey) -> Option<Recipe> {
        self.recipes.remove(key)
    }

    pub fn all(&self) -> impl Iterator<Item = &Recipe> {
        self.recipes.values()
    }

    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> SdkResult<NamespacedKey> {
        NamespacedKey::new("test", name)
    }

    fn item(material: &str, amount: u8) -> SdkResult<ItemStack> {
        ItemStack::new(MaterialId::minecraft(material)?, amount)
    }

    #[test]
    fn shaped_recipe_valid_dimensions() -> SdkResult<()> {
        let mut ingredients = BTreeMap::new();
        ingredients.insert(
            'D',
            RecipeChoice::material(MaterialId::minecraft("diamond")?),
        );
        ingredients.insert('S', RecipeChoice::material(MaterialId::minecraft("stick")?));

        let recipe = ShapedRecipe::new(
            key("diamond_sword")?,
            item("diamond_sword", 1)?,
            vec!["D".to_owned(), "D".to_owned(), "S".to_owned()],
            ingredients,
        )?;

        assert_eq!(recipe.rows(), 3);
        assert_eq!(recipe.cols(), 1);
        assert_eq!(recipe.shape().len(), 3);
        Ok(())
    }

    #[test]
    fn shaped_recipe_rejects_bad_dimensions() -> SdkResult<()> {
        let result = item("stick", 4)?;

        assert!(matches!(
            ShapedRecipe::new(key("empty")?, result.clone(), vec![], BTreeMap::new()),
            Err(SdkError::InvalidRecipe(_))
        ));

        assert!(matches!(
            ShapedRecipe::new(
                key("too_many_rows")?,
                result.clone(),
                vec![
                    "A".to_owned(),
                    "A".to_owned(),
                    "A".to_owned(),
                    "A".to_owned()
                ],
                BTreeMap::new(),
            ),
            Err(SdkError::InvalidRecipe(_))
        ));

        assert!(matches!(
            ShapedRecipe::new(
                key("empty_col")?,
                result.clone(),
                vec![String::new()],
                BTreeMap::new(),
            ),
            Err(SdkError::InvalidRecipe(_))
        ));

        assert!(matches!(
            ShapedRecipe::new(
                key("too_wide")?,
                result.clone(),
                vec!["ABCD".to_owned()],
                BTreeMap::new(),
            ),
            Err(SdkError::InvalidRecipe(_))
        ));

        assert!(matches!(
            ShapedRecipe::new(
                key("jagged")?,
                result,
                vec!["AB".to_owned(), "A".to_owned()],
                BTreeMap::new(),
            ),
            Err(SdkError::InvalidRecipe(_))
        ));

        Ok(())
    }

    #[test]
    fn recipe_registry_crud_and_variants() -> SdkResult<()> {
        let mut registry = RecipeRegistry::new();
        assert!(registry.is_empty());

        let shaped = Recipe::Shaped(ShapedRecipe::new(
            key("shaped")?,
            item("stick", 4)?,
            vec!["P".to_owned(), "P".to_owned()],
            BTreeMap::from([(
                'P',
                RecipeChoice::material(MaterialId::minecraft("oak_planks")?),
            )]),
        )?);
        let shapeless = Recipe::Shapeless(ShapelessRecipe {
            key: key("shapeless")?,
            result: item("oak_planks", 4)?,
            ingredients: vec![RecipeChoice::exact(item("oak_log", 1)?)],
        });
        let cooking = Recipe::Cooking(CookingRecipe {
            key: key("cooking")?,
            kind: CookingKind::Blasting,
            input: RecipeChoice::material(MaterialId::minecraft("raw_iron")?),
            result: item("iron_ingot", 1)?,
            experience: 0.7,
            cooking_time_ticks: 100,
        });
        let stonecutting = Recipe::Stonecutting(StonecuttingRecipe {
            key: key("stonecutting")?,
            input: RecipeChoice::material(MaterialId::minecraft("stone")?),
            result: item("stone_bricks", 1)?,
        });
        let transform = Recipe::SmithingTransform(SmithingTransformRecipe {
            key: key("transform")?,
            template: RecipeChoice::material(MaterialId::minecraft(
                "netherite_upgrade_smithing_template",
            )?),
            base: RecipeChoice::material(MaterialId::minecraft("diamond_chestplate")?),
            addition: RecipeChoice::material(MaterialId::minecraft("netherite_ingot")?),
            result: item("netherite_chestplate", 1)?,
        });
        let trim = Recipe::SmithingTrim(SmithingTrimRecipe {
            key: key("trim")?,
            template: RecipeChoice::material(MaterialId::minecraft(
                "coast_armor_trim_smithing_template",
            )?),
            base: RecipeChoice::material(MaterialId::minecraft("iron_chestplate")?),
            addition: RecipeChoice::material(MaterialId::minecraft("gold_ingot")?),
        });

        for recipe in [shaped, shapeless, cooking, stonecutting, transform, trim] {
            assert!(registry.register(recipe).is_none());
        }

        assert_eq!(registry.len(), 6);
        assert_eq!(registry.all().count(), 6);

        let cooking_key = key("cooking")?;
        assert!(registry.get(&cooking_key).is_some());
        assert!(registry.remove(&cooking_key).is_some());
        assert!(registry.get(&cooking_key).is_none());
        assert_eq!(registry.len(), 5);

        Ok(())
    }
}
