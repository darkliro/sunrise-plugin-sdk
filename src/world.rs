use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::block_data::BlockFace;
use crate::component::Component;
use crate::entity::{Entity, EntityId, EntityRef, EntityUuid, LivingEntity};
use crate::environment::{
    Difficulty, Environment, GameRuleMap, GameRuleValue, WeatherState, WorldBorder,
};
use crate::error::{SdkError, SdkResult};
use crate::geometry::Aabb;
use crate::identity::{PlayerId, WorldId};
use crate::inventory::Inventory;
use crate::item::{ItemStack, MaterialId};
use crate::pdc::{NamespacedKey, PersistentDataContainer};
use crate::spatial::{BlockPos, ChunkPos, Location, Vec3};
use crate::world_services::BoundingBox;

/// Hosts clamp every ray to this distance, matching Bukkit's documented 512-block
/// ceiling. A longer `max_distance` is accepted and clamped, never sampled past
/// the cap.
pub const MAX_RAY_TRACE_DISTANCE: f64 = 512.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct WorldUuid(pub u128);

impl WorldUuid {
    pub const fn new(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(u128::from_be_bytes(bytes))
    }

    pub const fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    pub fn parse_str(input: &str) -> SdkResult<Self> {
        PlayerId::parse_str(input).map(|id| Self(id.as_u128()))
    }

    /// Deterministic UUID for hosts that do not persist an assigned one.
    pub fn for_world_id(id: &WorldId) -> Self {
        let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        for byte in id.key().bytes() {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self(hash)
    }
}

impl fmt::Display for WorldUuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        PlayerId::new(self.0).fmt(f)
    }
}

impl std::str::FromStr for WorldUuid {
    type Err = SdkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_str(s)
    }
}

impl From<u128> for WorldUuid {
    fn from(raw: u128) -> Self {
        Self(raw)
    }
}

