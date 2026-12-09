//! Concrete Paper 1.21+ event payloads grouped by domain.

pub mod block;
pub mod entity;
pub mod inventory;
pub mod misc;
pub mod player;
pub mod server;
pub mod world;

pub use block::{BlockBreakEvent, BlockPlaceEvent};
pub use entity::{EntityDamageEvent, EntityDeathEvent, EntitySpawnEvent};
pub use inventory::{InventoryClickEvent, InventoryCloseEvent, InventoryOpenEvent};
pub use player::{
    AsyncChatEvent, AsyncPlayerPreLoginEvent, PlayerJoinEvent, PlayerMoveEvent, PlayerQuitEvent,
};
