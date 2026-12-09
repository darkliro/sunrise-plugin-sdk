#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod actor;
pub mod command;
pub mod component;
pub mod config;
pub mod error;
pub mod event;
pub mod feedback;
pub mod identity;
pub mod inventory;
pub mod item;
pub mod manager;
pub mod pdc;
pub mod permission;
pub mod player;
pub mod plugin;
pub mod scheduler;
pub mod server;
pub mod spatial;
pub mod text;
pub mod world;
pub mod world_services;

pub mod prelude {
    pub use crate::actor::{CommandActor, MessageSink};
    pub use crate::component::{Component, DecorationState, NamedColor, TextColor};
    pub use crate::error::{SdkError, SdkResult};
    pub use crate::event::{Cancellable, EventBus, EventPriority};
    pub use crate::feedback::{
        BossBar, BossBarColor, BossBarStyle, FeedbackSink, Particle, Sound, SoundCategory, Title,
    };
    pub use crate::identity::{PlayerId, PlayerRef, WorldId};
    pub use crate::inventory::{Inventory, InventoryKind};
    pub use crate::item::{ItemStack, MaterialId};
    pub use crate::pdc::{NamespacedKey, PdcValue, PersistentDataContainer};
    pub use crate::permission::{
        AllowAll, DenyAll, MapPermissionProvider, PermissionProvider, Tristate,
    };
    pub use crate::plugin::{CommandResult, PluginMeta, ServiceRegistry};
    pub use crate::scheduler::{Scheduler, TaskHandle, TaskId, TaskSchedule, TestScheduler};
    pub use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};
    pub use crate::text::{strip_color_codes, translate_alternate_color_codes};
    pub use crate::world_services::{
        BoundingBox, CuboidRegion, EconomyProvider, GameMode, PlaceholderResolver,
    };
}