impl From<WorldUuid> for u128 {
    fn from(id: WorldUuid) -> Self {
        id.0
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for WorldUuid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for WorldUuid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_str(&raw).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockState {
    pub material: MaterialId,
    pub properties: BTreeMap<String, String>,
}

impl BlockState {
    pub fn new(material: MaterialId) -> Self {
        Self {
            material,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    pub fn air() -> Self {
        match MaterialId::minecraft("air") {
            Ok(material) => Self::new(material),
            Err(_) => unreachable!("minecraft:air is always a valid material id"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntitySnapshot {
    pub id: u64,
    pub kind: NamespacedKey,
    pub location: Location,
}

impl EntitySnapshot {
    pub fn new(id: u64, kind: NamespacedKey, location: Location) -> Self {
        Self { id, kind, location }
    }
}

#[derive(Clone, Debug)]
struct MockEntity {
    id: EntityId,
    uuid: EntityUuid,
    kind: NamespacedKey,
    location: Location,
    velocity: Vec3,
    dead: bool,
    health: f64,
    max_health: f64,
    ai_enabled: bool,
    pdc: PersistentDataContainer,
    custom_name: Option<Component>,
    custom_name_visible: bool,
    glowing: bool,
    invulnerable: bool,
    silent: bool,
    gravity: bool,
    persistent: bool,
    persistent_data: Option<Vec<u8>>,
    player: Option<PlayerId>,
}

impl MockEntity {
    fn from_snapshot(snapshot: EntitySnapshot) -> Self {
        Self {
            id: EntityId::new(snapshot.id),
            uuid: EntityUuid::new(u128::from(snapshot.id)),
            kind: snapshot.kind,
            location: snapshot.location,
            velocity: Vec3::default(),
            dead: false,
            health: 20.0,
            max_health: 20.0,
            ai_enabled: true,
            pdc: PersistentDataContainer::new(),
            custom_name: None,
            custom_name_visible: true,
            glowing: false,
            invulnerable: false,
            silent: false,
            gravity: true,
            persistent: true,
            persistent_data: None,
            player: None,
        }
    }

    fn snapshot(&self) -> EntitySnapshot {
        EntitySnapshot::new(self.id.as_u64(), self.kind.clone(), self.location.clone())
    }
}

impl Entity for MockEntity {
    fn entity_id(&self) -> EntityId {
        self.id
    }

    fn entity_uuid(&self) -> EntityUuid {
        self.uuid
    }

    fn kind(&self) -> &NamespacedKey {
        &self.kind
    }

    fn location(&self) -> Location {
        self.location.clone()
    }

    fn velocity(&self) -> Vec3 {
        self.velocity
    }

    fn set_velocity(&mut self, velocity: Vec3) -> SdkResult<()> {
        self.velocity = velocity;
        Ok(())
    }

    fn teleport(&mut self, dest: Location) -> SdkResult<()> {
        self.location = dest;
        Ok(())
    }

    fn is_dead(&self) -> bool {
        self.dead
    }

    fn remove(&mut self) {
        self.dead = true;
    }

    fn is_on_ground(&self) -> bool {
        true
    }

    fn fire_ticks(&self) -> i32 {
        0
    }

    fn freeze_ticks(&self) -> i32 {
        0
    }

    fn custom_name(&self) -> Option<&Component> {
        self.custom_name.as_ref()
    }

    fn pdc(&self) -> &PersistentDataContainer {
        &self.pdc
    }

    fn pdc_mut(&mut self) -> &mut PersistentDataContainer {
        &mut self.pdc
    }

    fn persistent_data(&self) -> Option<&[u8]> {
        self.persistent_data.as_deref()
    }

    fn set_persistent_data(&mut self, data: Option<Vec<u8>>) -> bool {
        self.persistent_data = data;
        true
    }

    fn is_glowing(&self) -> bool {
        self.glowing
    }

    fn set_glowing(&mut self, glowing: bool) {
        self.glowing = glowing;
    }

    fn is_invulnerable(&self) -> bool {
        self.invulnerable
    }

    fn set_invulnerable(&mut self, invulnerable: bool) {
        self.invulnerable = invulnerable;
    }

    fn is_silent(&self) -> bool {
        self.silent
    }

    fn set_silent(&mut self, silent: bool) {
        self.silent = silent;
    }

    fn has_gravity(&self) -> bool {
        self.gravity
    }

    fn set_gravity(&mut self, gravity: bool) {
        self.gravity = gravity;
    }

    fn is_custom_name_visible(&self) -> bool {
        self.custom_name_visible
    }

    fn set_custom_name_visible(&mut self, visible: bool) {
        self.custom_name_visible = visible;
    }

    fn is_persistent(&self) -> bool {
        self.persistent
    }

    fn set_persistent(&mut self, persistent: bool) {
        self.persistent = persistent;
    }
}

impl LivingEntity for MockEntity {
    fn health(&self) -> f64 {
        self.health
    }

    fn max_health(&self) -> f64 {
        self.max_health
    }

    fn damage(&mut self, amount: f64) -> SdkResult<()> {
        if !amount.is_finite() || amount < 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "invalid damage amount: {amount}"
            )));
        }
        self.health = (self.health - amount).max(0.0);
        if self.health == 0.0 {
            self.dead = true;
        }
        Ok(())
    }

    fn ai_enabled(&self) -> bool {
        self.ai_enabled
    }

    fn set_ai_enabled(&mut self, enabled: bool) {
        self.ai_enabled = enabled;
    }
}

/// A ray trace hit: a block, an entity, or both.
///
/// `block` is `Some` only when the hit surface is a block; `entity` is `Some`
/// only when it is an entity. At most one is `Some` in a single hit, because a
/// trace returns the nearest surface. `face` is the face the ray entered
/// through, and `hit_location` is the exact point along the ray.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct RayTraceHit {
    pub block_pos: BlockPos,
    pub hit_location: Location,
    pub face: BlockFace,
    pub block: Option<BlockState>,
    pub entity: Option<EntityId>,
}

impl RayTraceHit {
    /// A block-surface hit.
    pub fn block(
        block_pos: BlockPos,
        hit_location: Location,
        face: BlockFace,
        block: BlockState,
    ) -> Self {
        Self {
            block_pos,
            hit_location,
            face,
            block: Some(block),
            entity: None,
        }
    }

    /// An entity-surface hit.
    pub fn entity(
        entity: EntityId,
        block_pos: BlockPos,
        hit_location: Location,
        face: BlockFace,
    ) -> Self {
        Self {
            block_pos,
            hit_location,
            face,
            block: None,
            entity: Some(entity),
        }
    }
}

/// A world view. Entity ids spawned through any world are unique across every world on the
/// same server, so ids can be used as server-wide keys.
///
/// A standalone [`MockWorld`] allocates its own ids, so attaching it to a server renumbers the
/// entities it already holds. Attach worlds before spawning if you need ids that stay stable.
///
/// # Structural limit: scoped callbacks are `&mut dyn FnMut`
///
/// Every scoped method here takes `&mut dyn FnMut(..)`, so a closure cannot move an owned value
/// out of its captures (`E0507`) even though the host calls it once. Use `Option::take` or clone.
/// `FnMut` keeps the trait object-safe; changing to `FnOnce` would remove `dyn World`. See
/// `docs/STRUCTURAL_LIMITS.md`.
///
/// v3.2.0 migration: replace `entity`/`entity_mut`/`living_entity_mut` with
/// [`World::with_entity`]/[`World::with_living_entity`], and `block_entity`/`block_entity_mut`
/// with [`World::with_block_entity`].
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let mut world = MockWorld::new(WorldId::new("overworld").unwrap());
/// let _ = world.entity(EntityId::new(1));
/// let _ = world.entity_mut(EntityId::new(1));
/// let _ = world.living_entity_mut(EntityId::new(1));
/// let _ = world.block_entity(BlockPos::new(0, 64, 0));
/// ```
pub trait World {
    fn id(&self) -> &WorldId;
    fn uuid(&self) -> WorldUuid {
        WorldUuid::for_world_id(self.id())
    }
    fn get_block(&self, pos: BlockPos) -> BlockState;
    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()>;
    fn highest_block_y(&self, x: i32, z: i32) -> i32;
    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool;
    fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<EntitySnapshot>;

    fn environment(&self) -> Environment;
    fn difficulty(&self) -> Difficulty;
    fn set_difficulty(&mut self, difficulty: Difficulty);
    fn time(&self) -> i64;
    fn set_time(&mut self, ticks: i64);
    fn full_time(&self) -> i64;
    fn weather(&self) -> WeatherState;
    fn set_weather(&mut self, weather: WeatherState);
    fn game_rule(&self, name: &str) -> Option<GameRuleValue>;
    fn set_game_rule(&mut self, name: &str, value: GameRuleValue) -> SdkResult<()>;
    fn world_border(&self) -> &WorldBorder;
    fn set_world_border(&mut self, border: WorldBorder);

    fn spawn_entity(&mut self, kind: NamespacedKey, location: Location) -> SdkResult<EntityId>;

    /// Spawns an entity and attaches opaque persistent data (decoded by the host's adapter).
    ///
    /// `None` delegates to [`World::spawn_entity`]. `Some(data)` needs host entity persistence:
    /// the default returns [`SdkError::Unsupported`] and spawns nothing instead of silently
    /// dropping the payload, so hosts without persistence fail honestly. Override this to store
    /// the data.
    fn spawn_entity_with_data(
        &mut self,
        kind: &str,
        location: Location,
        data: Option<Vec<u8>>,
    ) -> SdkResult<EntityId> {
        if data.is_some() {
            return Err(SdkError::Unsupported(
                "entity data not supported by this host".to_owned(),
            ));
        }
        let kind = NamespacedKey::parse(kind)?;
        self.spawn_entity(kind, location)
    }

    fn drop_item(&mut self, location: Location, item: ItemStack) -> SdkResult<EntityId>;
    fn create_explosion(
        &mut self,
        location: Location,
        power: f32,
        set_fire: bool,
        break_blocks: bool,
    ) -> SdkResult<()>;
    fn strike_lightning(&mut self, location: Location, effect_only: bool) -> SdkResult<EntityId>;
    fn biome(&self, pos: BlockPos) -> NamespacedKey;
    /// Traces a ray against blocks **and** entities.
    ///
    /// Returns the nearest surface. `face` is the entered face and
    /// `hit_location` the exact point. `direction` need not be normalized; a
    /// zero, NaN or infinite direction returns `None`. `max_distance` is clamped
    /// to [`MAX_RAY_TRACE_DISTANCE`].
    ///
    /// This is the honest replacement for a blocks-only trace: a host that
    /// cannot see entities must not silently return the block behind them, so
    /// `ray_trace` is required and [`World::ray_trace_blocks`] stays available
    /// when a caller really wants to ignore entities.
    fn ray_trace(&self, start: Location, direction: Vec3, max_distance: f64)
    -> Option<RayTraceHit>;

    /// Traces a ray against blocks only. Entities never appear in the result.
    fn ray_trace_blocks(
        &self,
        start: Location,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<RayTraceHit>;
    /// Runs `f` with the block entity's persistent data at `pos`, returning `false` without
    /// calling `f` when no block entity is stored there.
    ///
    /// Scoped because a live adapter cannot return a borrowed container from `&self`; writes go
    /// straight to the live block entity.
    fn with_block_entity(
        &mut self,
        pos: BlockPos,
        f: &mut dyn FnMut(&mut PersistentDataContainer),
    ) -> bool;

    /// Runs `f` with the live entity `id`, returning `false` without calling `f` if this world
    /// holds no such entity.
    ///
    /// Non-reentrant: inside `f` no other entity is reachable. `f` receives only the entity view,
    /// so it cannot call `with_entity` again.
    /// Authoritative: adapters keep no cached entity state, writes go straight to the live entity.
    fn with_entity(&mut self, id: EntityId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool;

    /// Runs `f` with the live entity for `player`, returning `false` without
    /// calling `f` when that player has no entity in this world.
    ///
    /// A player's stable id is a 128-bit uuid, so it is not the host's 64-bit
    /// runtime [`EntityId`]; the adapter resolves it at this boundary. Required,
    /// not defaulted to `false`, so a host that cannot address players as
    /// entities is visible instead of silently treating the player as absent.
    fn with_player_entity(&mut self, player: PlayerId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool;

    /// Runs `f` with the entity named by [`EntityRef`].
    ///
    /// Runtime ids take [`World::with_entity`]; players take
    /// [`World::with_player_entity`], so no player id is truncated into a
    /// runtime id.
    fn with_entity_ref(&mut self, target: EntityRef, f: &mut dyn FnMut(&mut dyn Entity)) -> bool {
        match target {
            EntityRef::Entity(id) => self.with_entity(id, f),
            EntityRef::Player(player) => self.with_player_entity(player, f),
        }
    }

    /// Same contract as [`World::with_entity`], narrowed to a living entity.
    fn with_living_entity(
        &mut self,
        id: EntityId,
        f: &mut dyn FnMut(&mut dyn LivingEntity),
    ) -> bool;

    fn remove_entity(&mut self, id: EntityId) -> bool;
}

/// Host capability for worlds that expose live container inventories.
///
/// Separate from [`World`] because container access is optional: a host that cannot expose a
/// live container inventory simply does not implement this trait, so callers can encode the
/// requirement in a bound. This is the only way to reach a container through a world; there is no
/// `World` fallback method.
pub trait ContainerWorld {
    /// Runs `f` with the container inventory stored at `pos`, returning `false` without calling
    /// `f` when no container inventory exists there.
    ///
    /// Scoped for the same reason as [`World::with_block_entity`]: writes go straight to the live
    /// container.
    fn with_container(&mut self, pos: BlockPos, f: &mut dyn FnMut(&mut Inventory)) -> bool;
}

#[derive(Clone, Debug)]
pub struct MockWorld {
    id: WorldId,
    uuid: WorldUuid,
    blocks: BTreeMap<(i32, i32, i32), BlockState>,
    /// Highest non-air `y` per column, maintained by `set_block`.
    heights: BTreeMap<(i32, i32), i32>,
    loaded_chunks: BTreeSet<(i32, i32)>,
    entities: Vec<MockEntity>,
    entity_ids: Arc<AtomicU64>,
    environment: Environment,
    difficulty: Difficulty,
    time: i64,
    full_time: i64,
    weather: WeatherState,
    game_rules: GameRuleMap,
    world_border: WorldBorder,
    biomes: BTreeMap<(i32, i32, i32), NamespacedKey>,
    block_entities: BTreeMap<(i32, i32, i32), PersistentDataContainer>,
    containers: BTreeMap<(i32, i32, i32), Inventory>,
    dropped_items: BTreeMap<u64, ItemStack>,
    retired_entities: Option<Arc<Mutex<BTreeSet<EntityId>>>>,
}

impl MockWorld {
    pub fn new(id: WorldId) -> Self {
        let uuid = WorldUuid::for_world_id(&id);
        Self {
            id,
            uuid,
            blocks: BTreeMap::new(),
            heights: BTreeMap::new(),
            loaded_chunks: BTreeSet::new(),
            entities: Vec::new(),
            entity_ids: Arc::new(AtomicU64::new(1)),
            environment: Environment::default(),
            difficulty: Difficulty::default(),
            time: 0,
            full_time: 0,
            weather: WeatherState::Clear { duration_ticks: 0 },
            game_rules: GameRuleMap::new(),
            world_border: WorldBorder::default(),
            biomes: BTreeMap::new(),
            block_entities: BTreeMap::new(),
            containers: BTreeMap::new(),
            dropped_items: BTreeMap::new(),
            retired_entities: None,
        }
    }

    pub(crate) fn share_retired_entities(
        &mut self,
        retired_entities: Arc<Mutex<BTreeSet<EntityId>>>,
    ) {
        self.retired_entities = Some(retired_entities);
    }

    /// Shares one entity-id allocator with the server's other worlds so ids never collide.
    pub(crate) fn share_entity_ids(&mut self, entity_ids: Arc<AtomicU64>) {
        self.entity_ids = entity_ids;
    }

    /// Gives every existing entity a fresh id from the shared allocator, keeping uuids and
    /// dropped-item keys in step; the server calls this when attaching a standalone world.
    pub(crate) fn renumber_entities(&mut self) {
        for index in 0..self.entities.len() {
            let id = self.allocate_entity_id();
            let entity = &mut self.entities[index];
            let previous = entity.id;
            entity.id = id;
            entity.uuid = EntityUuid::new(u128::from(id.0));
            if previous != id
                && let Some(item) = self.dropped_items.remove(&previous.0)
            {
                self.dropped_items.insert(id.0, item);
            }
        }
    }

    pub fn with_uuid(mut self, uuid: WorldUuid) -> Self {
        self.uuid = uuid;
        self
    }

    pub fn loaded_chunks(&self) -> Vec<ChunkPos> {
        self.loaded_chunks
            .iter()
            .map(|&(x, z)| ChunkPos::new(x, z))
            .collect()
    }

    pub(crate) fn player_by_entity(&self, id: EntityId) -> Option<PlayerId> {
        self.entities
            .iter()
            .find(|entity| entity.id == id)
            .and_then(|entity| entity.player)
    }

    pub fn load_chunk(&mut self, chunk: ChunkPos) {
        self.loaded_chunks.insert((chunk.x, chunk.z));
    }

    pub fn unload_chunk(&mut self, chunk: ChunkPos) {
        self.loaded_chunks.remove(&(chunk.x, chunk.z));
    }

    pub fn spawn_entity(&mut self, entity: EntitySnapshot) {
        self.entity_ids
            .fetch_max(entity.id.saturating_add(1), Ordering::AcqRel);
        self.entities.push(MockEntity::from_snapshot(entity));
    }

    pub fn entities(&self) -> Vec<EntitySnapshot> {
        self.entities.iter().map(MockEntity::snapshot).collect()
    }

    /// Spawns a mock entity whose uuid is `player`, so it is reachable through
    /// [`World::with_player_entity`] and [`World::with_entity_ref`].
    pub fn spawn_player_entity(
        &mut self,
        player: PlayerId,
        kind: NamespacedKey,
        location: Location,
    ) -> SdkResult<EntityId> {
        let entity_id = self.allocate_entity_id();
        let mut entity =
            MockEntity::from_snapshot(EntitySnapshot::new(entity_id.0, kind, location));
        entity.uuid = EntityUuid::new(player.as_u128());
        entity.player = Some(player);
        self.entities.push(entity);
        Ok(entity_id)
    }

    pub fn set_environment(&mut self, environment: Environment) {
        self.environment = environment;
    }

    pub fn set_biome(&mut self, pos: BlockPos, biome: NamespacedKey) {
        self.biomes.insert((pos.x, pos.y, pos.z), biome);
    }

    pub fn set_block_entity(&mut self, pos: BlockPos, data: PersistentDataContainer) {
        self.block_entities.insert((pos.x, pos.y, pos.z), data);
    }

    /// Stores a container inventory at `pos`, making it reachable through
    /// [`ContainerWorld::with_container`].
    pub fn set_container(&mut self, pos: BlockPos, inventory: Inventory) {
        self.containers.insert((pos.x, pos.y, pos.z), inventory);
    }

    fn allocate_entity_id(&mut self) -> EntityId {
        EntityId(self.entity_ids.fetch_add(1, Ordering::Relaxed))
    }

    /// Recomputes one column's cached height after its top block was removed.
    fn refresh_height(&mut self, x: i32, z: i32) {
        let highest = self
            .blocks
            .range((x, i32::MIN, z)..=(x, i32::MAX, z))
            .map(|(&(_, y, _), _)| y)
            .max();
        match highest {
            Some(y) => {
                self.heights.insert((x, z), y);
            }
            None => {
                self.heights.remove(&(x, z));
            }
        }
    }

    fn trace_ray(
        &self,
        start: Location,
        direction: Vec3,
        max_distance: f64,
        include_entities: bool,
    ) -> Option<RayTraceHit> {
        if !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let max_distance = max_distance.min(MAX_RAY_TRACE_DISTANCE);
        if !start.x.is_finite() || !start.y.is_finite() || !start.z.is_finite() {
            return None;
        }
        let direction = direction.normalized()?;

        let block_hit = self.trace_blocks(start.clone(), direction, max_distance);
        if !include_entities {
            return block_hit.map(|(_, hit)| hit);
        }
        match (
            block_hit,
            self.trace_entities(&start, direction, max_distance),
        ) {
            (Some((block_distance, block)), Some((entity_distance, entity))) => {
                if block_distance <= entity_distance {
                    Some(block)
                } else {
                    Some(entity)
                }
            }
            (Some((_, hit)), None) | (None, Some((_, hit))) => Some(hit),
            (None, None) => None,
        }
    }

    fn trace_blocks(
        &self,
        start: Location,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<(f64, RayTraceHit)> {
        const STEP: f64 = 0.1;
        let air = BlockState::air();
        let mut previous: Option<BlockPos> = None;
        let mut distance: f64 = 0.0;

        loop {
            let clamped = distance.min(max_distance);
            let point = Vec3::new(
                start.x + direction.x * clamped,
                start.y + direction.y * clamped,
                start.z + direction.z * clamped,
            );
            let pos = point.block_pos();

            if previous != Some(pos) {
                let block = self.get_block(pos);
                if block != air {
                    let face = previous.map_or(BlockFace::Self_, |prev| entered_face(prev, pos));
                    let location = Location::at(start.world.clone(), point.x, point.y, point.z);
                    return Some((clamped, RayTraceHit::block(pos, location, face, block)));
                }
                previous = Some(pos);
            }

            if clamped >= max_distance {
                return None;
            }
            distance += STEP;
        }
    }

    fn trace_entities(
        &self,
        start: &Location,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<(f64, RayTraceHit)> {
        let origin = Vec3::new(start.x, start.y, start.z);
        let mut nearest: Option<(f64, EntityId, BlockFace)> = None;

        for entity in &self.entities {
            let feet = Vec3::new(entity.location.x, entity.location.y, entity.location.z);
            let center = Vec3::new(feet.x, feet.y + 0.9, feet.z);
            let Some(box_) = Aabb::from_half_extents(center, 0.3, 0.9, 0.3) else {
                continue;
            };
            let Some(hit) = box_.ray_intersection(origin, direction, max_distance) else {
                continue;
            };
            if nearest.is_none_or(|(distance, _, _)| hit.distance < distance) {
                nearest = Some((hit.distance, entity.id, hit.face));
            }
        }

        nearest.map(|(distance, id, face)| {
            let location = Location::at(
                start.world.clone(),
                start.x + direction.x * distance,
                start.y + direction.y * distance,
                start.z + direction.z * distance,
            );
            let pos = location.block_pos();
            (distance, RayTraceHit::entity(id, pos, location, face))
        })
    }
}

fn default_biome() -> NamespacedKey {
    match NamespacedKey::minecraft("plains") {
        Ok(key) => key,
        Err(_) => unreachable!("minecraft:plains is always a valid namespaced key"),
    }
}

/// The face entered when stepping from `previous` into `pos`.
///
/// The sampler moves at most one voxel per axis per step, so the first
/// differing axis is the face the ray crossed.
fn entered_face(previous: BlockPos, pos: BlockPos) -> BlockFace {
    if pos.x > previous.x {
        BlockFace::West
    } else if pos.x < previous.x {
        BlockFace::East
    } else if pos.y > previous.y {
        BlockFace::Down
    } else if pos.y < previous.y {
        BlockFace::Up
    } else if pos.z > previous.z {
        BlockFace::North
    } else {
        BlockFace::South
    }
}

impl ContainerWorld for MockWorld {
    fn with_container(&mut self, pos: BlockPos, f: &mut dyn FnMut(&mut Inventory)) -> bool {
        let Some(inventory) = self.containers.get_mut(&(pos.x, pos.y, pos.z)) else {
            return false;
        };
        f(inventory);
        true
    }
}

impl World for MockWorld {
    fn id(&self) -> &WorldId {
        &self.id
    }

    fn uuid(&self) -> WorldUuid {
        self.uuid
    }

    fn get_block(&self, pos: BlockPos) -> BlockState {
        self.blocks
            .get(&(pos.x, pos.y, pos.z))
            .cloned()
            .unwrap_or_else(BlockState::air)
    }

    fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
        let key = (pos.x, pos.y, pos.z);
        if state == BlockState::air() {
            if self.blocks.remove(&key).is_some() {
                self.refresh_height(pos.x, pos.z);
            }
        } else {
            self.blocks.insert(key, state);
            match self.heights.get_mut(&(pos.x, pos.z)) {
                Some(height) if pos.y > *height => *height = pos.y,
                Some(_) => {}
                None => {
                    self.heights.insert((pos.x, pos.z), pos.y);
                }
            }
        }
        Ok(())
    }

    fn highest_block_y(&self, x: i32, z: i32) -> i32 {
        // O(log columns) instead of scanning every block in the world; the cache
        // is maintained by `set_block` and only recomputed when the top block of
        // a column is removed.
        self.heights.get(&(x, z)).copied().unwrap_or(0)
    }

    fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
        self.loaded_chunks.contains(&(chunk.x, chunk.z))
    }

    fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<EntitySnapshot> {
        self.entities
            .iter()
            .filter(|entity| bounds.contains(entity.location.block_pos()))
            .map(MockEntity::snapshot)
            .collect()
    }

    fn environment(&self) -> Environment {
        self.environment
    }

    fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    fn set_difficulty(&mut self, difficulty: Difficulty) {
        self.difficulty = difficulty;
    }

    fn time(&self) -> i64 {
        self.time
    }

    fn set_time(&mut self, ticks: i64) {
        self.time = ticks;
        self.full_time = ticks;
    }

    fn full_time(&self) -> i64 {
        self.full_time
    }

    fn weather(&self) -> WeatherState {
        self.weather
    }

    fn set_weather(&mut self, weather: WeatherState) {
        self.weather = weather;
    }

    fn game_rule(&self, name: &str) -> Option<GameRuleValue> {
        self.game_rules.get(name).copied()
    }

    fn set_game_rule(&mut self, name: &str, value: GameRuleValue) -> SdkResult<()> {
        if name.trim().is_empty() {
            return Err(SdkError::InvalidArgument(
                "game rule name must not be empty".to_owned(),
            ));
        }
        self.game_rules.insert(name.to_owned(), value);
        Ok(())
    }

    fn world_border(&self) -> &WorldBorder {
        &self.world_border
    }

    fn set_world_border(&mut self, border: WorldBorder) {
        self.world_border = border;
    }

    fn spawn_entity(&mut self, kind: NamespacedKey, location: Location) -> SdkResult<EntityId> {
        let entity_id = self.allocate_entity_id();
        self.entities
            .push(MockEntity::from_snapshot(EntitySnapshot::new(
                entity_id.0,
                kind,
                location,
            )));
        Ok(entity_id)
    }

    /// Stores `data` on the spawned entity, where [`Entity::persistent_data`] returns it; `None`
    /// spawns an entity with no persistent data.
    fn spawn_entity_with_data(
        &mut self,
        kind: &str,
        location: Location,
        data: Option<Vec<u8>>,
    ) -> SdkResult<EntityId> {
        let kind = NamespacedKey::parse(kind)?;
        let entity_id = self.allocate_entity_id();
        let mut entity =
            MockEntity::from_snapshot(EntitySnapshot::new(entity_id.0, kind, location));
        entity.persistent_data = data;
        self.entities.push(entity);
        Ok(entity_id)
    }

    fn drop_item(&mut self, location: Location, item: ItemStack) -> SdkResult<EntityId> {
        let kind = NamespacedKey::minecraft("item")?;
        let entity_id = World::spawn_entity(self, kind, location)?;
        self.dropped_items.insert(entity_id.0, item);
        Ok(entity_id)
    }

    fn create_explosion(
        &mut self,
        _location: Location,
        power: f32,
        _set_fire: bool,
        _break_blocks: bool,
    ) -> SdkResult<()> {
        if !power.is_finite() || power < 0.0 {
            return Err(SdkError::InvalidArgument(format!(
                "explosion power must be finite and non-negative, got {power}"
            )));
        }
        Ok(())
    }

    fn strike_lightning(&mut self, location: Location, _effect_only: bool) -> SdkResult<EntityId> {
        let kind = NamespacedKey::minecraft("lightning_bolt")?;
        World::spawn_entity(self, kind, location)
    }

    fn biome(&self, pos: BlockPos) -> NamespacedKey {
        self.biomes
            .get(&(pos.x, pos.y, pos.z))
            .cloned()
            .unwrap_or_else(default_biome)
    }

    fn ray_trace(
        &self,
        start: Location,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<RayTraceHit> {
        self.trace_ray(start, direction, max_distance, true)
    }

    fn ray_trace_blocks(
        &self,
        start: Location,
        direction: Vec3,
        max_distance: f64,
    ) -> Option<RayTraceHit> {
        self.trace_ray(start, direction, max_distance, false)
    }

    fn with_block_entity(
        &mut self,
        pos: BlockPos,
        f: &mut dyn FnMut(&mut PersistentDataContainer),
    ) -> bool {
        let Some(container) = self.block_entities.get_mut(&(pos.x, pos.y, pos.z)) else {
            return false;
        };
        f(container);
        true
    }

    fn with_entity(&mut self, id: EntityId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool {
        let Some(entity) = self.entities.iter_mut().find(|entity| entity.id == id) else {
            return false;
        };
        f(entity as &mut dyn Entity);
        true
    }

    fn with_player_entity(&mut self, player: PlayerId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool {
        let uuid = EntityUuid::new(player.as_u128());
        let Some(entity) = self.entities.iter_mut().find(|entity| entity.uuid == uuid) else {
            return false;
        };
        f(entity as &mut dyn Entity);
        true
    }

    fn with_living_entity(
        &mut self,
        id: EntityId,
        f: &mut dyn FnMut(&mut dyn LivingEntity),
    ) -> bool {
        let Some(entity) = self.entities.iter_mut().find(|entity| entity.id == id) else {
            return false;
        };
        f(entity as &mut dyn LivingEntity);
        true
    }

    fn remove_entity(&mut self, id: EntityId) -> bool {
        let before = self.entities.len();
        self.entities.retain(|entity| entity.id != id);
        if self.entities.len() == before {
            return false;
        }
        self.dropped_items.remove(&id.0);
        if let Some(retired) = &self.retired_entities {
            match retired.lock() {
                Ok(mut retired) => {
                    retired.insert(id);
                }
                Err(poisoned) => {
                    poisoned.into_inner().insert(id);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdc::PdcValue;

    #[test]
    fn block_state_air_and_properties() -> SdkResult<()> {
        let air = BlockState::air();
        assert_eq!(air.material.key().key(), "air");
        assert!(air.properties.is_empty());

        let door = BlockState::new(MaterialId::minecraft("oak_door")?)
            .with_property("facing", "north")
            .with_property("open", "true");
        assert_eq!(
            door.properties.get("facing").map(String::as_str),
            Some("north")
        );
        assert_eq!(
            door.properties.get("open").map(String::as_str),
            Some("true")
        );
        Ok(())
    }

    #[test]
    fn mock_world_blocks_and_highest_y() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        assert_eq!(world.id(), &world_id);
        assert_eq!(world.get_block(BlockPos::new(1, 64, 2)), BlockState::air());
        assert_eq!(world.highest_block_y(1, 2), 0);

        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        world.set_block(BlockPos::new(1, 64, 2), stone.clone())?;
        world.set_block(BlockPos::new(1, 70, 2), stone.clone())?;
        assert_eq!(world.get_block(BlockPos::new(1, 64, 2)), stone);
        assert_eq!(world.highest_block_y(1, 2), 70);

        world.set_block(BlockPos::new(1, 70, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), 64);
        Ok(())
    }

    #[test]
    fn highest_block_y_cache_tracks_top_removal_and_below_zero() -> SdkResult<()> {
        let mut world = MockWorld::new(WorldId::new("heights")?);
        let stone = BlockState::new(MaterialId::minecraft("stone")?);

        world.set_block(BlockPos::new(1, -5, 2), stone.clone())?;
        assert_eq!(world.highest_block_y(1, 2), -5);
        assert_eq!(world.highest_block_y(0, 0), 0);

        world.set_block(BlockPos::new(1, 10, 2), stone.clone())?;
        world.set_block(BlockPos::new(1, 20, 2), stone.clone())?;
        assert_eq!(world.highest_block_y(1, 2), 20);

        // Removing the top recomputes the column, not just decrements it.
        world.set_block(BlockPos::new(1, 20, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), 10);
        world.set_block(BlockPos::new(1, 10, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), -5);
        world.set_block(BlockPos::new(1, -5, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), 0);

        // Removing a non-top block leaves the cache alone.
        world.set_block(BlockPos::new(1, 3, 2), stone.clone())?;
        world.set_block(BlockPos::new(1, 8, 2), stone)?;
        world.set_block(BlockPos::new(1, 3, 2), BlockState::air())?;
        assert_eq!(world.highest_block_y(1, 2), 8);
        Ok(())
    }

    #[test]
    fn mock_world_chunks_and_entities() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let chunk = ChunkPos::new(2, -3);
        assert!(!world.is_chunk_loaded(chunk));
        world.load_chunk(chunk);
        assert!(world.is_chunk_loaded(chunk));
        world.unload_chunk(chunk);
        assert!(!world.is_chunk_loaded(chunk));

        let inside = EntitySnapshot::new(
            1,
            NamespacedKey::minecraft("zombie")?,
            Location::at(world_id.clone(), 5.5, 64.0, 5.5),
        );
        let outside = EntitySnapshot::new(
            2,
            NamespacedKey::minecraft("skeleton")?,
            Location::at(world_id, 50.0, 64.0, 50.0),
        );
        world.spawn_entity(inside.clone());
        world.spawn_entity(outside);

        let bounds = BoundingBox::new(BlockPos::new(0, 60, 0), BlockPos::new(10, 70, 10));
        let found = world.entities_in_box(&bounds);
        assert_eq!(found, vec![inside]);
        Ok(())
    }

    #[test]
    fn mock_world_live_entity_access_and_removal() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let location = Location::at(world_id.clone(), 5.5, 64.0, 5.5);
        let zombie_id =
            World::spawn_entity(&mut world, NamespacedKey::minecraft("zombie")?, location)?;
        let bounds = BoundingBox::new(BlockPos::new(0, 60, 0), BlockPos::new(10, 70, 10));

        let mut health = None;
        let mut result: SdkResult<()> = Ok(());
        assert!(world.with_living_entity(zombie_id, &mut |living| {
            result = living.damage(5.0);
            health = Some(living.health());
        }));
        result?;
        assert_eq!(health, Some(15.0));
        let mut observed = None;
        assert!(world.with_living_entity(zombie_id, &mut |living| {
            observed = Some(living.health());
        }));
        assert_eq!(observed, Some(15.0));

        let mut result: SdkResult<()> = Ok(());
        assert!(world.with_entity(zombie_id, &mut |entity| {
            result = entity.teleport(Location::at(world_id.clone(), 50.0, 64.0, 50.0));
        }));
        result?;
        assert!(world.entities_in_box(&bounds).is_empty());

        let mut result: SdkResult<()> = Ok(());
        assert!(world.with_entity(zombie_id, &mut |entity| {
            result = entity.teleport(Location::at(world_id.clone(), 5.5, 64.0, 5.5));
        }));
        result?;
        assert_eq!(world.entities_in_box(&bounds).len(), 1);
        let mut observed_id = None;
        assert!(world.with_entity(zombie_id, &mut |entity| {
            observed_id = Some(entity.entity_id());
        }));
        assert_eq!(observed_id, Some(zombie_id));

        let key = NamespacedKey::new("sunrise", "tamed")?;
        assert!(world.with_entity(zombie_id, &mut |entity| {
            entity.pdc_mut().set(key.clone(), PdcValue::Int(1));
        }));
        let mut stored = None;
        assert!(world.with_entity(zombie_id, &mut |entity| {
            stored = entity.pdc().get(&key).cloned();
        }));
        assert_eq!(stored, Some(PdcValue::Int(1)));

        let unknown = EntityId::new(999);
        assert!(!world.with_entity(unknown, &mut |_entity| {
            panic!("unknown entity callback must not run");
        }));
        assert!(!world.with_living_entity(unknown, &mut |_entity| {
            panic!("unknown entity callback must not run");
        }));

        assert!(world.remove_entity(zombie_id));
        assert!(!world.remove_entity(zombie_id));
        assert!(!world.with_entity(zombie_id, &mut |_entity| {
            panic!("removed entity callback must not run");
        }));
        assert!(world.entities_in_box(&bounds).is_empty());
        Ok(())
    }

    #[test]
    fn mock_world_environment_time_weather_rules_and_border() -> SdkResult<()> {
        let mut world = MockWorld::new(WorldId::new("overworld")?);
        assert_eq!(world.environment(), Environment::Normal);
        world.set_environment(Environment::Nether);
        assert_eq!(world.environment(), Environment::Nether);

        assert_eq!(world.difficulty(), Difficulty::Normal);
        world.set_difficulty(Difficulty::Hard);
        assert_eq!(world.difficulty(), Difficulty::Hard);

        assert_eq!(world.time(), 0);
        assert_eq!(world.full_time(), 0);
        world.set_time(6000);
        assert_eq!(world.time(), 6000);
        assert_eq!(world.full_time(), 6000);

        let storm = WeatherState::Thunder {
            duration_ticks: 1200,
        };
        world.set_weather(storm);
        assert_eq!(world.weather(), storm);

        assert_eq!(world.game_rule("doDaylightCycle"), None);
        world.set_game_rule("doDaylightCycle", GameRuleValue::Bool(false))?;
        assert_eq!(
            world.game_rule("doDaylightCycle"),
            Some(GameRuleValue::Bool(false))
        );
        assert!(world.set_game_rule("  ", GameRuleValue::Int(1)).is_err());

        let border = WorldBorder::new(10.0, -5.0, 200.0, 0.5, 4.0, 10, 20)?;
        world.set_world_border(border);
        assert_eq!(world.world_border(), &border);
        Ok(())
    }

    #[test]
    fn mock_world_spawning_effects_biome_and_block_entities() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let loc = Location::at(world_id.clone(), 1.5, 64.0, 2.5);

        let zombie_id =
            World::spawn_entity(&mut world, NamespacedKey::minecraft("zombie")?, loc.clone())?;
        let item = ItemStack::new(MaterialId::minecraft("diamond")?, 3)?;
        let item_id = world.drop_item(loc.clone(), item)?;
        let bolt_id = world.strike_lightning(loc.clone(), true)?;
        assert_ne!(zombie_id, item_id);
        assert_ne!(item_id, bolt_id);
        assert_eq!(world.entities().len(), 3);

        world.create_explosion(loc.clone(), 4.0, false, true)?;
        assert!(
            world
                .create_explosion(loc.clone(), -1.0, false, false)
                .is_err()
        );
        assert!(
            world
                .create_explosion(loc.clone(), f32::NAN, false, false)
                .is_err()
        );
        assert!(
            world
                .create_explosion(loc, f32::INFINITY, false, false)
                .is_err()
        );

        let pos = BlockPos::new(1, 64, 2);
        assert_eq!(world.biome(pos), NamespacedKey::minecraft("plains")?);
        let desert = NamespacedKey::minecraft("desert")?;
        world.set_biome(pos, desert.clone());
        assert_eq!(world.biome(pos), desert);

        assert!(!world.with_block_entity(pos, &mut |_container| {
            panic!("missing block entity callback must not run");
        }));
        let key = NamespacedKey::new("demo", "owner")?;
        let mut pdc = PersistentDataContainer::new();
        pdc.set(key.clone(), PdcValue::String("alice".to_owned()));
        world.set_block_entity(pos, pdc);
        let mut owner = None;
        assert!(world.with_block_entity(pos, &mut |container| {
            owner = container.get(&key).cloned();
        }));
        assert_eq!(owner, Some(PdcValue::String("alice".to_owned())));
        assert!(world.with_block_entity(pos, &mut |container| {
            container.set(key.clone(), PdcValue::String("bob".to_owned()));
        }));
        let mut owner = None;
        assert!(world.with_block_entity(pos, &mut |container| {
            owner = container.get(&key).cloned();
        }));
        assert_eq!(owner, Some(PdcValue::String("bob".to_owned())));
        Ok(())
    }

    #[test]
    fn mock_world_ray_trace_blocks() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        world.set_block(BlockPos::new(5, 64, 0), stone.clone())?;

        let start = Location::at(world_id, 0.5, 64.5, 0.5);
        let hit = world.ray_trace_blocks(start.clone(), Vec3::new(2.0, 0.0, 0.0), 10.0);
        let Some(hit) = hit else {
            return Err(SdkError::PluginError("expected ray trace hit".to_owned()));
        };
        assert_eq!(hit.block_pos, BlockPos::new(5, 64, 0));
        assert_eq!(hit.block, Some(stone));
        assert_eq!(hit.entity, None);
        assert_eq!(hit.face, BlockFace::West);

        assert!(
            world
                .ray_trace_blocks(start.clone(), Vec3::new(1.0, 0.0, 0.0), 3.0)
                .is_none()
        );
        assert!(
            world
                .ray_trace_blocks(start.clone(), Vec3::new(0.0, 0.0, 0.0), 10.0)
                .is_none()
        );
        assert!(
            world
                .ray_trace_blocks(start, Vec3::new(1.0, 0.0, 0.0), -1.0)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn ray_trace_reports_nearest_entity_with_face() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let player = PlayerId::new(0x550e_8400_e29b_41d4_a716_4466_5544_0000);
        let spawn = Location::at(world_id.clone(), 5.0, 64.0, 0.5);
        let zombie =
            world.spawn_player_entity(player, NamespacedKey::minecraft("zombie")?, spawn)?;

        let start = Location::at(world_id.clone(), 0.5, 64.9, 0.5);
        let direction = Vec3::new(1.0, 0.0, 0.0);
        let hit = world
            .ray_trace(start.clone(), direction, 10.0)
            .ok_or_else(|| SdkError::PluginError("expected entity hit".to_owned()))?;
        assert_eq!(hit.entity, Some(zombie));
        assert_eq!(hit.block, None);
        assert_eq!(hit.face, BlockFace::West);
        assert!((hit.hit_location.x - 4.7).abs() < 0.11);

        // The block-only trace deliberately ignores the entity.
        assert!(
            world
                .ray_trace_blocks(start.clone(), direction, 10.0)
                .is_none()
        );

        // A block in front wins; a block behind loses.
        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        world.set_block(BlockPos::new(3, 64, 0), stone.clone())?;
        let hit = world
            .ray_trace(start.clone(), direction, 10.0)
            .ok_or_else(|| SdkError::PluginError("expected block hit".to_owned()))?;
        assert_eq!(hit.block, Some(stone));
        assert_eq!(hit.entity, None);
        assert_eq!(hit.face, BlockFace::West);

        world.set_block(BlockPos::new(3, 64, 0), BlockState::air())?;
        assert!(
            world
                .ray_trace(start.clone(), Vec3::new(-1.0, 0.0, 0.0), 10.0)
                .is_none(),
            "the entity is behind the ray start"
        );

        assert!(
            world
                .ray_trace(
                    Location::at(world_id, 0.5, 64.9, 0.5),
                    Vec3::new(1.0, 0.0, 0.0),
                    3.0
                )
                .is_none(),
            "a ray shorter than the entity box must not hit it"
        );
        Ok(())
    }

    #[test]
    fn player_entity_targets_are_resolved_without_truncating_the_uuid() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let mut world = MockWorld::new(world_id.clone());
        let player = PlayerId::new(0xffff_ffff_ffff_ffff_0000_0000_0000_0001);
        let runtime = world.spawn_player_entity(
            player,
            NamespacedKey::minecraft("player")?,
            Location::at(world_id, 1.5, 64.0, 1.5),
        )?;

        let mut seen = None;
        assert!(world.with_player_entity(player, &mut |entity| {
            seen = Some(entity.entity_id());
        }));
        assert_eq!(seen, Some(runtime));

        let mut seen = None;
        assert!(
            world.with_entity_ref(EntityRef::Player(player), &mut |entity| {
                seen = Some(entity.entity_uuid());
            })
        );
        assert_eq!(seen, Some(EntityUuid::new(player.as_u128())));

        let mut seen = None;
        assert!(
            world.with_entity_ref(EntityRef::Entity(runtime), &mut |entity| {
                seen = Some(entity.entity_id());
            })
        );
        assert_eq!(seen, Some(runtime));

        // The upper 64 bits are part of the identity: a truncated lookup fails.
        let truncated = PlayerId::new(player.as_u128() & u128::from(u64::MAX));
        assert!(!world.with_player_entity(truncated, &mut |_entity| {
            panic!("a truncated uuid must not resolve");
        }));
        Ok(())
    }

    #[test]
    fn ray_trace_caps_huge_max_distance() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let start = Location::at(world_id.clone(), 0.5, 64.5, 0.5);
        let direction = Vec3::new(1.0, 0.0, 0.0);
        let mut world = MockWorld::new(world_id);

        assert_eq!(MAX_RAY_TRACE_DISTANCE, 512.0);
        assert!(
            world
                .ray_trace(start.clone(), direction, f64::MAX)
                .is_none()
        );
        assert!(
            world
                .ray_trace_blocks(start.clone(), direction, f64::MAX)
                .is_none()
        );

        let stone = BlockState::new(MaterialId::minecraft("stone")?);
        world.set_block(BlockPos::new(500, 64, 0), stone.clone())?;
        world.set_block(BlockPos::new(600, 64, 0), stone)?;
        let hit = world.ray_trace_blocks(start, direction, f64::MAX);
        assert_eq!(
            hit.map(|hit| hit.block_pos),
            Some(BlockPos::new(500, 64, 0)),
            "the 512 cap stops the trace before the 600 block"
        );
        Ok(())
    }

    fn retire_one_world_entity_and_tick(retired_world: &str) -> SdkResult<(u32, u32)> {
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::folia::{EntityScheduler, FoliaOwner};
        use crate::live_host::LiveServerHost;
        use crate::server::Server;

        let mut host = LiveServerHost::new();
        let alpha = WorldId::new("alpha")?;
        let beta = WorldId::new("beta")?;
        host.server_mut().add_world(MockWorld::new(alpha.clone()));
        host.server_mut().add_world(MockWorld::new(beta.clone()));

        let spawn = |host: &mut LiveServerHost, world: &WorldId| -> SdkResult<EntityId> {
            let kind = NamespacedKey::minecraft("zombie")?;
            let location = Location::at(world.clone(), 0.5, 64.0, 0.5);
            let mut spawned = None;
            let mut error = None;
            let found = Server::with_world(host, world, &mut |view| match view
                .spawn_entity(kind.clone(), location.clone())
            {
                Ok(id) => spawned = Some(id),
                Err(err) => error = Some(err),
            });
            if let Some(err) = error {
                return Err(err);
            }
            if !found {
                return Err(SdkError::PluginError("missing world".to_owned()));
            }
            spawned.ok_or_else(|| SdkError::PluginError("missing entity".to_owned()))
        };
        let alpha_entity = spawn(&mut host, &alpha)?;
        let beta_entity = spawn(&mut host, &beta)?;
        assert_ne!(alpha_entity, beta_entity);

        let alpha_hits = Arc::new(AtomicU32::new(0));
        let beta_hits = Arc::new(AtomicU32::new(0));
        for (entity, hits) in [(alpha_entity, &alpha_hits), (beta_entity, &beta_hits)] {
            let counted = Arc::clone(hits);
            EntityScheduler::run_at_fixed_rate(
                &mut host,
                &FoliaOwner::new("demo"),
                entity,
                1,
                1,
                Box::new(move |_ctx, _handle| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
                None,
            )?;
        }

        host.tick_folia();
        let removed_world = if retired_world == "alpha" {
            &alpha
        } else {
            &beta
        };
        let removed_entity = if retired_world == "alpha" {
            alpha_entity
        } else {
            beta_entity
        };
        let mut removed = false;
        assert!(Server::with_world(
            host.server_mut(),
            removed_world,
            &mut |world| removed = world.remove_entity(removed_entity)
        ));
        assert!(removed);

        host.advance_folia(2);
        Ok((
            alpha_hits.load(Ordering::SeqCst),
            beta_hits.load(Ordering::SeqCst),
        ))
    }

    #[test]
    fn retiring_one_worlds_entity_keeps_other_worlds_task_running() -> SdkResult<()> {
        assert_eq!(retire_one_world_entity_and_tick("alpha")?, (1, 3));
        assert_eq!(retire_one_world_entity_and_tick("beta")?, (3, 1));
        Ok(())
    }

    fn world_seeded_before_attach(world: &WorldId) -> SdkResult<MockWorld> {
        let mut mock = MockWorld::new(world.clone());
        mock.spawn_entity(EntitySnapshot::new(
            1,
            NamespacedKey::minecraft("zombie")?,
            Location::at(world.clone(), 0.5, 64.0, 0.5),
        ));
        Ok(mock)
    }

    fn only_entity(
        host: &crate::live_host::LiveServerHost,
        world: &WorldId,
    ) -> SdkResult<EntityId> {
        host.server()
            .mock_world(world)
            .and_then(|mock| mock.entities().into_iter().next())
            .map(|snapshot| EntityId::new(snapshot.id))
            .ok_or_else(|| SdkError::PluginError("missing pre-add entity".to_owned()))
    }

    #[test]
    fn attaching_worlds_renumbers_preadded_entities_and_keeps_their_tasks_apart() -> SdkResult<()> {
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::folia::{EntityScheduler, FoliaOwner};
        use crate::live_host::LiveServerHost;
        use crate::server::Server;

        let alpha = WorldId::new("alpha")?;
        let beta = WorldId::new("beta")?;
        let mut host = LiveServerHost::new();
        host.server_mut()
            .add_world(world_seeded_before_attach(&alpha)?);
        host.server_mut()
            .add_world(world_seeded_before_attach(&beta)?);

        let alpha_entity = only_entity(&host, &alpha)?;
        let beta_entity = only_entity(&host, &beta)?;
        assert_ne!(alpha_entity, beta_entity);

        let alpha_hits = Arc::new(AtomicU32::new(0));
        let beta_hits = Arc::new(AtomicU32::new(0));
        for (entity, hits) in [(alpha_entity, &alpha_hits), (beta_entity, &beta_hits)] {
            let counted = Arc::clone(hits);
            EntityScheduler::run_at_fixed_rate(
                &mut host,
                &FoliaOwner::new("demo"),
                entity,
                1,
                1,
                Box::new(move |_ctx, _handle| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
                None,
            )?;
        }

        host.tick_folia();
        let mut removed = false;
        assert!(Server::with_world(
            host.server_mut(),
            &alpha,
            &mut |world| {
                removed = world.remove_entity(alpha_entity);
            }
        ));
        assert!(removed);

        host.advance_folia(2);
        assert_eq!(alpha_hits.load(Ordering::SeqCst), 1);
        assert_eq!(beta_hits.load(Ordering::SeqCst), 3);
        Ok(())
    }

    #[test]
    fn attaching_worlds_splits_duplicate_preadded_entity_ids() -> SdkResult<()> {
        use crate::live_host::LiveServerHost;

        let world_id = WorldId::new("dupes")?;
        let mut mock = MockWorld::new(world_id.clone());
        for kind in ["zombie", "skeleton"] {
            mock.spawn_entity(EntitySnapshot::new(
                1,
                NamespacedKey::minecraft(kind)?,
                Location::at(world_id.clone(), 0.5, 64.0, 0.5),
            ));
        }

        let mut host = LiveServerHost::new();
        host.server_mut().add_world(mock);

        let snapshots = host
            .server()
            .mock_world(&world_id)
            .ok_or_else(|| SdkError::PluginError("missing world".to_owned()))?
            .entities();
        assert_eq!(snapshots.len(), 2);
        assert_ne!(snapshots[0].id, snapshots[1].id);
        for snapshot in &snapshots {
            let id = EntityId::new(snapshot.id);
            let mut uuid = None;
            assert!(crate::server::Server::with_world(
                host.server_mut(),
                &world_id,
                &mut |world| {
                    assert!(world.with_entity(id, &mut |entity| {
                        uuid = Some(entity.entity_uuid());
                    }));
                }
            ));
            assert_eq!(uuid, Some(EntityUuid::new(u128::from(id.0))));
        }
        Ok(())
    }

    #[test]
    fn container_world_hands_the_live_inventory_to_the_closure() -> SdkResult<()> {
        let world_id = WorldId::new("overworld")?;
        let pos = BlockPos::new(4, 64, 4);
        let mut world = MockWorld::new(world_id);
        let diamond = ItemStack::new(MaterialId::minecraft("diamond")?, 5)?;
        let mut chest = Inventory::new(crate::inventory::InventoryKind::Chest(3));
        chest.set(0, Some(diamond.clone()))?;
        world.set_container(pos, chest);

        let emerald = ItemStack::new(MaterialId::minecraft("emerald")?, 1)?;
        let mut observed = None;
        assert!(ContainerWorld::with_container(
            &mut world,
            pos,
            &mut |inventory| {
                assert_eq!(inventory.kind(), crate::inventory::InventoryKind::Chest(3));
                observed = inventory.get(0).ok().flatten().cloned();
                assert!(inventory.set(2, Some(emerald.clone())).is_ok());
            }
        ));
        assert_eq!(observed, Some(diamond));

        let mut absent_called = false;
        assert!(!ContainerWorld::with_container(
            &mut world,
            BlockPos::new(0, 0, 0),
            &mut |_inventory| absent_called = true
        ));
        assert!(!absent_called);
        Ok(())
    }

    /// A host that implements [`World`] but not [`ContainerWorld`].
    struct ContainerlessWorld(MockWorld);

    impl World for ContainerlessWorld {
        fn id(&self) -> &WorldId {
            self.0.id()
        }

        fn get_block(&self, pos: BlockPos) -> BlockState {
            self.0.get_block(pos)
        }

        fn set_block(&mut self, pos: BlockPos, state: BlockState) -> SdkResult<()> {
            self.0.set_block(pos, state)
        }

        fn highest_block_y(&self, x: i32, z: i32) -> i32 {
            self.0.highest_block_y(x, z)
        }

        fn is_chunk_loaded(&self, chunk: ChunkPos) -> bool {
            self.0.is_chunk_loaded(chunk)
        }

        fn entities_in_box(&self, bounds: &BoundingBox) -> Vec<EntitySnapshot> {
            self.0.entities_in_box(bounds)
        }

        fn environment(&self) -> Environment {
            self.0.environment()
        }

        fn difficulty(&self) -> Difficulty {
            self.0.difficulty()
        }

        fn set_difficulty(&mut self, difficulty: Difficulty) {
            self.0.set_difficulty(difficulty);
        }

        fn time(&self) -> i64 {
            self.0.time()
        }

        fn set_time(&mut self, ticks: i64) {
            self.0.set_time(ticks);
        }

        fn full_time(&self) -> i64 {
            self.0.full_time()
        }

        fn weather(&self) -> WeatherState {
            self.0.weather()
        }

        fn set_weather(&mut self, weather: WeatherState) {
            self.0.set_weather(weather);
        }

        fn game_rule(&self, name: &str) -> Option<GameRuleValue> {
            self.0.game_rule(name)
        }

        fn set_game_rule(&mut self, name: &str, value: GameRuleValue) -> SdkResult<()> {
            self.0.set_game_rule(name, value)
        }

        fn world_border(&self) -> &WorldBorder {
            self.0.world_border()
        }

        fn set_world_border(&mut self, border: WorldBorder) {
            self.0.set_world_border(border);
        }

        fn spawn_entity(&mut self, kind: NamespacedKey, location: Location) -> SdkResult<EntityId> {
            <MockWorld as World>::spawn_entity(&mut self.0, kind, location)
        }

        fn drop_item(&mut self, location: Location, item: ItemStack) -> SdkResult<EntityId> {
            self.0.drop_item(location, item)
        }

        fn create_explosion(
            &mut self,
            location: Location,
            power: f32,
            set_fire: bool,
            break_blocks: bool,
        ) -> SdkResult<()> {
            self.0
                .create_explosion(location, power, set_fire, break_blocks)
        }

        fn strike_lightning(
            &mut self,
            location: Location,
            effect_only: bool,
        ) -> SdkResult<EntityId> {
            self.0.strike_lightning(location, effect_only)
        }

        fn biome(&self, pos: BlockPos) -> NamespacedKey {
            self.0.biome(pos)
        }

        fn ray_trace(
            &self,
            start: Location,
            direction: Vec3,
            max_distance: f64,
        ) -> Option<RayTraceHit> {
            self.0.ray_trace(start, direction, max_distance)
        }

        fn ray_trace_blocks(
            &self,
            start: Location,
            direction: Vec3,
            max_distance: f64,
        ) -> Option<RayTraceHit> {
            self.0.ray_trace_blocks(start, direction, max_distance)
        }

        fn with_block_entity(
            &mut self,
            pos: BlockPos,
            f: &mut dyn FnMut(&mut PersistentDataContainer),
        ) -> bool {
            self.0.with_block_entity(pos, f)
        }

        fn with_entity(&mut self, id: EntityId, f: &mut dyn FnMut(&mut dyn Entity)) -> bool {
            self.0.with_entity(id, f)
        }

        fn with_player_entity(
            &mut self,
            player: PlayerId,
            f: &mut dyn FnMut(&mut dyn Entity),
        ) -> bool {
            self.0.with_player_entity(player, f)
        }

        fn with_living_entity(
            &mut self,
            id: EntityId,
            f: &mut dyn FnMut(&mut dyn LivingEntity),
        ) -> bool {
            self.0.with_living_entity(id, f)
        }

        fn remove_entity(&mut self, id: EntityId) -> bool {
            self.0.remove_entity(id)
        }
    }

    #[test]
    fn host_without_entity_data_support_rejects_data_without_spawning() -> SdkResult<()> {
        let world_id = WorldId::new("no-data")?;
        let location = Location::at(world_id.clone(), 1.5, 64.0, 1.5);
        let mut host = ContainerlessWorld(MockWorld::new(world_id));

        match host.spawn_entity_with_data("minecraft:zombie", location.clone(), Some(vec![7])) {
            Err(SdkError::Unsupported(message)) => {
                assert_eq!(message, "entity data not supported by this host");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        assert!(host.0.entities().is_empty());

        let spawned = host.spawn_entity_with_data("minecraft:zombie", location.clone(), None)?;
        let snapshots = host.0.entities();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].id, spawned.as_u64());
        assert_eq!(snapshots[0].location, location);
        Ok(())
    }

    #[test]
    fn mock_world_round_trips_spawn_entity_data() -> SdkResult<()> {
        let world_id = WorldId::new("data")?;
        let location = Location::at(world_id.clone(), 2.5, 64.0, 2.5);
        let mut world = MockWorld::new(world_id);

        let with_data = world.spawn_entity_with_data(
            "minecraft:zombie",
            location.clone(),
            Some(vec![7, 8, 9]),
        )?;
        let mut payload = None;
        assert!(world.with_entity(with_data, &mut |entity| {
            payload = entity.persistent_data().map(<[u8]>::to_vec);
        }));
        assert_eq!(payload, Some(vec![7, 8, 9]));

        let without_data = world.spawn_entity_with_data("minecraft:pig", location, None)?;
        let mut observed = Some(Vec::new());
        assert!(world.with_entity(without_data, &mut |entity| {
            observed = entity.persistent_data().map(<[u8]>::to_vec);
        }));
        assert_eq!(observed, None);
        assert_eq!(world.entities().len(), 2);
        Ok(())
    }
}
