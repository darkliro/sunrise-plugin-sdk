use crate::error::SdkResult;
use crate::identity::PlayerId;
use crate::spatial::BlockPos;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "RawBoundingBox"))]
pub struct BoundingBox {
    min: BlockPos,
    max: BlockPos,
}

pub type CuboidRegion = BoundingBox;

impl BoundingBox {
    pub fn new(a: BlockPos, b: BlockPos) -> Self {
        Self {
            min: BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            max: BlockPos::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        }
    }

    pub const fn min(&self) -> BlockPos {
        self.min
    }

    pub const fn max(&self) -> BlockPos {
        self.max
    }

    pub const fn contains(&self, pos: BlockPos) -> bool {
        pos.x >= self.min.x
            && pos.x <= self.max.x
            && pos.y >= self.min.y
            && pos.y <= self.max.y
            && pos.z >= self.min.z
            && pos.z <= self.max.z
    }

    pub const fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    pub const fn volume(&self) -> u128 {
        let dx = (self.max.x as i128 - self.min.x as i128 + 1) as u128;
        let dy = (self.max.y as i128 - self.min.y as i128 + 1) as u128;
        let dz = (self.max.z as i128 - self.min.z as i128 + 1) as u128;
        dx * dy * dz
    }

    pub fn expand(&self, dx: i32, dy: i32, dz: i32) -> Self {
        let min = BlockPos::new(
            self.min.x.saturating_sub(dx),
            self.min.y.saturating_sub(dy),
            self.min.z.saturating_sub(dz),
        );
        let max = BlockPos::new(
            self.max.x.saturating_add(dx),
            self.max.y.saturating_add(dy),
            self.max.z.saturating_add(dz),
        );
        Self::new(min, max)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "survival" | "0" | "s" => Some(Self::Survival),
            "creative" | "1" | "c" => Some(Self::Creative),
            "adventure" | "2" | "a" => Some(Self::Adventure),
            "spectator" | "3" | "sp" => Some(Self::Spectator),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Survival => "survival",
            Self::Creative => "creative",
            Self::Adventure => "adventure",
            Self::Spectator => "spectator",
        }
    }
}

pub trait EconomyProvider: Send + Sync {
    fn currency_name(&self) -> &str;
    fn balance(&self, player: PlayerId) -> f64;
    fn deposit(&self, player: PlayerId, amount: f64) -> SdkResult<f64>;
    fn withdraw(&self, player: PlayerId, amount: f64) -> SdkResult<f64>;
    fn has(&self, player: PlayerId, amount: f64) -> bool;
}

