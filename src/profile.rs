//! Player profile and skin-property host contract.

use crate::error::SdkResult;
use crate::identity::PlayerId;

/// One signed profile property, such as a texture entry.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

impl ProfileProperty {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            signature: None,
        }
    }

    pub fn with_signature(mut self, signature: impl Into<String>) -> Self {
        self.signature = Some(signature.into());
        self
    }
}

/// A player's game profile.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PlayerProfile {
    pub player: PlayerId,
    pub name: Option<String>,
    pub properties: Vec<ProfileProperty>,
}

impl PlayerProfile {
    pub fn new(player: PlayerId) -> Self {
        Self {
            player,
            name: None,
            properties: Vec::new(),
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn with_property(mut self, property: ProfileProperty) -> Self {
        self.properties.push(property);
        self
    }

    pub fn textures(&self) -> Option<&str> {
        self.properties
            .iter()
            .find(|property| property.name == "textures")
            .map(|property| property.value.as_str())
    }
}

/// Host surface for resolving and updating player profiles.
pub trait PlayerProfileHost {
    fn profile(&self, player: PlayerId) -> Option<PlayerProfile>;

    fn profile_by_name(&self, name: &str) -> Option<PlayerProfile>;

    fn update_profile(&mut self, profile: PlayerProfile) -> SdkResult<()>;
}
