//! Concrete Paper 1.21+ event payloads grouped by domain.

pub mod block;
pub mod entity;
pub mod inventory;
pub mod misc;
pub mod player;
pub mod server;
pub mod world;

pub use block::{
    BlockBreakEvent, BlockDispenseEvent, BlockPistonExtendEvent, BlockPistonRetractEvent,
    BlockPlaceEvent,
};
pub use entity::{EntityChangeBlockEvent, EntityDamageEvent, EntityDeathEvent, EntitySpawnEvent};
pub use inventory::{InventoryClickEvent, InventoryCloseEvent, InventoryOpenEvent};
pub use player::{
    AsyncChatEvent, AsyncPlayerPreLoginEvent, ChatRenderer, EventResult,
    PlayerArmorStandManipulateEvent, PlayerBucketEmptyEvent, PlayerBucketFillEvent,
    PlayerJoinEvent, PlayerMoveEvent, PlayerQuitEvent,
};
