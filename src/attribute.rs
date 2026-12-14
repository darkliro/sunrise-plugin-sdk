use std::collections::BTreeMap;

use crate::entity::EquipmentSlotGroup;
use crate::error::{SdkError, SdkResult};
use crate::pdc::NamespacedKey;

fn minecraft_key(key: &'static str) -> NamespacedKey {
    match NamespacedKey::minecraft(key) {
        Ok(parsed) => parsed,
        Err(_) => unreachable!("static minecraft attribute key is always valid"),
    }
}

fn validate_finite(value: f64, label: &str) -> SdkResult<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(SdkError::InvalidAttribute(format!(
            "{label} must be finite, got {value}"
        )))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Attribute {
    MaxHealth,
    FollowRange,
    KnockbackResistance,
    MovementSpeed,
    FlyingSpeed,
    AttackDamage,
    AttackKnockback,
    AttackSpeed,
    Armor,
    ArmorToughness,
    Luck,
    Scale,
    StepHeight,
    Gravity,
    SafeFallDistance,
    FallDamageMultiplier,
    BlockInteractionRange,
    EntityInteractionRange,
    BlockBreakSpeed,
    MiningEfficiency,
    OxygenBonus,
    WaterMovementEfficiency,
    SubmergedMiningSpeed,
    SneakingSpeed,
    SweepingDamageRatio,
    BurningTime,
    ExplosionKnockbackResistance,
    MovementEfficiency,
    JumpStrength,
}

impl Attribute {
    pub fn key(self) -> NamespacedKey {
        match self {
            Self::MaxHealth => minecraft_key("max_health"),
            Self::FollowRange => minecraft_key("follow_range"),
            Self::KnockbackResistance => minecraft_key("knockback_resistance"),
            Self::MovementSpeed => minecraft_key("movement_speed"),
            Self::FlyingSpeed => minecraft_key("flying_speed"),
            Self::AttackDamage => minecraft_key("attack_damage"),
            Self::AttackKnockback => minecraft_key("attack_knockback"),
            Self::AttackSpeed => minecraft_key("attack_speed"),
            Self::Armor => minecraft_key("armor"),
            Self::ArmorToughness => minecraft_key("armor_toughness"),
            Self::Luck => minecraft_key("luck"),
            Self::Scale => minecraft_key("scale"),
            Self::StepHeight => minecraft_key("step_height"),
            Self::Gravity => minecraft_key("gravity"),
            Self::SafeFallDistance => minecraft_key("safe_fall_distance"),
            Self::FallDamageMultiplier => minecraft_key("fall_damage_multiplier"),
            Self::BlockInteractionRange => minecraft_key("block_interaction_range"),
            Self::EntityInteractionRange => minecraft_key("entity_interaction_range"),
            Self::BlockBreakSpeed => minecraft_key("block_break_speed"),
            Self::MiningEfficiency => minecraft_key("mining_efficiency"),
            Self::OxygenBonus => minecraft_key("oxygen_bonus"),
            Self::WaterMovementEfficiency => minecraft_key("water_movement_efficiency"),
            Self::SubmergedMiningSpeed => minecraft_key("submerged_mining_speed"),
            Self::SneakingSpeed => minecraft_key("sneaking_speed"),
            Self::SweepingDamageRatio => minecraft_key("sweeping_damage_ratio"),
            Self::BurningTime => minecraft_key("burning_time"),
            Self::ExplosionKnockbackResistance => minecraft_key("explosion_knockback_resistance"),
            Self::MovementEfficiency => minecraft_key("movement_efficiency"),
            Self::JumpStrength => minecraft_key("jump_strength"),
        }
    }

    pub fn from_key(key: &NamespacedKey) -> Option<Self> {
        let name = key.key();
        let candidates = [
            Self::MaxHealth,
            Self::FollowRange,
            Self::KnockbackResistance,
            Self::MovementSpeed,
            Self::FlyingSpeed,
            Self::AttackDamage,
            Self::AttackKnockback,
            Self::AttackSpeed,
            Self::Armor,
            Self::ArmorToughness,
            Self::Luck,
            Self::Scale,
            Self::StepHeight,
            Self::Gravity,
            Self::SafeFallDistance,
            Self::FallDamageMultiplier,
            Self::BlockInteractionRange,
            Self::EntityInteractionRange,
            Self::BlockBreakSpeed,
            Self::MiningEfficiency,
            Self::OxygenBonus,
            Self::WaterMovementEfficiency,
            Self::SubmergedMiningSpeed,
            Self::SneakingSpeed,
            Self::SweepingDamageRatio,
            Self::BurningTime,
            Self::ExplosionKnockbackResistance,
            Self::MovementEfficiency,
            Self::JumpStrength,
        ];
        candidates
            .into_iter()
            .find(|attribute| attribute.key().key() == name)
    }

