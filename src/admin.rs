use std::collections::{BTreeMap, BTreeSet};

use crate::component::Component;
use crate::identity::PlayerId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BanType {
    Name,
    Ip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BanEntry {
    pub target: String,
    pub reason: Option<String>,
    pub created_epoch_secs: u64,
    pub expires_epoch_secs: Option<u64>,
    pub source: String,
}

impl BanEntry {
    pub fn is_active(&self, now_epoch_secs: u64) -> bool {
        self.expires_epoch_secs
            .is_none_or(|expires| now_epoch_secs < expires)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BanList {
    pub ban_type: BanType,
    pub entries: BTreeMap<String, BanEntry>,
}

impl BanList {
    pub fn new(ban_type: BanType) -> Self {
        Self {
            ban_type,
            entries: BTreeMap::new(),
        }
    }

    pub fn add_ban(&mut self, entry: BanEntry) -> Option<BanEntry> {
        self.entries.insert(entry.target.clone(), entry)
    }

    pub fn pardon(&mut self, target: &str) -> Option<BanEntry> {
        self.entries.remove(target)
    }

    pub fn get_ban(&self, target: &str) -> Option<&BanEntry> {
        self.entries.get(target)
    }

    pub fn is_banned(&self, target: &str, now_epoch_secs: u64) -> bool {
        self.entries
            .get(target)
            .is_some_and(|entry| entry.is_active(now_epoch_secs))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Whitelist {
    pub enabled: bool,
    pub entries: BTreeSet<PlayerId>,
}

impl Whitelist {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            entries: BTreeSet::new(),
        }
    }

    pub fn add(&mut self, player: PlayerId) -> bool {
        self.entries.insert(player)
    }

    pub fn remove(&mut self, player: PlayerId) -> bool {
        self.entries.remove(&player)
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        self.entries.contains(&player)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OperatorList {
    pub entries: BTreeSet<PlayerId>,
}

impl OperatorList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, player: PlayerId) -> bool {
        self.entries.insert(player)
    }

    pub fn remove(&mut self, player: PlayerId) -> bool {
        self.entries.remove(&player)
    }

    pub fn is_op(&self, player: PlayerId) -> bool {
        self.entries.contains(&player)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ServerStatus {
    pub tps: [f64; 3],
    pub mspt: f64,
    pub max_players: u32,
    pub online_players: u32,
    pub motd: Component,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResourcePackRequest {
    pub id: u128,
    pub url: String,
    pub hash: Option<String>,
    pub required: bool,
    pub prompt: Option<Component>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ban_list_expiration_and_pardon() {
        let mut bans = BanList::new(BanType::Name);
        bans.add_ban(BanEntry {
            target: "Griefer".to_owned(),
            reason: Some("TNT".to_owned()),
            created_epoch_secs: 100,
            expires_epoch_secs: Some(200),
            source: "Console".to_owned(),
        });
        bans.add_ban(BanEntry {
            target: "Cheater".to_owned(),
            reason: None,
            created_epoch_secs: 100,
            expires_epoch_secs: None,
            source: "Admin".to_owned(),
        });

        assert!(bans.is_banned("Griefer", 150));
        assert!(!bans.is_banned("Griefer", 200));
        assert!(bans.is_banned("Cheater", 999_999));
        assert!(!bans.is_banned("Innocent", 150));

        assert!(bans.pardon("Cheater").is_some());
        assert!(!bans.is_banned("Cheater", 150));
    }

    #[test]
    fn whitelist_and_operator_list() {
        let player = PlayerId(7);
        let mut wl = Whitelist::new(true);
        assert!(wl.enabled);
        assert!(!wl.contains(player));
        assert!(wl.add(player));
        assert!(wl.contains(player));
        assert!(wl.remove(player));
        assert!(!wl.contains(player));

        let mut ops = OperatorList::new();
        assert!(!ops.is_op(player));
        assert!(ops.add(player));
        assert!(ops.is_op(player));
        assert!(ops.remove(player));
        assert!(!ops.is_op(player));
    }

    #[test]
    fn server_status_and_resource_pack_request() {
        let status = ServerStatus {
            tps: [20.0, 19.9, 19.8],
            mspt: 12.5,
            max_players: 100,
            online_players: 42,
            motd: Component::text("Sunrise"),
        };
        assert_eq!(status.online_players, 42);
        assert_eq!(status.motd, Component::text("Sunrise"));

        let pack = ResourcePackRequest {
            id: 1,
            url: "https://example.com/pack.zip".to_owned(),
            hash: Some("deadbeef".to_owned()),
            required: true,
            prompt: Some(Component::text("Accept pack")),
        };
        assert!(pack.required);
        assert_eq!(pack.hash.as_deref(), Some("deadbeef"));
    }
}
