//! Concrete Paper 1.21+ event payloads grouped by domain.

pub mod block;
pub mod chunk;
pub mod entity;
pub mod inventory;
pub mod misc;
pub mod player;
pub mod server;
pub mod world;

pub use block::{
    BlockBreakEvent, BlockDispenseEvent, BlockFertilizeEvent, BlockFormEvent,
    BlockPistonExtendEvent, BlockPistonRetractEvent, BlockPlaceEvent, CampfireStartEvent,
    SignChangeEvent,
};
pub use chunk::{ChunkLoadEvent, ChunkPopulateEvent, ChunkUnloadEvent};
pub use entity::{EntityChangeBlockEvent, EntityDamageEvent, EntityDeathEvent, EntitySpawnEvent};
pub use inventory::{
    InventoryClickEvent, InventoryCloseEvent, InventoryDragEvent, InventoryInteractEvent,
    InventoryMoveItemEvent, InventoryOpenEvent,
};
pub use player::{
    AsyncChatEvent, AsyncPlayerPreLoginEvent, ChatRenderer, EventResult, InteractAction,
    PlayerArmorStandManipulateEvent, PlayerBucketEmptyEvent, PlayerBucketFillEvent,
    PlayerInteractEvent, PlayerItemBreakEvent, PlayerJoinEvent, PlayerMoveEvent,
    PlayerPickupArrowEvent, PlayerQuitEvent, PlayerRegisterChannelEvent,
    PlayerTakeLecternBookEvent, PlayerUnregisterChannelEvent, PluginMessageEvent,
};