    pub const fn default_base_value(self) -> f64 {
        match self {
            Self::MaxHealth => 20.0,
            Self::FollowRange => 32.0,
            Self::KnockbackResistance => 0.0,
            Self::MovementSpeed => 0.7,
            Self::FlyingSpeed => 0.4,
            Self::AttackDamage => 2.0,
            Self::AttackKnockback => 0.0,
            Self::AttackSpeed => 4.0,
            Self::Armor => 0.0,
            Self::ArmorToughness => 0.0,
            Self::Luck => 0.0,
            Self::Scale => 1.0,
            Self::StepHeight => 0.6,
            Self::Gravity => 0.08,
            Self::SafeFallDistance => 3.0,
            Self::FallDamageMultiplier => 1.0,
            Self::BlockInteractionRange => 4.5,
            Self::EntityInteractionRange => 3.0,
            Self::BlockBreakSpeed => 1.0,
            Self::MiningEfficiency => 0.0,
            Self::OxygenBonus => 0.0,
            Self::WaterMovementEfficiency => 0.0,
            Self::SubmergedMiningSpeed => 0.2,
            Self::SneakingSpeed => 0.3,
            Self::SweepingDamageRatio => 0.0,
            Self::BurningTime => 1.0,
            Self::ExplosionKnockbackResistance => 0.0,
            Self::MovementEfficiency => 0.0,
            Self::JumpStrength => 0.42,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AttributeOperation {
    AddNumber,
    AddScalar,
    MultiplyScalar1,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawAttributeModifier"))]
pub struct AttributeModifier {
    key: NamespacedKey,
    amount: f64,
    operation: AttributeOperation,
    slot: EquipmentSlotGroup,
}

impl AttributeModifier {
    pub fn new(
        key: NamespacedKey,
        amount: f64,
        operation: AttributeOperation,
        slot: EquipmentSlotGroup,
    ) -> SdkResult<Self> {
        validate_finite(amount, "attribute modifier amount")?;
        Ok(Self {
            key,
            amount,
            operation,
            slot,
        })
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.key
    }

    pub const fn amount(&self) -> f64 {
        self.amount
    }

    pub const fn operation(&self) -> AttributeOperation {
        self.operation
    }

    pub const fn slot(&self) -> EquipmentSlotGroup {
        self.slot
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawAttributeModifier {
    key: NamespacedKey,
    amount: f64,
    operation: AttributeOperation,
    slot: EquipmentSlotGroup,
}

#[cfg(feature = "serde")]
impl TryFrom<RawAttributeModifier> for AttributeModifier {
    type Error = SdkError;

    fn try_from(raw: RawAttributeModifier) -> Result<Self, Self::Error> {
        Self::new(raw.key, raw.amount, raw.operation, raw.slot)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawAttributeInstance"))]
pub struct AttributeInstance {
    attribute: Attribute,
    base_value: f64,
    modifiers: BTreeMap<NamespacedKey, AttributeModifier>,
}

impl AttributeInstance {
    pub fn new(attribute: Attribute) -> Self {
        Self {
            attribute,
            base_value: attribute.default_base_value(),
            modifiers: BTreeMap::new(),
        }
    }

    pub fn with_base_value(attribute: Attribute, base_value: f64) -> SdkResult<Self> {
        validate_finite(base_value, "attribute base_value")?;
        Ok(Self {
            attribute,
            base_value,
            modifiers: BTreeMap::new(),
        })
    }

    pub const fn attribute(&self) -> Attribute {
        self.attribute
    }

    pub const fn base_value(&self) -> f64 {
        self.base_value
    }

    pub fn set_base_value(&mut self, base_value: f64) -> SdkResult<()> {
        validate_finite(base_value, "attribute base_value")?;
        self.base_value = base_value;
        Ok(())
    }

    pub fn modifiers(&self) -> &BTreeMap<NamespacedKey, AttributeModifier> {
        &self.modifiers
    }

    pub fn add_modifier(&mut self, modifier: AttributeModifier) -> Option<AttributeModifier> {
        self.modifiers.insert(modifier.key().clone(), modifier)
    }

    pub fn remove_modifier(&mut self, key: &NamespacedKey) -> Option<AttributeModifier> {
        self.modifiers.remove(key)
    }

    pub fn value(&self) -> f64 {
        let mut total = self.base_value;
        let mut scalar_sum = 0.0;

        for modifier in self.modifiers.values() {
            match modifier.operation {
                AttributeOperation::AddNumber => total += modifier.amount,
                AttributeOperation::AddScalar => scalar_sum += modifier.amount,
                AttributeOperation::MultiplyScalar1 => {}
            }
        }

        total *= 1.0 + scalar_sum;

        for modifier in self.modifiers.values() {
            if modifier.operation == AttributeOperation::MultiplyScalar1 {
                total *= 1.0 + modifier.amount;
            }
        }

        total
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawAttributeInstance {
    attribute: Attribute,
    base_value: f64,
    modifiers: BTreeMap<NamespacedKey, AttributeModifier>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawAttributeInstance> for AttributeInstance {
    type Error = SdkError;

    fn try_from(raw: RawAttributeInstance) -> Result<Self, Self::Error> {
        validate_finite(raw.base_value, "attribute base_value")?;
        Ok(Self {
            attribute: raw.attribute,
            base_value: raw.base_value,
            modifiers: raw.modifiers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_keys_and_defaults() {
        assert_eq!(
            Attribute::MaxHealth.key().to_string(),
            "minecraft:max_health"
        );
        assert_eq!(Attribute::MaxHealth.default_base_value(), 20.0);
        assert_eq!(Attribute::Gravity.key().to_string(), "minecraft:gravity");
        assert_eq!(Attribute::Gravity.default_base_value(), 0.08);
        assert_eq!(
            Attribute::ExplosionKnockbackResistance.key().to_string(),
            "minecraft:explosion_knockback_resistance"
        );
        assert_eq!(Attribute::JumpStrength.default_base_value(), 0.42);
    }

    #[test]
    fn modifier_rejects_non_finite_amount() -> SdkResult<()> {
        let key = NamespacedKey::new("test", "mod")?;
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = AttributeModifier::new(
                key.clone(),
                bad,
                AttributeOperation::AddNumber,
                EquipmentSlotGroup::Any,
            );
            assert!(matches!(err, Err(SdkError::InvalidAttribute(_))));
        }
        Ok(())
    }

    #[test]
    fn instance_rejects_non_finite_base_value() {
        let mut inst = AttributeInstance::new(Attribute::AttackDamage);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                inst.set_base_value(bad),
                Err(SdkError::InvalidAttribute(_))
            ));
            assert!(matches!(
                AttributeInstance::with_base_value(Attribute::AttackDamage, bad),
                Err(SdkError::InvalidAttribute(_))
            ));
        }
        assert_eq!(inst.base_value(), 2.0);
    }

    #[test]
    fn instance_paper_value_formula_and_modifier_ops() -> SdkResult<()> {
        let mut inst = AttributeInstance::with_base_value(Attribute::MaxHealth, 10.0)?;
        let k1 = NamespacedKey::new("test", "add1")?;
        let k2 = NamespacedKey::new("test", "add2")?;
        let k3 = NamespacedKey::new("test", "scalar1")?;
        let k4 = NamespacedKey::new("test", "scalar2")?;
        let k5 = NamespacedKey::new("test", "mul1")?;
        let k6 = NamespacedKey::new("test", "mul2")?;

        inst.add_modifier(AttributeModifier::new(
            k1.clone(),
            4.0,
            AttributeOperation::AddNumber,
            EquipmentSlotGroup::Any,
        )?);
        inst.add_modifier(AttributeModifier::new(
            k2,
            6.0,
            AttributeOperation::AddNumber,
            EquipmentSlotGroup::MainHand,
        )?);
        inst.add_modifier(AttributeModifier::new(
            k3,
            0.2,
            AttributeOperation::AddScalar,
            EquipmentSlotGroup::Armor,
        )?);
        inst.add_modifier(AttributeModifier::new(
            k4,
            0.3,
            AttributeOperation::AddScalar,
            EquipmentSlotGroup::Armor,
        )?);
        inst.add_modifier(AttributeModifier::new(
            k5,
            0.5,
            AttributeOperation::MultiplyScalar1,
            EquipmentSlotGroup::Any,
        )?);
        inst.add_modifier(AttributeModifier::new(
            k6,
            0.1,
            AttributeOperation::MultiplyScalar1,
            EquipmentSlotGroup::Any,
        )?);

        // (10 + 4 + 6) * (1 + 0.2 + 0.3) * (1 + 0.5) * (1 + 0.1) = 49.5
        assert!((inst.value() - 49.5).abs() < 1e-12);

        let removed = inst.remove_modifier(&k1);
        assert!(removed.is_some());
        // (10 + 6) * 1.5 * 1.5 * 1.1 = 39.6
        assert!((inst.value() - 39.6).abs() < 1e-12);
        Ok(())
    }
}
