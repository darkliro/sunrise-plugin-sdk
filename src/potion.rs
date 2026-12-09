use std::fmt;

use crate::error::{SdkError, SdkResult};
use crate::pdc::NamespacedKey;

fn minecraft_key(key: &'static str) -> NamespacedKey {
    match NamespacedKey::minecraft(key) {
        Ok(parsed) => parsed,
        Err(_) => unreachable!("static minecraft potion key is always valid"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct PotionEffectType(NamespacedKey);

impl PotionEffectType {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.0
    }

    pub fn speed() -> Self {
        Self(minecraft_key("speed"))
    }

    pub fn slowness() -> Self {
        Self(minecraft_key("slowness"))
    }

    pub fn haste() -> Self {
        Self(minecraft_key("haste"))
    }

    pub fn strength() -> Self {
        Self(minecraft_key("strength"))
    }

    pub fn instant_health() -> Self {
        Self(minecraft_key("instant_health"))
    }

    pub fn instant_damage() -> Self {
        Self(minecraft_key("instant_damage"))
    }

    pub fn jump_boost() -> Self {
        Self(minecraft_key("jump_boost"))
    }

    pub fn regeneration() -> Self {
        Self(minecraft_key("regeneration"))
    }

    pub fn resistance() -> Self {
        Self(minecraft_key("resistance"))
    }

    pub fn fire_resistance() -> Self {
        Self(minecraft_key("fire_resistance"))
    }

    pub fn water_breathing() -> Self {
        Self(minecraft_key("water_breathing"))
    }

    pub fn invisibility() -> Self {
        Self(minecraft_key("invisibility"))
    }

    pub fn night_vision() -> Self {
        Self(minecraft_key("night_vision"))
    }

    pub fn poison() -> Self {
        Self(minecraft_key("poison"))
    }

    pub fn wither() -> Self {
        Self(minecraft_key("wither"))
    }

    pub fn absorption() -> Self {
        Self(minecraft_key("absorption"))
    }

    pub fn glowing() -> Self {
        Self(minecraft_key("glowing"))
    }

    pub fn levitation() -> Self {
        Self(minecraft_key("levitation"))
    }

    pub fn slow_falling() -> Self {
        Self(minecraft_key("slow_falling"))
    }

    pub fn darkness() -> Self {
        Self(minecraft_key("darkness"))
    }
}

impl From<NamespacedKey> for PotionEffectType {
    fn from(key: NamespacedKey) -> Self {
        Self(key)
    }
}

impl fmt::Display for PotionEffectType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawPotionEffect"))]
pub struct PotionEffect {
    effect_type: PotionEffectType,
    duration_ticks: i32,
    amplifier: u8,
    ambient: bool,
    particles: bool,
    icon: bool,
}

impl PotionEffect {
    pub const INFINITE_DURATION: i32 = -1;

    pub fn new(
        effect_type: PotionEffectType,
        duration_ticks: i32,
        amplifier: u8,
        ambient: bool,
        particles: bool,
        icon: bool,
    ) -> SdkResult<Self> {
        if duration_ticks < Self::INFINITE_DURATION {
            return Err(SdkError::InvalidArgument(format!(
                "potion duration_ticks must be >= -1, got {duration_ticks}"
            )));
        }
        Ok(Self {
            effect_type,
            duration_ticks,
            amplifier,
            ambient,
            particles,
            icon,
        })
    }

    pub fn effect_type(&self) -> &PotionEffectType {
        &self.effect_type
    }

    pub const fn duration_ticks(&self) -> i32 {
        self.duration_ticks
    }

    pub const fn amplifier(&self) -> u8 {
        self.amplifier
    }

    pub const fn ambient(&self) -> bool {
        self.ambient
    }

    pub const fn particles(&self) -> bool {
        self.particles
    }

    pub const fn icon(&self) -> bool {
        self.icon
    }

    pub const fn is_infinite(&self) -> bool {
        self.duration_ticks == Self::INFINITE_DURATION
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawPotionEffect {
    effect_type: PotionEffectType,
    duration_ticks: i32,
    amplifier: u8,
    ambient: bool,
    particles: bool,
    icon: bool,
}

#[cfg(feature = "serde")]
impl TryFrom<RawPotionEffect> for PotionEffect {
    type Error = SdkError;

    fn try_from(raw: RawPotionEffect) -> Result<Self, Self::Error> {
        Self::new(
            raw.effect_type,
            raw.duration_ticks,
            raw.amplifier,
            raw.ambient,
            raw.particles,
            raw.icon,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potion_effect_type_standard_constants() {
        let pairs = [
            (PotionEffectType::speed(), "minecraft:speed"),
            (PotionEffectType::slowness(), "minecraft:slowness"),
            (PotionEffectType::haste(), "minecraft:haste"),
            (PotionEffectType::strength(), "minecraft:strength"),
            (
                PotionEffectType::instant_health(),
                "minecraft:instant_health",
            ),
            (
                PotionEffectType::instant_damage(),
                "minecraft:instant_damage",
            ),
            (PotionEffectType::jump_boost(), "minecraft:jump_boost"),
            (PotionEffectType::regeneration(), "minecraft:regeneration"),
            (PotionEffectType::resistance(), "minecraft:resistance"),
            (
                PotionEffectType::fire_resistance(),
                "minecraft:fire_resistance",
            ),
            (
                PotionEffectType::water_breathing(),
                "minecraft:water_breathing",
            ),
            (PotionEffectType::invisibility(), "minecraft:invisibility"),
            (PotionEffectType::night_vision(), "minecraft:night_vision"),
            (PotionEffectType::poison(), "minecraft:poison"),
            (PotionEffectType::wither(), "minecraft:wither"),
            (PotionEffectType::absorption(), "minecraft:absorption"),
            (PotionEffectType::glowing(), "minecraft:glowing"),
            (PotionEffectType::levitation(), "minecraft:levitation"),
            (PotionEffectType::slow_falling(), "minecraft:slow_falling"),
            (PotionEffectType::darkness(), "minecraft:darkness"),
        ];

        for (effect_type, expected) in pairs {
            assert_eq!(effect_type.to_string(), expected);
            assert_eq!(effect_type.key().to_string(), expected);
        }
    }

    #[test]
    fn potion_effect_finite_and_infinite_durations() -> SdkResult<()> {
        let finite = PotionEffect::new(PotionEffectType::speed(), 200, 1, false, true, true)?;
        assert_eq!(finite.effect_type(), &PotionEffectType::speed());
        assert_eq!(finite.duration_ticks(), 200);
        assert_eq!(finite.amplifier(), 1);
        assert!(!finite.ambient());
        assert!(finite.particles());
        assert!(finite.icon());
        assert!(!finite.is_infinite());

        let zero = PotionEffect::new(
            PotionEffectType::instant_health(),
            0,
            0,
            false,
            false,
            false,
        )?;
        assert!(!zero.is_infinite());

        let infinite = PotionEffect::new(
            PotionEffectType::night_vision(),
            PotionEffect::INFINITE_DURATION,
            0,
            true,
            false,
            true,
        )?;
        assert!(infinite.is_infinite());
        assert_eq!(infinite.duration_ticks(), -1);
        Ok(())
    }

    #[test]
    fn potion_effect_rejects_duration_below_minus_one() {
        for bad in [-2, -100, i32::MIN] {
            let err = PotionEffect::new(PotionEffectType::poison(), bad, 0, false, true, true);
            assert!(matches!(err, Err(SdkError::InvalidArgument(_))));
        }
    }
}
