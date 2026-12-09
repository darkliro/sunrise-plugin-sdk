#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod actor;
pub mod component;
pub mod error;
pub mod event;
pub mod feedback;
pub mod identity;
pub mod inventory;
pub mod item;
pub mod pdc;
pub mod permission;
pub mod plugin;
pub mod scheduler;
pub mod spatial;
pub mod text;
pub mod world_services;

pub mod prelude {
    pub use crate::actor::{CommandActor, MessageSink};
    pub use crate::error::{SdkError, SdkResult};
    pub use crate::identity::{PlayerId, PlayerRef, WorldId};
    pub use crate::permission::{
        AllowAll, DenyAll, MapPermissionProvider, PermissionProvider, Tristate,
    };
    pub use crate::plugin::{CommandResult, PluginMeta, ServiceRegistry};
    pub use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};
    pub use crate::text::{strip_color_codes, translate_alternate_color_codes};
}
