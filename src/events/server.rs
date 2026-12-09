use crate::actor::CommandActor;
use crate::component::Component;
use crate::event::Cancellable;
use crate::identity::PlayerId;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ServerLoadType {
    Startup,
    Reload,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ServerLoadEvent {
    pub load_type: ServerLoadType,
}

impl ServerLoadEvent {
    pub fn new(load_type: ServerLoadType) -> Self {
        Self { load_type }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ServerListPingEvent {
    pub address: String,
    pub motd: Component,
    pub max_players: u32,
    pub online_players: u32,
}

impl ServerListPingEvent {
    pub fn new(
        address: impl Into<String>,
        motd: Component,
        max_players: u32,
        online_players: u32,
    ) -> Self {
        Self {
            address: address.into(),
            motd,
            max_players,
            online_players,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ServerCommandEvent {
    pub sender: CommandActor,
    pub command: String,
    cancelled: bool,
}

impl ServerCommandEvent {
    pub fn new(sender: CommandActor, command: impl Into<String>) -> Self {
        Self {
            sender,
            command: command.into(),
            cancelled: false,
        }
    }
}

impl Cancellable for ServerCommandEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TabCompleteEvent {
    pub sender: CommandActor,
    pub buffer: String,
    pub completions: Vec<String>,
    cancelled: bool,
}

impl TabCompleteEvent {
    pub fn new(sender: CommandActor, buffer: impl Into<String>, completions: Vec<String>) -> Self {
        Self {
            sender,
            buffer: buffer.into(),
            completions,
            cancelled: false,
        }
    }
}

impl Cancellable for TabCompleteEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PluginEnableEvent {
    pub plugin_name: String,
}

impl PluginEnableEvent {
    pub fn new(plugin_name: impl Into<String>) -> Self {
        Self {
            plugin_name: plugin_name.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PluginDisableEvent {
    pub plugin_name: String,
}

impl PluginDisableEvent {
    pub fn new(plugin_name: impl Into<String>) -> Self {
        Self {
            plugin_name: plugin_name.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BroadcastMessageEvent {
    pub message: Component,
    pub recipients: Vec<PlayerId>,
    cancelled: bool,
}

impl BroadcastMessageEvent {
    pub fn new(message: Component, recipients: Vec<PlayerId>) -> Self {
        Self {
            message,
            recipients,
            cancelled: false,
        }
    }
}

impl Cancellable for BroadcastMessageEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventPriority, dispatch_event};
    use crate::live_host::LiveServerHost;

    #[test]
    fn server_lifecycle_and_ping_events() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe(
            "s",
            EventPriority::Normal,
            |e: &mut ServerListPingEvent, _| {
                e.motd = Component::text("Welcome to Sunrise");
                e.max_players = 200;
            },
        );

        let load = ServerLoadEvent::new(ServerLoadType::Startup);
        assert_eq!(load.load_type, ServerLoadType::Startup);

        let enable = PluginEnableEvent::new("essentials");
        assert_eq!(enable.plugin_name, "essentials");

        let disable = PluginDisableEvent::new("essentials");
        assert_eq!(disable.plugin_name, "essentials");

        let mut ping = ServerListPingEvent::new("127.0.0.1", Component::text("Default"), 100, 12);
        let _ = dispatch_event(&mut host, &mut ping);
        assert_eq!(ping.motd, Component::text("Welcome to Sunrise"));
        assert_eq!(ping.max_players, 200);
        assert_eq!(ping.online_players, 12);
    }

    #[test]
    fn cancellable_server_events_and_tab_complete_mutation() {
        let mut host = LiveServerHost::new();
        host.event_bus_mut().subscribe_cancellable(
            "s",
            EventPriority::Normal,
            false,
            |e: &mut ServerCommandEvent, _| {
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "s",
            EventPriority::Normal,
            false,
            |e: &mut TabCompleteEvent, _| {
                e.completions.push("reload".to_string());
                e.set_cancelled(true);
            },
        );
        host.event_bus_mut().subscribe_cancellable(
            "s",
            EventPriority::Normal,
            false,
            |e: &mut BroadcastMessageEvent, _| {
                e.set_cancelled(true);
            },
        );

        let mut cmd = ServerCommandEvent::new(CommandActor::Console, "stop");
        let _ = dispatch_event(&mut host, &mut cmd);
        assert!(cmd.is_cancelled());

        let mut tab =
            TabCompleteEvent::new(CommandActor::Console, "/sun ", vec!["status".to_string()]);
        let _ = dispatch_event(&mut host, &mut tab);
        assert_eq!(tab.completions, vec!["status", "reload"]);
        assert!(tab.is_cancelled());

        let mut broadcast =
            BroadcastMessageEvent::new(Component::text("Alert"), vec![PlayerId(1), PlayerId(2)]);
        let _ = dispatch_event(&mut host, &mut broadcast);
        assert!(broadcast.is_cancelled());
    }
}
