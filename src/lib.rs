//! Shared core types, traits, text formatting, and service registry for Sunrise plugins.
//!
//! # SemVer policy
//!
//! New enum variants are additive. Public enums and [`SdkError`](crate::error::SdkError) are
//! `#[non_exhaustive]`, so downstream matches must include a wildcard arm; a variant added in a
//! minor release is not a breaking change. Removing or changing an existing variant is a major
//! change.
//!
//! # Configuration and serde
//!
//! [`PluginContext::config`](crate::manager::PluginContext::config) returns a scoped store by
//! value whose relative paths resolve under the plugin's `plugins/<name>/` root (the same root as
//! `data_dir()`), so plugins cannot collide on `config.txt`.
//! [`PluginContext::host_config`](crate::manager::PluginContext::host_config) is the explicit
//! escape hatch for a deliberate host-wide or cross-plugin read.
//!
//! The crate is zero-dependency on purpose, so it ships no typed-config helper: bring your own
//! serde. A real consumer (the CoreProtect plugin) reads the raw text and deserializes a document
//! root, defaulting the section when the file is absent or malformed:
//!
//! ```ignore
//! #[derive(serde::Deserialize)]
//! struct Root {
//!     section: Option<Section>,
//! }
//!
//! let raw = ctx.config().load_raw("config.toml")?.unwrap_or_default();
//! let root = toml::from_str::<Root>(&raw).unwrap_or_default();
//! ```
//!
//! A helper that takes `&dyn ConfigStore` receives the scoped view by reference:
//! `load_or_default_raw(&ctx.config(), ...)`.
//!
//! Writing a parser for this in the SDK would be a scope trap, not a feature.

#![deny(clippy::unwrap_used, clippy::expect_used)]

extern crate self as sunrise_plugin_sdk;

#[cfg(feature = "macros")]
pub use sunrise_plugin_macros::{command, listener, plugin, service};

pub mod actor;
pub mod admin;
pub mod admin_panel;
pub mod advancement;
pub mod attribute;
pub mod batch;
pub mod block_data;
pub mod brigadier;
pub mod capabilities;
pub mod chat;
pub mod chunk_world;
pub mod combat;
pub mod command;
pub mod component;
pub mod component_json;
pub mod config;
pub mod custom_entity;
pub mod data_components;
pub mod display;
pub mod effect;
pub mod enchantment;
pub mod entity;
pub mod entity_ext;
pub mod environment;
pub mod error;
pub mod escrow;
pub mod event;
pub mod events;
pub mod feedback;
pub mod folia;
pub mod geometry;
pub mod hologram;
pub mod identity;
pub mod inventory;
pub mod inventory_tx;
pub mod item;
pub mod item_meta;
pub mod level;
pub mod level_server;
pub mod lifecycle;
pub mod live_host;
pub mod loot;
pub mod manager;
pub mod material;
pub mod nbt;
pub mod network;
pub mod ops;
mod panic;
pub mod pdc;
pub mod permission;
pub mod player;
pub mod plugin;
pub mod potion;
pub mod profile;
pub mod progression;
pub mod provenance;
pub mod recipe;
pub mod scheduler;
pub mod scoreboard;
pub mod server;
pub mod server_metrics;
pub mod smp;
pub mod spatial;
pub mod tags;
pub mod text;
pub mod world;
pub mod world_services;
pub mod world_snapshot;

