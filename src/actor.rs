use crate::error::{SdkError, SdkResult};
use crate::identity::{PlayerId, PlayerRef};
use crate::permission::PermissionProvider;
use crate::spatial::Location;

pub trait MessageSink {
    fn send_message(&mut self, message: &str);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VecMessageSink(pub Vec<String>);

impl VecMessageSink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn messages(&self) -> &[String] {
        &self.0
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl MessageSink for VecMessageSink {
    fn send_message(&mut self, message: &str) {
        self.0.push(message.to_owned());
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CommandActor {
    Console,
    Player {
        player: PlayerRef,
        location: Option<Location>,
    },
}

impl CommandActor {
    #[must_use]
    pub const fn console() -> Self {
        Self::Console
    }

    #[must_use]
    pub fn player(player: PlayerRef, location: Option<Location>) -> Self {
        Self::Player { player, location }
    }

    #[must_use]
    pub const fn is_console(&self) -> bool {
        matches!(self, Self::Console)
    }

    #[must_use]
    pub fn player_ref(&self) -> Option<&PlayerRef> {
        match self {
            Self::Console => None,
            Self::Player { player, .. } => Some(player),
        }
    }

    #[must_use]
    pub fn player_id(&self) -> Option<PlayerId> {
        self.player_ref().map(|p| p.id)
    }

    #[must_use]
    pub fn location(&self) -> Option<&Location> {
        match self {
            Self::Console => None,
            Self::Player { location, .. } => location.as_ref(),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Console => "CONSOLE",
            Self::Player { player, .. } => player.name.as_str(),
        }
    }

    #[must_use]
    pub fn has_permission(&self, perms: &dyn PermissionProvider, node: &str) -> bool {
        match self {
            Self::Console => true,
            Self::Player { player, .. } => perms.has_permission(player.id, node),
        }
    }

    pub fn require_permission(&self, perms: &dyn PermissionProvider, node: &str) -> SdkResult<()> {
        if self.has_permission(perms, node) {
            Ok(())
        } else {
            Err(SdkError::PermissionDenied {
                node: node.to_owned(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::{AllowAll, DenyAll, MapPermissionProvider, Tristate};

    #[test]
    fn vec_message_sink_collects_and_clears() {
        let mut sink = VecMessageSink::new();
        sink.send_message("hello");
        sink.send_message("world");
        assert_eq!(sink.messages(), &["hello", "world"]);
        sink.clear();
        assert!(sink.messages().is_empty());
    }

    #[test]
    fn console_actor_always_has_permission() {
        let console = CommandActor::console();
        assert!(console.is_console());
        assert_eq!(console.name(), "CONSOLE");
        assert!(console.player_id().is_none());
        assert!(console.has_permission(&DenyAll, "sunrise.admin"));
        assert!(
            console
                .require_permission(&DenyAll, "sunrise.admin")
                .is_ok()
        );
    }

    #[test]
    fn player_actor_checks_permissions() {
        let id = PlayerId::from_bytes([7; 16]);
        let actor = CommandActor::player(PlayerRef::new(id, "Steve"), None);
        assert!(!actor.is_console());
        assert_eq!(actor.name(), "Steve");
        assert_eq!(actor.player_id(), Some(id));
        assert!(actor.has_permission(&AllowAll, "sunrise.fly"));
        assert_eq!(
            actor.require_permission(&DenyAll, "sunrise.fly"),
            Err(SdkError::PermissionDenied {
                node: "sunrise.fly".to_owned()
            })
        );

        let mut map = MapPermissionProvider::new();
        map.set(id, "sunrise.fly", Tristate::True);
        assert!(actor.require_permission(&map, "sunrise.fly").is_ok());
    }
}
