use std::collections::BTreeMap;

use crate::error::{SdkError, SdkResult};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Environment {
    #[default]
    Normal,
    Nether,
    TheEnd,
    Custom,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Difficulty {
    Peaceful,
    Easy,
    #[default]
    Normal,
    Hard,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum GameRuleValue {
    Bool(bool),
    Int(i32),
}

pub type GameRuleMap = BTreeMap<String, GameRuleValue>;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum WeatherState {
    Clear { duration_ticks: u32 },
    Rain { duration_ticks: u32 },
    Thunder { duration_ticks: u32 },
}

impl WeatherState {
    pub const fn duration_ticks(self) -> u32 {
        match self {
            Self::Clear { duration_ticks }
            | Self::Rain { duration_ticks }
            | Self::Thunder { duration_ticks } => duration_ticks,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawWorldBorder"))]
pub struct WorldBorder {
    center_x: f64,
    center_z: f64,
    size: f64,
    damage_amount: f64,
    damage_buffer: f64,
    warning_distance: i32,
    warning_time: i32,
}

fn validate_finite(name: &str, value: f64) -> SdkResult<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(SdkError::InvalidArgument(format!(
            "world border {name} must be finite, got {value}"
        )))
    }
}

impl WorldBorder {
    pub fn new(
        center_x: f64,
        center_z: f64,
        size: f64,
        damage_amount: f64,
        damage_buffer: f64,
        warning_distance: i32,
        warning_time: i32,
    ) -> SdkResult<Self> {
        validate_finite("center_x", center_x)?;
        validate_finite("center_z", center_z)?;
        validate_finite("size", size)?;
        if size <= 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "world border size must be > 0.0, got {size}"
            )));
        }
        validate_finite("damage_amount", damage_amount)?;
        validate_finite("damage_buffer", damage_buffer)?;
        Ok(Self {
            center_x,
            center_z,
            size,
            damage_amount,
            damage_buffer,
            warning_distance,
            warning_time,
        })
    }

    pub const fn center_x(&self) -> f64 {
        self.center_x
    }

    pub const fn center_z(&self) -> f64 {
        self.center_z
    }

    pub const fn size(&self) -> f64 {
        self.size
    }

    pub const fn damage_amount(&self) -> f64 {
        self.damage_amount
    }

    pub const fn damage_buffer(&self) -> f64 {
        self.damage_buffer
    }

    pub const fn warning_distance(&self) -> i32 {
        self.warning_distance
    }

    pub const fn warning_time(&self) -> i32 {
        self.warning_time
    }

    pub fn is_inside(&self, x: f64, z: f64) -> bool {
        if !x.is_finite() || !z.is_finite() {
            return false;
        }
        let half = self.size / 2.0;
        (x - self.center_x).abs() <= half && (z - self.center_z).abs() <= half
    }
}

impl Default for WorldBorder {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            size: 59_999_968.0,
            damage_amount: 0.2,
            damage_buffer: 5.0,
            warning_distance: 5,
            warning_time: 15,
        }
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawWorldBorder {
    center_x: f64,
    center_z: f64,
    size: f64,
    damage_amount: f64,
    damage_buffer: f64,
    warning_distance: i32,
    warning_time: i32,
}

#[cfg(feature = "serde")]
impl TryFrom<RawWorldBorder> for WorldBorder {
    type Error = SdkError;

    fn try_from(raw: RawWorldBorder) -> Result<Self, Self::Error> {
        Self::new(
            raw.center_x,
            raw.center_z,
            raw.size,
            raw.damage_amount,
            raw.damage_buffer,
            raw.warning_distance,
            raw.warning_time,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_border_valid_and_is_inside() -> SdkResult<()> {
        let border = WorldBorder::new(10.0, -20.0, 100.0, 0.2, 5.0, 5, 15)?;
        assert_eq!(border.center_x(), 10.0);
        assert_eq!(border.center_z(), -20.0);
        assert_eq!(border.size(), 100.0);
        assert_eq!(border.damage_amount(), 0.2);
        assert_eq!(border.damage_buffer(), 5.0);
        assert_eq!(border.warning_distance(), 5);
        assert_eq!(border.warning_time(), 15);

        assert!(border.is_inside(10.0, -20.0));
        assert!(border.is_inside(60.0, 30.0));
        assert!(border.is_inside(-40.0, -70.0));
        assert!(!border.is_inside(60.1, -20.0));
        assert!(!border.is_inside(10.0, -70.1));
        assert!(!border.is_inside(f64::NAN, -20.0));
        assert!(!border.is_inside(10.0, f64::INFINITY));
        Ok(())
    }

    #[test]
    fn world_border_rejects_invalid_values() {
        assert!(WorldBorder::new(0.0, 0.0, 0.0, 0.2, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(0.0, 0.0, -10.0, 0.2, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(f64::NAN, 0.0, 10.0, 0.2, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(0.0, f64::INFINITY, 10.0, 0.2, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(0.0, 0.0, f64::INFINITY, 0.2, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(0.0, 0.0, 10.0, f64::NEG_INFINITY, 5.0, 5, 15).is_err());
        assert!(WorldBorder::new(0.0, 0.0, 10.0, 0.2, f64::NAN, 5, 15).is_err());
    }

    #[test]
    fn weather_and_game_rules_work() {
        let weather = WeatherState::Thunder {
            duration_ticks: 600,
        };
        assert_eq!(weather.duration_ticks(), 600);
        assert_eq!(Environment::default(), Environment::Normal);
        assert_eq!(Difficulty::default(), Difficulty::Normal);

        let mut rules = GameRuleMap::new();
        rules.insert("doDaylightCycle".to_owned(), GameRuleValue::Bool(false));
        rules.insert("randomTickSpeed".to_owned(), GameRuleValue::Int(3));
        assert_eq!(
            rules.get("doDaylightCycle"),
            Some(&GameRuleValue::Bool(false))
        );
        assert_eq!(rules.get("randomTickSpeed"), Some(&GameRuleValue::Int(3)));
    }
}
