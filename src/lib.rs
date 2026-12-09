#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod actor;
pub mod admin;
pub mod attribute;
pub mod block_data;
pub mod brigadier;
pub mod combat;
pub mod command;
pub mod component;
pub mod component_json;
pub mod config;
pub mod entity;
pub mod environment;
pub mod error;
pub mod event;
pub mod events;
pub mod feedback;
pub mod folia;
pub mod identity;
pub mod inventory;
pub mod item;
pub mod item_meta;
pub mod lifecycle;
pub mod live_host;
pub mod manager;
pub mod pdc;
pub mod permission;
pub mod player;
pub mod plugin;
pub mod potion;
pub mod progression;
pub mod recipe;
pub mod scheduler;
pub mod scoreboard;
pub mod server;
pub mod spatial;
pub mod text;
pub mod world;
pub mod world_services;

pub mod prelude {
    pub use crate::actor::{CommandActor, MessageSink};
    pub use crate::command::{
        ArgSpec, CommandContext, CommandDispatcher, CommandHandler, CommandSpec,
    };
    pub use crate::component::{Component, DecorationState, NamedColor, TextColor};
    pub use crate::config::{
        ConfigFormat, ConfigStore, FileConfigStore, MemoryConfigStore, load_or_default_raw,
    };
    pub use crate::error::{SdkError, SdkResult};
    pub use crate::event::{Cancellable, EventBus, EventPriority};
    pub use crate::feedback::{
        BossBar, BossBarColor, BossBarStyle, FeedbackSink, Particle, Sound, SoundCategory, Title,
    };
    pub use crate::identity::{PlayerId, PlayerRef, WorldId};
    pub use crate::inventory::{Inventory, InventoryKind};
    pub use crate::item::{ItemStack, MaterialId};
    pub use crate::manager::{Plugin, PluginManager, PluginState};
    pub use crate::pdc::{NamespacedKey, PdcValue, PersistentDataContainer};
    pub use crate::permission::{
        AllowAll, DenyAll, MapPermissionProvider, PermissionProvider, Tristate,
    };
    pub use crate::player::{MockPlayer, Player};
    pub use crate::plugin::{CommandResult, PluginMeta, ServiceRegistry};
    pub use crate::scheduler::{Scheduler, TaskHandle, TaskId, TaskSchedule, TestScheduler};
    // `DynScheduler` is intentionally omitted from prelude to avoid E0034 method ambiguity with `Scheduler`.
    pub use crate::server::{MockServer, Server};
    pub use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};
    pub use crate::text::{strip_color_codes, translate_alternate_color_codes};
    pub use crate::world::{BlockState, EntitySnapshot, MockWorld, World};
    pub use crate::world_services::{
        BoundingBox, CuboidRegion, EconomyProvider, GameMode, PlaceholderResolver,
    };
}
