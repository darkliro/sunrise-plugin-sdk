use std::collections::BTreeMap;

use crate::identity::PlayerId;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Tristate {
    True,
    False,
    #[default]
    Undefined,
}

impl Tristate {
    #[must_use]
    pub const fn as_bool(self) -> bool {
        matches!(self, Self::True)
    }

    #[must_use]
    pub const fn as_option(self) -> Option<bool> {
        match self {
            Self::True => Some(true),
            Self::False => Some(false),
            Self::Undefined => None,
        }
    }
}

impl From<bool> for Tristate {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}

impl From<Option<bool>> for Tristate {
    fn from(value: Option<bool>) -> Self {
        match value {
            Some(true) => Self::True,
            Some(false) => Self::False,
            None => Self::Undefined,
        }
    }
}

pub trait PermissionProvider: Send + Sync {
    fn check_permission(&self, player: PlayerId, node: &str) -> Tristate;

    fn has_permission(&self, player: PlayerId, node: &str) -> bool {
        self.check_permission(player, node).as_bool()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AllowAll;

impl PermissionProvider for AllowAll {
    fn check_permission(&self, _player: PlayerId, _node: &str) -> Tristate {
        Tristate::True
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DenyAll;

impl PermissionProvider for DenyAll {
    fn check_permission(&self, _player: PlayerId, _node: &str) -> Tristate {
        Tristate::False
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MapPermissionProvider {
    entries: BTreeMap<(PlayerId, String), Tristate>,
}

impl MapPermissionProvider {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, player: PlayerId, node: impl Into<String>, state: Tristate) {
        self.entries.insert((player, node.into()), state);
    }

    pub fn remove(&mut self, player: PlayerId, node: &str) -> Option<Tristate> {
        self.entries.remove(&(player, node.to_owned()))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn lookup_defined(&self, player: PlayerId, node: &str) -> Option<Tristate> {
        match self.entries.get(&(player, node.to_owned())).copied() {
            Some(Tristate::Undefined) | None => None,
            Some(state) => Some(state),
        }
    }
}

impl PermissionProvider for MapPermissionProvider {
    fn check_permission(&self, player: PlayerId, node: &str) -> Tristate {
        if let Some(state) = self.lookup_defined(player, node) {
            return state;
        }

        let mut current = node;
        while let Some((prefix, _)) = current.rsplit_once('.') {
            let wildcard = format!("{prefix}.*");
            if let Some(state) = self.lookup_defined(player, &wildcard) {
                return state;
            }
            current = prefix;
        }

        if node != "*"
            && let Some(state) = self.lookup_defined(player, "*")
        {
            return state;
        }

        Tristate::Undefined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(byte: u8) -> PlayerId {
        PlayerId::from_bytes([byte; 16])
    }

    #[test]
    fn tristate_conversions_and_default() {
        assert_eq!(Tristate::default(), Tristate::Undefined);
        assert!(Tristate::True.as_bool());
        assert!(!Tristate::False.as_bool());
        assert!(!Tristate::Undefined.as_bool());
        assert_eq!(Tristate::True.as_option(), Some(true));
        assert_eq!(Tristate::False.as_option(), Some(false));
        assert_eq!(Tristate::Undefined.as_option(), None);
        assert_eq!(Tristate::from(true), Tristate::True);
        assert_eq!(Tristate::from(false), Tristate::False);
        assert_eq!(Tristate::from(Some(true)), Tristate::True);
        assert_eq!(Tristate::from(Some(false)), Tristate::False);
        assert_eq!(Tristate::from(None), Tristate::Undefined);
    }

    #[test]
    fn allow_all_and_deny_all() {
        let p = player(1);
        assert_eq!(AllowAll.check_permission(p, "any.node"), Tristate::True);
        assert!(AllowAll.has_permission(p, "any.node"));
        assert_eq!(DenyAll.check_permission(p, "any.node"), Tristate::False);
        assert!(!DenyAll.has_permission(p, "any.node"));
    }

    #[test]
    fn map_provider_exact_and_wildcards() {
        let p1 = player(1);
        let p2 = player(2);
        let mut perms = MapPermissionProvider::new();

        assert_eq!(
            perms.check_permission(p1, "sunrise.fly"),
            Tristate::Undefined
        );
        perms.set(p1, "*", Tristate::True);
        assert_eq!(perms.check_permission(p1, "sunrise.fly"), Tristate::True);
        assert_eq!(
            perms.check_permission(p2, "sunrise.fly"),
            Tristate::Undefined
        );

        perms.set(p1, "sunrise.admin.*", Tristate::False);
        assert_eq!(
            perms.check_permission(p1, "sunrise.admin.ban"),
            Tristate::False
        );
        assert_eq!(perms.check_permission(p1, "sunrise.chat"), Tristate::True);

        perms.set(p1, "sunrise.admin.ban", Tristate::True);
        assert_eq!(
            perms.check_permission(p1, "sunrise.admin.ban"),
            Tristate::True
        );

        perms.set(p1, "sunrise.admin.ban", Tristate::Undefined);
        assert_eq!(
            perms.check_permission(p1, "sunrise.admin.ban"),
            Tristate::False
        );

        assert_eq!(perms.remove(p1, "sunrise.admin.*"), Some(Tristate::False));
        assert_eq!(
            perms.check_permission(p1, "sunrise.admin.ban"),
            Tristate::True
        );

        perms.clear();
        assert_eq!(
            perms.check_permission(p1, "sunrise.fly"),
            Tristate::Undefined
        );
    }

    #[test]
    fn provider_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<AllowAll>();
        assert_send_sync::<DenyAll>();
        assert_send_sync::<MapPermissionProvider>();
    }
}