pub trait PlaceholderResolver: Send + Sync {
    fn resolve(&self, player: Option<PlayerId>, input: &str) -> String;
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RawBoundingBox {
    min: BlockPos,
    max: BlockPos,
}

#[cfg(feature = "serde")]
impl From<RawBoundingBox> for BoundingBox {
    fn from(raw: RawBoundingBox) -> Self {
        Self::new(raw.min, raw.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkError;
    use crate::plugin::{ServiceOwner, ServiceRegistry};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    struct MemoryEconomy {
        currency: String,
        balances: Mutex<HashMap<PlayerId, f64>>,
    }

    impl MemoryEconomy {
        fn new(currency: impl Into<String>) -> Self {
            Self {
                currency: currency.into(),
                balances: Mutex::new(HashMap::new()),
            }
        }
    }

    impl EconomyProvider for MemoryEconomy {
        fn currency_name(&self) -> &str {
            &self.currency
        }

        fn balance(&self, player: PlayerId) -> f64 {
            let Ok(guard) = self.balances.lock() else {
                return 0.0;
            };
            guard.get(&player).copied().unwrap_or(0.0)
        }

        fn deposit(&self, player: PlayerId, amount: f64) -> SdkResult<f64> {
            if amount < 0.0 || !amount.is_finite() {
                return Err(SdkError::InvalidArgument(
                    "invalid deposit amount".to_string(),
                ));
            }
            let Ok(mut guard) = self.balances.lock() else {
                return Err(SdkError::InvalidArgument("lock poisoned".to_string()));
            };
            let entry = guard.entry(player).or_insert(0.0);
            *entry += amount;
            Ok(*entry)
        }

        fn withdraw(&self, player: PlayerId, amount: f64) -> SdkResult<f64> {
            if amount < 0.0 || !amount.is_finite() {
                return Err(SdkError::InvalidArgument(
                    "invalid withdraw amount".to_string(),
                ));
            }
            let Ok(mut guard) = self.balances.lock() else {
                return Err(SdkError::InvalidArgument("lock poisoned".to_string()));
            };
            let entry = guard.entry(player).or_insert(0.0);
            if *entry < amount {
                return Err(SdkError::InvalidArgument("insufficient funds".to_string()));
            }
            *entry -= amount;
            Ok(*entry)
        }

        fn has(&self, player: PlayerId, amount: f64) -> bool {
            self.balance(player) >= amount
        }
    }

    struct SimplePlaceholderResolver;

    impl PlaceholderResolver for SimplePlaceholderResolver {
        fn resolve(&self, player: Option<PlayerId>, input: &str) -> String {
            let id_str = match player {
                Some(p) => p.as_u128().to_string(),
                None => "console".to_string(),
            };
            input.replace("%player_id%", &id_str)
        }
    }

    #[test]
    fn bounding_box_normalizes_min_and_max() {
        let bbox = BoundingBox::new(BlockPos::new(10, -5, 3), BlockPos::new(-2, 8, -4));
        assert_eq!(bbox.min(), BlockPos::new(-2, -5, -4));
        assert_eq!(bbox.max(), BlockPos::new(10, 8, 3));

        let alias: CuboidRegion = bbox;
        assert_eq!(alias, bbox);
    }

    #[test]
    fn bounding_box_contains_inclusive() {
        let bbox = BoundingBox::new(BlockPos::new(0, 0, 0), BlockPos::new(5, 10, 15));
        assert!(bbox.contains(BlockPos::new(0, 0, 0)));
        assert!(bbox.contains(BlockPos::new(5, 10, 15)));
        assert!(bbox.contains(BlockPos::new(2, 5, 7)));
        assert!(!bbox.contains(BlockPos::new(-1, 0, 0)));
        assert!(!bbox.contains(BlockPos::new(6, 10, 15)));
        assert!(!bbox.contains(BlockPos::new(2, 11, 7)));
        assert!(!bbox.contains(BlockPos::new(2, 5, -1)));
    }

    #[test]
    fn bounding_box_intersects() {
        let a = BoundingBox::new(BlockPos::new(0, 0, 0), BlockPos::new(5, 5, 5));
        let touching = BoundingBox::new(BlockPos::new(5, 5, 5), BlockPos::new(10, 10, 10));
        let overlapping = BoundingBox::new(BlockPos::new(3, 3, 3), BlockPos::new(8, 8, 8));
        let disjoint = BoundingBox::new(BlockPos::new(6, 0, 0), BlockPos::new(10, 5, 5));

        assert!(a.intersects(&touching));
        assert!(touching.intersects(&a));
        assert!(a.intersects(&overlapping));
        assert!(!a.intersects(&disjoint));
        assert!(!disjoint.intersects(&a));
    }

    #[test]
    fn bounding_box_volume_standard_and_extreme() {
        let single = BoundingBox::new(BlockPos::new(4, 4, 4), BlockPos::new(4, 4, 4));
        assert_eq!(single.volume(), 1);

        let small = BoundingBox::new(BlockPos::new(0, 0, 0), BlockPos::new(2, 3, 4));
        assert_eq!(small.volume(), 3 * 4 * 5);

        let full = BoundingBox::new(
            BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
            BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        );
        let side = (i32::MAX as i128 - i32::MIN as i128 + 1) as u128;
        assert_eq!(full.volume(), side * side * side);
    }

    #[test]
    fn bounding_box_expand_saturating() {
        let bbox = BoundingBox::new(BlockPos::new(0, 0, 0), BlockPos::new(2, 2, 2));
        let expanded = bbox.expand(3, 4, 5);
        assert_eq!(expanded.min(), BlockPos::new(-3, -4, -5));
        assert_eq!(expanded.max(), BlockPos::new(5, 6, 7));

        let extreme = BoundingBox::new(
            BlockPos::new(i32::MIN + 1, 0, i32::MIN),
            BlockPos::new(i32::MAX - 1, 0, i32::MAX),
        );
        let saturated = extreme.expand(10, 0, 10);
        assert_eq!(saturated.min(), BlockPos::new(i32::MIN, 0, i32::MIN));
        assert_eq!(saturated.max(), BlockPos::new(i32::MAX, 0, i32::MAX));
    }

    #[test]
    fn game_mode_parsing_and_as_str() {
        for (input, expected) in [
            ("survival", GameMode::Survival),
            ("SURVIVAL", GameMode::Survival),
            ("0", GameMode::Survival),
            ("s", GameMode::Survival),
            ("S", GameMode::Survival),
            ("creative", GameMode::Creative),
            ("Creative", GameMode::Creative),
            ("1", GameMode::Creative),
            ("c", GameMode::Creative),
            ("adventure", GameMode::Adventure),
            ("2", GameMode::Adventure),
            ("a", GameMode::Adventure),
            ("spectator", GameMode::Spectator),
            ("3", GameMode::Spectator),
            ("sp", GameMode::Spectator),
            ("SP", GameMode::Spectator),
        ] {
            assert_eq!(GameMode::from_name(input), Some(expected));
        }

        assert_eq!(GameMode::from_name("unknown"), None);
        assert_eq!(GameMode::from_name("4"), None);
        assert_eq!(GameMode::from_name(""), None);

        assert_eq!(GameMode::Survival.as_str(), "survival");
        assert_eq!(GameMode::Creative.as_str(), "creative");
        assert_eq!(GameMode::Adventure.as_str(), "adventure");
        assert_eq!(GameMode::Spectator.as_str(), "spectator");
    }

    #[test]
    fn service_registry_economy_provider_lookup() {
        let mut registry = ServiceRegistry::new();
        let provider: Arc<dyn EconomyProvider> = Arc::new(MemoryEconomy::new("coins"));
        assert!(
            registry
                .register(ServiceOwner::new("demo"), Arc::new(provider))
                .is_ok()
        );

        let Ok(fetched) = registry.require::<Arc<dyn EconomyProvider>>() else {
            panic!("EconomyProvider should be registered");
        };
        let player = PlayerId::new(42);
        assert_eq!(fetched.currency_name(), "coins");
        assert_eq!(fetched.balance(player), 0.0);
        assert!(!fetched.has(player, 10.0));

        assert_eq!(fetched.deposit(player, 25.5), Ok(25.5));
        assert!(fetched.has(player, 25.5));
        assert_eq!(fetched.withdraw(player, 10.5), Ok(15.0));
        assert_eq!(fetched.balance(player), 15.0);
        assert!(fetched.withdraw(player, 100.0).is_err());
    }

    #[test]
    fn service_registry_placeholder_resolver_lookup() {
        let mut registry = ServiceRegistry::new();
        let resolver: Arc<dyn PlaceholderResolver> = Arc::new(SimplePlaceholderResolver);
        assert!(
            registry
                .register(ServiceOwner::new("demo"), Arc::new(resolver))
                .is_ok()
        );

        let Ok(fetched) = registry.require::<Arc<dyn PlaceholderResolver>>() else {
            panic!("PlaceholderResolver should be registered");
        };
        assert_eq!(
            fetched.resolve(Some(PlayerId::new(7)), "Hello %player_id%!"),
            "Hello 7!"
        );
        assert_eq!(
            fetched.resolve(None, "Sender: %player_id%"),
            "Sender: console"
        );
    }
}
