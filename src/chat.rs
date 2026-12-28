//! Chat delivery host contract.

use crate::component::Component;
use crate::error::SdkResult;
use crate::identity::PlayerId;

/// Kind of chat-style message delivered to players.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ChatChannel {
    #[default]
    Chat,
    System,
    ActionBar,
    Title,
    Private,
}

impl ChatChannel {
    pub const fn new() -> Self {
        Self::Chat
    }
}

/// One chat delivery request.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ChatDelivery {
    pub channel: ChatChannel,
    pub sender: Option<PlayerId>,
    pub recipients: Vec<PlayerId>,
    pub message: Component,
}

impl ChatDelivery {
    pub fn new(recipients: Vec<PlayerId>, message: Component) -> Self {
        Self {
            channel: ChatChannel::Chat,
            sender: None,
            recipients,
            message,
        }
    }

    pub fn with_channel(mut self, channel: ChatChannel) -> Self {
        self.channel = channel;
        self
    }

    pub fn with_sender(mut self, sender: PlayerId) -> Self {
        self.sender = Some(sender);
        self
    }
}

/// Host surface for delivering chat and system messages with tracking.
pub trait ChatDeliveryHost {
    /// Delivers `delivery` and returns how many recipients accepted it.
    fn deliver_chat(&mut self, delivery: ChatDelivery) -> SdkResult<usize>;

    /// Whether `player` currently accepts chat deliveries.
    fn chat_delivery_enabled(&self, player: PlayerId) -> bool {
        let _ = player;
        true
    }
}