pub mod prelude {
    pub use crate::actor::{CommandActor, MessageSink, VecMessageSink};
    pub use crate::admin::{BanEntry, BanList, BanType, OperatorList, ServerStatus, Whitelist};
    pub use crate::admin_panel::{
        AdminConsoleHost, EvidenceRef, PanelAction, PanelDescriptor, PanelLink, PanelWidget,
    };
    pub use crate::advancement::{AdvancementHandle, AdvancementHost, AdvancementRequest};
    pub use crate::attribute::{
        Attribute, AttributeInstance, AttributeModifier, AttributeOperation,
    };
    pub use crate::batch::{
        DEFAULT_MAX_ENTRIES, MAX_REGION_AXIS_SPAN, MAX_REGION_VOLUME, ReferenceBatchHost,
    };
    pub use crate::block_data::{Axis, BisectedHalf, BlockEntityData, BlockFace};
    pub use crate::brigadier::{
        ArgumentType, BlockPositionArg, CommandParseError, CoordAxis, EntitySelector,
        EntitySelectorKind, ParsedArg, ParsedArgs,
    };
    pub use crate::capabilities::{
        BatchHandle, BatchHost, BatchOptions, BatchRegion, BatchReport, capabilities,
    };
    pub use crate::chat::{ChatChannel, ChatDelivery, ChatDeliveryHost};
    pub use crate::chunk_world::{
        ChunkTicketId, ChunkWorldConfig, ChunkWorldEngine, ChunkWorldHost,
        DEFAULT_CHUNK_GEN_TICK_BUDGET, DEFAULT_GLOBAL_TICKET_CAP,
        DEFAULT_MAX_LOADED_CHUNKS_PER_WORLD, DEFAULT_MAX_QUEUED_PREGEN_JOBS,
        DEFAULT_MAX_TICKETS_PER_PLUGIN, PregenJobId, PregenRequest, PregenStatus, PregenTickReport,
        WorldCreateOptions,
    };
    pub use crate::combat::{DamageCause, DamageSource};
    pub use crate::command::{
        ArgSpec, CommandContext, CommandDispatcher, CommandHandler, CommandOwner, CommandSpec,
        TabCompleter,
    };
    pub use crate::component::{Component, DecorationState, NamedColor, TextColor};
    pub use crate::component_json::{from_mc_json, to_mc_json};
    pub use crate::config::{
        ConfigFormat, ConfigStore, ConfigValue, FileConfigStore, MemoryConfigStore,
        ScopedConfigStore, load_or_default_raw,
    };
    pub use crate::custom_entity::{
        CustomEntityEngine, CustomEntityHandle, CustomEntityHost, MAX_CUSTOM_ENTITIES_GLOBAL,
        MAX_CUSTOM_ENTITIES_PER_PLUGIN, MAX_NBT_ENTITY_BYTES,
    };
    pub use crate::data_components::{DataComponentMap, ItemRarity};
    pub use crate::display::{
        BossBarHandle, DisplayEngine, DisplayHost, DisplayPacket, PacketBudget, SidebarHandle,
        TICKS_PER_SECOND, TeamSortOrder, TeamSpec,
    };
    pub use crate::effect::{
        EffectEngine, EffectHost, EffectPacket, MAX_EFFECT_PACKETS_PER_SECOND,
        MAX_PENDING_EFFECT_PACKETS,
    };
    pub use crate::enchantment::{EnchantmentHandle, EnchantmentHost, EnchantmentRequest};
    pub use crate::entity::{
        Entity, EntityId, EntityRef, EntityUuid, Equipment, EquipmentHolder, EquipmentSlot,
        EquipmentSlotGroup, LivingEntity, MountEquipmentHolder, MountSlot, SpawnReason,
    };
    pub use crate::entity_ext::Projectile;
    pub use crate::environment::{
        Difficulty, Environment, GameRuleMap, GameRuleValue, WeatherState, WorldBorder,
    };
    pub use crate::error::{ScheduleError, SdkError, SdkResult};
    pub use crate::escrow::{EscrowHost, EscrowState, EscrowTx};
    pub use crate::event::{
        BatchChange, BatchChanges, BatchDiff, BatchEvent, BlockChangeEvent, Cancellable,
        CustomPluginEvent, EventBus, EventOwner, EventPriority, MAX_VETO_EVENTS, MAX_VETO_REPORT,
        SubEvent, SubscriptionId, dispatch_batch, dispatch_event, dispatch_event_observe,
        dispatch_sub_event, dispatch_sub_event_observe,
    };
    pub use crate::events::{
        ActionSource, AsyncChatEvent, AsyncPlayerPreLoginEvent, BlockBreakEvent, BlockPlaceEvent,
        ChatRenderer, ChunkLoadEvent, ChunkPopulateEvent, ChunkUnloadEvent, CraftItemEvent,
        CriticalHitEvent, EntityDamageEvent, EntityDeathEvent, EntityLeaveLevelEvent,
        EntitySpawnEvent, EventResult, ExplosionKnockbackEvent, FurnaceSmeltEvent, InteractAction,
        InventoryClickEvent, InventoryCloseEvent, InventoryDragEvent, InventoryInteractEvent,
        InventoryMoveItemEvent, InventoryOpenEvent, KnockbackEvent, PlayerInteractEvent,
        PlayerJoinEvent, PlayerMoveEvent, PlayerQuitEvent, PlayerVelocityEvent, PrepareAnvilEvent,
        PrepareItemCraftEvent, SignChangeEvent, SweepAttackEvent,
    };
    pub use crate::feedback::{
        BossBar, BossBarColor, BossBarFlag, BossBarStyle, FeedbackSink, MessageDelivery, Particle,
        RecordingMessageDelivery, Sound, SoundCategory, Title,
    };
    pub use crate::geometry::{Aabb, AabbHit};
    pub use crate::hologram::{
        Billboard, BillboardMode, DEFAULT_TEXT_DISPLAY_LINE_WIDTH, HologramEngine, HologramHost,
        HologramPacket, TextDisplayHandle, TextDisplaySnapshot, TextDisplayTransform,
    };
    pub use crate::level::{LevelContext, LevelServerContext, LevelTask, dispatch_level_event};
    #[cfg(feature = "macros")]
    pub use sunrise_plugin_macros::{command, listener, plugin, service};
    // Folia scheduler traits are omitted from prelude to avoid method ambiguity across GlobalRegion/Region/Entity/Async.
    pub use crate::folia::{
        AsyncOnceTask, AsyncRepeatingTask, FoliaHost, FoliaSchedulerHandle, FoliaTaskHandle,
        FoliaTaskId, FoliaTaskTarget, MAX_PENDING_TASKS, OnceTask, PendingFoliaTask, RepeatingTask,
        TaskExecutionState, TestFoliaScheduler,
    };
    pub use crate::identity::{InventoryId, PlayerId, PlayerRef, WorldId};
    pub use crate::inventory::{
        Inventory, InventoryHolder, InventoryKind, InventorySection, InventoryView,
    };
    pub use crate::inventory_tx::{
        InventoryRef, InventorySlot, InventoryTx, InventoryTxEngine, InventoryTxHost, TxError,
    };
    pub use crate::item::{ItemStack, MaterialId};
    pub use crate::item_meta::{
        ArmorTrim, BannerPattern, BookGeneration, FireworkEffect, ItemFlag, ItemMetaData,
    };
    pub use crate::lifecycle::{
        BootstrapContext, LifecycleEventManager, LifecyclePhase, LogEntry, LogLevel,
        PluginBootstrap, PluginLogger, RecordingLogger,
    };
    pub use crate::live_host::{LiveServerBackend, LiveServerHost, PluginRuntime};
    pub use crate::loot::{LootHandle, LootHost, LootRequest};
    pub use crate::manager::{Plugin, PluginContext, PluginManager, PluginState};
    pub use crate::material::{Durability, MaterialEntry, MaterialProperties, MaterialTable};
    pub use crate::nbt::{
        DEBUG_DEPTH, MAX_DEPTH, MAX_STRING_BYTES, NbtCompound, NbtError, NbtValue,
    };
    pub use crate::network::{NetworkEngine, NetworkHost, PlayerTransfer, PluginMessage};
    pub use crate::ops::{
        AuditRecord, AuditSink, DrainPhase, FaultGovernor, FaultKind, LoadPlan, MetricSnapshot,
        PluginHealth, ServiceContract,
    };
    pub use crate::pdc::{NamespacedKey, PdcValue, PersistentDataContainer};
    pub use crate::permission::{
        AllowAll, DenyAll, MapPermissionProvider, PermissionProvider, Tristate,
    };
    pub use crate::player::{MockOfflinePlayer, MockPlayer, OfflinePlayer, Player};
    pub use crate::plugin::{
        ApiVersion, CURRENT_API_VERSION, CommandResult, PluginMeta, ServiceOwner, ServiceRegistry,
        ThreadingMode, owner_generation_ceiling,
    };
    pub use crate::potion::{PotionEffect, PotionEffectType};
    pub use crate::profile::{PlayerProfile, PlayerProfileHost, ProfileProperty};
    pub use crate::progression::{
        AdvancementProgress, StatisticKey, StatisticQualifier, StatisticStore,
    };
    pub use crate::provenance::{ActorProvenance, ActorProvenanceHost};
    pub use crate::recipe::{
        CookingKind, CookingRecipe, Recipe, RecipeChoice, RecipeRegistry, ShapedRecipe,
        ShapelessRecipe, SmithingTransformRecipe, SmithingTrimRecipe, StonecuttingRecipe,
    };
    // `DynScheduler` is intentionally omitted from prelude to avoid E0034 method ambiguity with `Scheduler`.
    pub use crate::scheduler::{
        Scheduler, TaskHandle, TaskId, TaskSchedule, TestScheduler, TickBudget, TickBudgetTelemetry,
    };
    pub use crate::scoreboard::{
        DisplaySlot, Objective, ObjectiveRenderType, Scoreboard, Team, TeamOption, TeamOptionStatus,
    };
    pub use crate::server::{
        CommandHost, DEFAULT_WORLD_ID, MAX_DISPATCH_DEPTH, MockServer, PluginHost, Server,
        ServerContext, TickPhase,
    };
    pub use crate::server_metrics::{
        ChunkCensus, MemoryStats, ServerMetricsHost, ServerTickSample, TickPhaseKind,
        TickPhaseSample, TickStats, WorldCensus, WorldCensusEntry,
    };
    pub use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};
    pub use crate::tags::{MobCategory, RegistryLookup};
    pub use crate::text::{strip_color_codes, translate_alternate_color_codes};
    pub use crate::world::{
        BlockState, ContainerWorld, EntitySnapshot, MAX_RAY_TRACE_DISTANCE, MockWorld, RayTraceHit,
        World, WorldUuid,
    };
    pub use crate::world_services::{
        BoundingBox, CuboidRegion, EconomyProvider, GameMode, PlaceholderResolver,
    };
    pub use crate::world_snapshot::{
        ResetPlan, SnapshotArtifact, SnapshotError, SnapshotFormat, SnapshotJobId, SnapshotOutcome,
        SnapshotOwner, SnapshotRequest, SnapshotResult, WorldLifecycleHost, WorldSnapshotHost,
        WorldSpec,
    };
}
