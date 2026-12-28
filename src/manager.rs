use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use crate::capabilities::{
    AdvancementOwner, BatchOwner, EnchantmentOwner, HostTeardownToken, LootOwner,
};
use crate::chunk_world::ChunkTicketOwner;
use crate::command::{CommandHandler, CommandOwner, CommandSpec, TabCompleter};
use crate::config::{ConfigStore, ScopedConfigStore};
use crate::custom_entity::CustomEntityOwner;
use crate::display::DisplayOwner;
use crate::effect::EffectOwner;
use crate::error::{SdkError, SdkResult};
use crate::event::{
    Cancellable, CustomPluginEvent, EventOwner, EventPriority, SubscriptionId, dispatch_event,
    dispatch_event_observe,
};
use crate::folia::{FoliaHost, FoliaOwner, FoliaSchedulerHandle};
use crate::hologram::HologramOwner;
use crate::inventory_tx::InventoryTxOwner;
use crate::level::LevelContext;
use crate::lifecycle::PluginLogger;
use crate::live_host::LiveServerHost;
use crate::network::NetworkOwner;
use crate::plugin::{
    CURRENT_API_VERSION, PluginMeta, ServiceOwner, ThreadingMode, next_owner_generation,
};
use crate::scheduler::SchedulerOwner;
use crate::server::{HOST_OWNER, PluginHost, ServerContext};
use crate::world_snapshot::SnapshotOwner;

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginState {
    Registered,
    Loaded,
    Enabled,
    Disabled,
    Failed(String),
}

/// Per-plugin view of the server; the owner name is fixed when the manager creates it.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let mut host = LiveServerHost::new();
/// let ctx = PluginContext::new(&mut host, "victim");
/// ```
pub struct PluginContext<'a> {
    server: &'a mut dyn ServerContext,
    plugin_name: &'a str,
    generation: u64,
}

impl LiveServerHost {
    /// Host-side entry point for owner-bound registration; plugins only receive contexts from the manager.
    pub fn plugin_context<'a>(&'a mut self, plugin_name: &'a str) -> PluginContext<'a> {
        PluginContext::new(self, plugin_name)
    }
}

impl<'a> PluginContext<'a> {
    pub(crate) fn new(server: &'a mut dyn ServerContext, plugin_name: &'a str) -> Self {
        Self::with_generation(server, plugin_name, next_owner_generation())
    }

    fn with_generation(
        server: &'a mut dyn ServerContext,
        plugin_name: &'a str,
        generation: u64,
    ) -> Self {
        Self {
            server,
            plugin_name,
            generation,
        }
    }

    pub const fn plugin_name(&self) -> &'a str {
        self.plugin_name
    }

    pub fn server(&mut self) -> &mut dyn ServerContext {
        self.server
    }

    /// Diagnostics only: names of the optional capabilities this host answers, derived by probing
    /// the typed accessors. Never gate behaviour on this - call
    /// [`ServerContext::batch_host`] instead.
    pub fn capabilities(&mut self) -> Vec<&'static str> {
        crate::capabilities::capabilities(&mut *self.server)
    }

    /// Per-plugin configuration: an owned view of the host-wide store whose relative paths
    /// resolve under [`data_dir`](Self::data_dir), so two plugins that both use `config.txt`
    /// cannot collide. The scoped view rejects `..`, absolute paths, NUL and empty paths before
    /// prefixing the plugin namespace; see [`ConfigStore`] for the path contract.
    pub fn config(&self) -> ScopedConfigStore<'_> {
        ScopedConfigStore::new(self.server.config(), self.plugin_name)
    }

    /// Host-wide configuration shared by every plugin; the explicit escape hatch for a
    /// deliberate cross-plugin or host-config read.
    pub fn host_config(&self) -> &dyn ConfigStore {
        self.server.config()
    }

    pub fn logger(&self) -> &dyn PluginLogger {
        self.server.logger()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.server.data_dir().join(self.plugin_name)
    }

    /// Handle whose queued submissions are withdrawn when this plugin is disabled.
    pub fn folia_handle(&self) -> FoliaSchedulerHandle {
        self.server
            .folia_handle()
            .owned_by(self.plugin_name, self.generation)
    }

    pub fn event_owner(&self) -> EventOwner<'a> {
        EventOwner::new(self.plugin_name)
    }

    pub fn service_owner(&self) -> ServiceOwner<'a> {
        ServiceOwner::new(self.plugin_name)
    }

    pub fn folia_owner(&self) -> FoliaOwner {
        FoliaOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::scheduler_mut`];
    /// scheduling and cancellation are bound to this plugin's name.
    pub fn scheduler_owner(&self) -> SchedulerOwner {
        SchedulerOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::batch_host`] batches; a batch is bound to this plugin's
    /// name plus the region and options it opened. The token owns the name, so a command handler
    /// or a scheduled run can store it and use it after this context is gone.
    pub fn batch_owner(&self) -> BatchOwner {
        BatchOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::chunk_world_host`].
    pub fn chunk_ticket_owner(&self) -> ChunkTicketOwner {
        ChunkTicketOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::display_host`].
    pub fn display_owner(&self) -> DisplayOwner {
        DisplayOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::hologram_host`].
    pub fn hologram_owner(&self) -> HologramOwner {
        HologramOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::effect_host`].
    pub fn effect_owner(&self) -> EffectOwner {
        EffectOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::advancement_host`].
    pub fn advancement_owner(&self) -> AdvancementOwner {
        AdvancementOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::loot_host`].
    pub fn loot_owner(&self) -> LootOwner {
        LootOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::enchantment_host`].
    pub fn enchantment_owner(&self) -> EnchantmentOwner {
        EnchantmentOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::custom_entity_host`].
    pub fn custom_entity_owner(&self) -> CustomEntityOwner {
        CustomEntityOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::inventory_tx_host`].
    pub fn inventory_tx_owner(&self) -> InventoryTxOwner {
        InventoryTxOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::network_host`].
    pub fn network_owner(&self) -> NetworkOwner {
        NetworkOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Owner token for [`ServerContext::world_snapshot_host`].
    pub fn snapshot_owner(&self) -> SnapshotOwner {
        SnapshotOwner::with_generation(self.plugin_name, self.generation)
    }

    /// Registers `service` owned by this plugin.
    pub fn register_service<T: Send + Sync + 'static>(&mut self, service: Arc<T>) -> SdkResult<()> {
        let owner = ServiceOwner::new(self.plugin_name);
        self.server.services_mut().register(owner, service)
    }

    /// Owner-bound registration; there is deliberately no way to remove or replace another plugin's commands.
    pub fn register_command(
        &mut self,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        let owner = CommandOwner::new(self.plugin_name);
        self.server.register_command(owner, spec, handler)
    }

    pub fn register_command_with_completer(
        &mut self,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        let owner = CommandOwner::new(self.plugin_name);
        self.server
            .register_command_with_completer(owner, spec, handler, completer)
    }

    pub fn subscribe<E: 'static>(
        &mut self,
        priority: EventPriority,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(self.plugin_name);
        self.server
            .event_bus_mut()
            .subscribe(owner, priority, handler)
    }

    pub fn subscribe_cancellable<E: Cancellable + 'static>(
        &mut self,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(self.plugin_name);
        self.server.event_bus_mut().subscribe_cancellable(
            owner,
            priority,
            ignore_cancelled,
            handler,
        )
    }

    pub fn subscribe_level<E: 'static>(
        &mut self,
        priority: EventPriority,
        handler: impl Fn(&mut E, &mut dyn LevelContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(self.plugin_name);
        self.server
            .event_bus_mut()
            .subscribe_level(owner, priority, handler)
    }

    pub fn subscribe_level_cancellable<E: Cancellable + 'static>(
        &mut self,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn LevelContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let owner = EventOwner::new(self.plugin_name);
        self.server.event_bus_mut().subscribe_level_cancellable(
            owner,
            priority,
            ignore_cancelled,
            handler,
        )
    }

    /// Dispatches a cancellable event through the fail-closed deny path.
    pub fn dispatch<E: Cancellable + 'static>(&mut self, event: &mut E) -> SdkResult<()> {
        dispatch_event(self.server, event)
    }

    /// Dispatches a notification-only event through the containment observe path.
    pub fn dispatch_observe<E: 'static>(&mut self, event: &mut E) -> SdkResult<()> {
        dispatch_event_observe(self.server, event)
    }

    /// Publishes a custom event stamped with this plugin as its source.
    pub fn emit_custom_event(
        &mut self,
        channel: impl Into<String>,
        payload: Vec<u8>,
    ) -> SdkResult<()> {
        let mut event = CustomPluginEvent::new(channel, self.plugin_name, payload);
        dispatch_event_observe(self.server, &mut event)
    }
}

pub trait Plugin: Send + Sync {
    fn meta(&self) -> &PluginMeta;

    fn depends(&self) -> &[String] {
        &[]
    }

    fn on_load(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        Ok(())
    }

    fn on_enable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        Ok(())
    }

    fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        Ok(())
    }

    /// Optional snapshot captured before a dev reload; `None` means nothing to restore.
    fn save_state(&self) -> SdkResult<Option<Vec<u8>>> {
        Ok(None)
    }

    /// Applies a snapshot previously produced by [`Plugin::save_state`].
    fn restore_state(&mut self, _state: &[u8]) -> SdkResult<()> {
        Ok(())
    }
}

struct PluginEntry {
    plugin: Box<dyn Plugin>,
    state: PluginState,
    generation: u64,
}

struct LoadPlan {
    order: Vec<String>,
    failures: BTreeMap<String, String>,
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

#[derive(Default)]
pub struct PluginManager {
    entries: BTreeMap<String, PluginEntry>,
    enable_order: Vec<String>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plugin: Box<dyn Plugin>) -> SdkResult<()> {
        let name = plugin.meta().name.clone();
        if name == HOST_OWNER {
            return Err(SdkError::PluginError(format!(
                "plugin name '{HOST_OWNER}' is reserved for the host"
            )));
        }
        if name.is_empty() {
            return Err(SdkError::PluginError(
                "plugin name must not be empty; use a stable kebab-case name such as 'sunrise-economy'"
                    .to_owned(),
            ));
        }
        if name == "."
            || name.contains('/')
            || name.contains('\\')
            || name.contains("..")
            || name.contains('\0')
        {
            return Err(SdkError::PluginError(format!(
                "invalid plugin name '{name}': names must not be '.' or contain '/', '\\', '..' or NUL; use a stable kebab-case name such as 'sunrise-economy'"
            )));
        }
        if self.entries.contains_key(&name) {
            return Err(SdkError::PluginError(format!(
                "duplicate plugin name: {name}"
            )));
        }
        self.entries.insert(
            name,
            PluginEntry {
                plugin,
                state: PluginState::Registered,
                generation: 0,
            },
        );
        Ok(())
    }

    pub fn resolve_load_order(&self) -> SdkResult<Vec<String>> {
        let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

        for name in self.entries.keys() {
            in_degree.insert(name.as_str(), 0);
            dependents.insert(name.as_str(), Vec::new());
        }

        for (name, entry) in &self.entries {
            let mut seen_deps: BTreeSet<&str> = BTreeSet::new();

            for dep in entry.plugin.depends() {
                if !self.entries.contains_key(dep.as_str()) {
                    return Err(SdkError::PluginError(format!(
                        "plugin '{name}' depends on missing plugin '{dep}'"
                    )));
                }
                if seen_deps.insert(dep.as_str()) {
                    if let Some(list) = dependents.get_mut(dep.as_str()) {
                        list.push(name.as_str());
                    }
                    if let Some(deg) = in_degree.get_mut(name.as_str()) {
                        *deg += 1;
                    }
                }
            }
        }

        let mut ready: BTreeSet<&str> = in_degree
            .iter()
            .filter_map(|(&name, &deg)| (deg == 0).then_some(name))
            .collect();

        let mut order = Vec::with_capacity(self.entries.len());

        while !ready.is_empty() {
            let current = self.pick_ready(&ready);
            ready.remove(current);
            order.push(current.to_string());
            if let Some(children) = dependents.get(current) {
                for &child in children {
                    if let Some(deg) = in_degree.get_mut(child) {
                        *deg -= 1;
                        if *deg == 0 {
                            ready.insert(child);
                        }
                    }
                }
            }
        }

        if order.len() < self.entries.len() {
            let cycle_names: Vec<String> = in_degree
                .into_iter()
                .filter_map(|(name, deg)| (deg > 0).then_some(name.to_string()))
                .collect();
            return Err(SdkError::CycleDetected(cycle_names));
        }

        Ok(order)
    }

    fn pick_ready<'a>(&'a self, ready: &BTreeSet<&'a str>) -> &'a str {
        let preferred = ready.iter().copied().find(|name| {
            self.entries.get(*name).is_none_or(|entry| {
                entry
                    .plugin
                    .meta()
                    .soft_depends
                    .iter()
                    .all(|dep| dep.as_str() == *name || !ready.contains(dep.as_str()))
            })
        });
        match preferred {
            Some(name) => name,
            None => ready.iter().copied().next().unwrap_or_default(),
        }
    }

    /// Enables every plugin whose dependencies resolved, isolating failures instead of aborting.
    pub fn enable_all(&mut self, server: &mut dyn PluginHost) -> SdkResult<Vec<String>> {
        let plan = self.build_load_plan();
        for (name, reason) in &plan.failures {
            self.set_failed(name, reason.clone());
        }
        let mut failed = plan.failures;
        let mut enabled = Vec::with_capacity(plan.order.len());

        for name in plan.order {
            if let Some(reason) = failed.get(&name).cloned() {
                self.set_failed(&name, reason);
                continue;
            }
            if let Some(dep) = self.depends_on_failed(&name, &failed) {
                let reason = format!("dependency '{dep}' failed");
                failed.insert(name.clone(), reason.clone());
                self.set_failed(&name, reason);
                continue;
            }
            if let Err(err) = self.enable_entry(&name, server) {
                let reason = err.to_string();
                Self::cleanup_plugin(server, &name);
                failed.insert(name.clone(), reason.clone());
                self.set_failed(&name, reason);
                continue;
            }
            enabled.push(name);
        }

        Ok(enabled)
    }

    /// Enables one plugin after its dependencies are enabled; a failure rolls back its registrations.
    pub fn enable_plugin(&mut self, name: &str, server: &mut dyn PluginHost) -> SdkResult<()> {
        if !self.entries.contains_key(name) {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        }
        if self.state(name) == Some(&PluginState::Enabled) {
            return Ok(());
        }
        let plan = self.build_load_plan();
        if let Some(reason) = plan.failures.get(name).cloned() {
            self.set_failed(name, reason.clone());
            return Err(SdkError::PluginError(reason));
        }

        let depends: Vec<String> = self
            .entries
            .get(name)
            .map(|entry| entry.plugin.depends().to_vec())
            .unwrap_or_default();
        for dep in depends {
            if self.state(&dep) != Some(&PluginState::Enabled) {
                let reason = format!("dependency '{dep}' is not enabled");
                self.set_failed(name, reason.clone());
                return Err(SdkError::PluginError(reason));
            }
        }

        if let Err(err) = self.enable_entry(name, server) {
            let reason = err.to_string();
            Self::cleanup_plugin(server, name);
            self.set_failed(name, reason);
            return Err(err);
        }
        Ok(())
    }

    pub fn disable_plugin(&mut self, name: &str, server: &mut dyn PluginHost) -> SdkResult<()> {
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };
        if matches!(entry.state, PluginState::Disabled | PluginState::Registered) {
            Self::cleanup_plugin(server, name);
            self.enable_order.retain(|n| n != name);
            return Ok(());
        }
        let generation = entry.generation;

        let result = {
            let mut ctx = PluginContext::with_generation(server, name, generation);
            catch_unwind(AssertUnwindSafe(|| entry.plugin.on_disable(&mut ctx)))
        };
        Self::cleanup_plugin(server, name);
        self.enable_order.retain(|n| n != name);

        let outcome = match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(err),
            Err(payload) => Err(SdkError::PluginError(format!(
                "plugin '{name}' panicked in on_disable: {}",
                panic_message(payload)
            ))),
        };

        match outcome {
            Ok(()) => {
                entry.state = PluginState::Disabled;
                Ok(())
            }
            Err(err) => {
                entry.state = PluginState::Failed(err.to_string());
                Err(err)
            }
        }
    }

    /// Dev-reload: snapshot, disable, re-enable, then restore the snapshot.
    pub fn reload_plugin(&mut self, name: &str, server: &mut dyn PluginHost) -> SdkResult<()> {
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };

        let saved = match catch_unwind(AssertUnwindSafe(|| entry.plugin.save_state())) {
            Ok(result) => result?,
            Err(payload) => {
                return Err(SdkError::PluginError(format!(
                    "plugin '{name}' panicked in save_state: {}",
                    panic_message(payload)
                )));
            }
        };

        self.disable_plugin(name, server)?;
        self.enable_plugin(name, server)?;

        let Some(state) = saved else {
            return Ok(());
        };
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };
        match catch_unwind(AssertUnwindSafe(|| entry.plugin.restore_state(&state))) {
            Ok(result) => result,
            Err(payload) => Err(SdkError::PluginError(format!(
                "plugin '{name}' panicked in restore_state: {}",
                panic_message(payload)
            ))),
        }
    }

    pub fn disable_all(&mut self, server: &mut dyn PluginHost) -> SdkResult<()> {
        let to_disable: Vec<String> = self.enable_order.iter().rev().cloned().collect();
        let mut first_err: Option<SdkError> = None;

        for name in to_disable {
            if self.state(&name) == Some(&PluginState::Enabled)
                && let Err(err) = self.disable_plugin(&name, server)
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }

        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn enable_entry(&mut self, name: &str, server: &mut dyn PluginHost) -> SdkResult<()> {
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };

        match entry.plugin.meta().api_version {
            Some(required) if required.is_compatible_with(CURRENT_API_VERSION) => {}
            Some(required) => {
                return Err(SdkError::PluginError(format!(
                    "plugin '{name}' requires API {}.{}, host provides {}.{}",
                    required.major,
                    required.minor,
                    CURRENT_API_VERSION.major,
                    CURRENT_API_VERSION.minor
                )));
            }
            None => {
                return Err(SdkError::PluginError(format!(
                    "'{name}' does not declare an api_version; add .with_api_version(ApiVersion::new({}, 0)) to its PluginMeta",
                    CURRENT_API_VERSION.major
                )));
            }
        }

        let generation = next_owner_generation();
        entry.generation = generation;
        let load = {
            let mut ctx = PluginContext::with_generation(server, name, generation);
            catch_unwind(AssertUnwindSafe(|| entry.plugin.on_load(&mut ctx)))
        };
        match load {
            Ok(Ok(())) => entry.state = PluginState::Loaded,
            Ok(Err(err)) => return Err(err),
            Err(payload) => {
                return Err(SdkError::PluginError(format!(
                    "plugin '{name}' panicked in on_load: {}",
                    panic_message(payload)
                )));
            }
        }

        let enable = {
            let mut ctx = PluginContext::with_generation(server, name, generation);
            catch_unwind(AssertUnwindSafe(|| entry.plugin.on_enable(&mut ctx)))
        };
        match enable {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(err),
            Err(payload) => {
                return Err(SdkError::PluginError(format!(
                    "plugin '{name}' panicked in on_enable: {}",
                    panic_message(payload)
                )));
            }
        }

        entry.state = PluginState::Enabled;
        self.enable_order.push(name.to_owned());
        Ok(())
    }

    /// Ordered, idempotent teardown for one plugin; revokes every generation of its tokens.
    pub fn cleanup_plugin(server: &mut dyn PluginHost, name: &str) {
        // 1. listeners
        let _ = catch_unwind(AssertUnwindSafe(|| {
            server
                .event_bus_mut()
                .unsubscribe_plugin(EventOwner::new(name));
        }));
        // 2. services
        let _ = catch_unwind(AssertUnwindSafe(|| {
            server.services_mut().unregister_plugin(name);
        }));
        // 3. scheduler and Folia tasks
        let _ = catch_unwind(AssertUnwindSafe(|| {
            server.cancel_plugin_tasks(name);
            FoliaHost::cancel_plugin(server, name);
        }));
        // 4. open batches
        if let Some(batches) = server.batch_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                batches.revoke_plugin_batches(&HostTeardownToken::new(), name)
            }));
        }
        // 5. chunk tickets and pregen jobs
        if let Some(chunks) = server.chunk_world_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                chunks.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 6. display objects
        if let Some(display) = server.display_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                display.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 7. hologram TextDisplays
        if let Some(holograms) = server.hologram_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                holograms.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 8. plugin effects
        if let Some(effects) = server.effect_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                effects.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 9. custom entities
        if let Some(entities) = server.custom_entity_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                entities.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 10. plugin advancements
        if let Some(advancements) = server.advancement_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                advancements.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 11. generated loot
        if let Some(loot) = server.loot_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                loot.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 12. plugin enchantments
        if let Some(enchantments) = server.enchantment_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                enchantments.cleanup_plugin(&HostTeardownToken::new(), name)
            }));
        }
        // 13. open inventory transactions
        if let Some(txs) = server.inventory_tx_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                txs.abort_plugin_transactions(&HostTeardownToken::new(), name)
            }));
        }
        // 14. plugin network channels and commands
        if let Some(network) = server.network_host() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                network.unregister_plugin_channels(&HostTeardownToken::new(), name)
            }));
        }
        let _ = catch_unwind(AssertUnwindSafe(|| {
            server.commands_mut().unregister_plugin(name);
        }));
        server.revoke_plugin_generations(name);
    }

    fn set_failed(&mut self, name: &str, reason: String) {
        if let Some(entry) = self.entries.get_mut(name) {
            entry.state = PluginState::Failed(reason);
        }
    }

    fn depends_on_failed(&self, name: &str, failed: &BTreeMap<String, String>) -> Option<String> {
        self.entries.get(name).and_then(|entry| {
            entry
                .plugin
                .depends()
                .iter()
                .find(|dep| failed.contains_key(dep.as_str()))
                .cloned()
        })
    }

    fn build_load_plan(&self) -> LoadPlan {
        let mut failures = BTreeMap::new();
        for (name, entry) in &self.entries {
            for dep in entry.plugin.depends() {
                if !self.entries.contains_key(dep.as_str()) {
                    failures.insert(name.clone(), format!("depends on missing plugin '{dep}'"));
                }
            }
        }

        loop {
            let mut changed = false;
            for (name, entry) in &self.entries {
                if failures.contains_key(name) {
                    continue;
                }
                if let Some(dep) = entry
                    .plugin
                    .depends()
                    .iter()
                    .find(|dep| failures.contains_key(dep.as_str()))
                {
                    failures.insert(name.clone(), format!("dependency '{dep}' failed"));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for name in self.entries.keys() {
            if failures.contains_key(name) {
                continue;
            }
            in_degree.insert(name.as_str(), 0);
            dependents.insert(name.as_str(), Vec::new());
        }
        for (name, entry) in &self.entries {
            if failures.contains_key(name) {
                continue;
            }
            let mut seen_deps: BTreeSet<&str> = BTreeSet::new();
            for dep in entry.plugin.depends() {
                if failures.contains_key(dep.as_str()) || !seen_deps.insert(dep.as_str()) {
                    continue;
                }
                if let Some(list) = dependents.get_mut(dep.as_str()) {
                    list.push(name.as_str());
                }
                if let Some(deg) = in_degree.get_mut(name.as_str()) {
                    *deg += 1;
                }
            }
        }

        let mut ready: BTreeSet<&str> = in_degree
            .iter()
            .filter_map(|(&name, &deg)| (deg == 0).then_some(name))
            .collect();
        let mut order = Vec::with_capacity(in_degree.len());
        while !ready.is_empty() {
            let current = self.pick_ready(&ready);
            ready.remove(current);
            order.push(current.to_string());
            if let Some(children) = dependents.get(current) {
                for &child in children {
                    if let Some(deg) = in_degree.get_mut(child) {
                        *deg -= 1;
                        if *deg == 0 {
                            ready.insert(child);
                        }
                    }
                }
            }
        }

        if order.len() < in_degree.len() {
            for (name, degree) in &in_degree {
                if *degree > 0 {
                    failures
                        .entry((*name).to_string())
                        .or_insert_with(|| "dependency cycle detected".to_owned());
                }
            }
        }

        LoadPlan { order, failures }
    }

    pub fn state(&self, name: &str) -> Option<&PluginState> {
        self.entries.get(name).map(|entry| &entry.state)
    }

    pub fn enabled_plugins(&self) -> Vec<&str> {
        self.enable_order
            .iter()
            .filter(|name| {
                self.entries
                    .get(name.as_str())
                    .is_some_and(|entry| entry.state == PluginState::Enabled)
            })
            .map(String::as_str)
            .collect()
    }

    /// Declared threading preference for a registered plugin, `None` if it is unknown.
    pub fn threading_mode(&self, name: &str) -> Option<ThreadingMode> {
        self.entries
            .get(name)
            .map(|entry| entry.plugin.meta().threading)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::entity::EntityId;
    use crate::identity::WorldId;
    use crate::live_host::LiveServerHost;
    use crate::plugin::CommandResult;
    use crate::plugin::{ApiVersion, ThreadingMode};
    use crate::scheduler::TaskSchedule;
    use crate::spatial::ChunkPos;

    struct DemoEvent {
        hits: u32,
    }

    struct RecordingPlugin {
        meta: PluginMeta,
        depends: Vec<String>,
        log: Arc<Mutex<Vec<String>>>,
        register_hooks: bool,
    }

    impl RecordingPlugin {
        fn new(
            name: &str,
            depends: &[&str],
            soft_depends: &[&str],
            log: Arc<Mutex<Vec<String>>>,
        ) -> Self {
            Self {
                meta: PluginMeta {
                    name: name.to_string(),
                    version: "1.0.0".to_string(),
                    authors: Vec::new(),
                    soft_depends: soft_depends.iter().map(|s| (*s).to_string()).collect(),
                    threading: ThreadingMode::Serialized,
                    api_version: Some(ApiVersion::new(8, 0)),
                },
                depends: depends.iter().map(|s| (*s).to_string()).collect(),
                log,
                register_hooks: false,
            }
        }

        fn with_hooks(mut self) -> Self {
            self.register_hooks = true;
            self
        }

        fn requiring_api(mut self, api_version: ApiVersion) -> Self {
            self.meta = self.meta.with_api_version(api_version);
            self
        }

        fn without_api_version(mut self) -> Self {
            self.meta.api_version = None;
            self
        }

        fn with_threading(mut self, threading: ThreadingMode) -> Self {
            self.meta = self.meta.with_threading(threading);
            self
        }
    }

    impl Plugin for RecordingPlugin {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn depends(&self) -> &[String] {
            &self.depends
        }

        fn on_load(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push(format!("{}:load", ctx.plugin_name()));
            }
            Ok(())
        }

        fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push(format!("{}:enable", ctx.plugin_name()));
            }
            if self.register_hooks {
                let name = ctx.plugin_name().to_string();
                let owner = ctx.folia_owner();
                ctx.subscribe(EventPriority::Normal, |e: &mut DemoEvent, _| {
                    e.hits += 1;
                });
                ctx.server()
                    .global_scheduler_mut()
                    .run_delayed(&owner, 5, Box::new(|_| {}))?;
                ctx.register_command(
                    CommandSpec::new(name.as_str()),
                    Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
                )?;
            }
            Ok(())
        }

        fn on_disable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push(format!("{}:disable", ctx.plugin_name()));
            }
            Ok(())
        }
    }

    #[test]
    fn host_owner_name_is_reserved_for_the_host() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        let result = manager.register(Box::new(RecordingPlugin::new(
            HOST_OWNER,
            &[],
            &[],
            Arc::clone(&log),
        )));
        assert!(matches!(
            result,
            Err(SdkError::PluginError(message)) if message.contains("reserved")
        ));
        assert!(manager.enabled_plugins().is_empty());
    }

    #[test]
    fn register_rejects_unsafe_plugin_names() {
        let log = Arc::new(Mutex::new(Vec::new()));
        for (name, expected) in [
            ("", "plugin name must not be empty"),
            ("sunrise/evil", "invalid plugin name"),
            ("sunrise\\evil", "invalid plugin name"),
            ("../escape", "invalid plugin name"),
            ("sunrise\0evil", "invalid plugin name"),
            ("a..b", "invalid plugin name"),
            (".", "invalid plugin name"),
        ] {
            let mut manager = PluginManager::new();
            let result = manager.register(Box::new(RecordingPlugin::new(
                name,
                &[],
                &[],
                Arc::clone(&log),
            )));
            let Err(SdkError::PluginError(message)) = result else {
                panic!("plugin name {name:?} must be rejected");
            };
            assert!(
                message.contains(expected),
                "unexpected message for {name:?}: {message}"
            );
            assert!(
                message.contains("kebab-case"),
                "error must tell the plugin author what to do: {message}"
            );
            assert!(
                manager
                    .resolve_load_order()
                    .is_ok_and(|order| order.is_empty()),
                "a rejected plugin must not be registered"
            );
        }
    }

    #[test]
    fn enable_and_disable_order_and_cleanup() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            RecordingPlugin::new("core", &[], &[], Arc::clone(&log)).with_hooks(),
        ))?;
        manager.register(Box::new(RecordingPlugin::new(
            "addon",
            &["core"],
            &[],
            Arc::clone(&log),
        )))?;

        let mut host = LiveServerHost::new();
        let enabled = manager.enable_all(&mut host)?;
        assert_eq!(enabled, vec!["core", "addon"]);
        assert_eq!(manager.enabled_plugins(), vec!["core", "addon"]);
        assert_eq!(host.event_bus().listener_count_for::<DemoEvent>(), 1);

        let mut ev = DemoEvent { hits: 0 };
        dispatch_event_observe(&mut host, &mut ev)?;
        assert_eq!(ev.hits, 1);
        assert_eq!(host.commands().command_count(), 1);

        let world = WorldId::new("overworld")?;
        let global_id = host.global_scheduler_mut().run_delayed(
            &FoliaOwner::new("core"),
            5,
            Box::new(|_| {}),
        )?;
        let region_id = host.region_scheduler_mut().run_delayed(
            &FoliaOwner::new("core"),
            world,
            ChunkPos::new(0, 0),
            5,
            Box::new(|_| {}),
        )?;
        let entity_id = host.entity_scheduler_mut().run_delayed(
            &FoliaOwner::new("core"),
            EntityId::new(9),
            5,
            Box::new(|_| {}),
            None,
        )?;
        let async_id = host
            .async_scheduler_mut()
            .run_now(&FoliaOwner::new("core"), Box::new(|_scheduler| {}))?;
        let scheduler_id = host.scheduler_mut().schedule_without_server(
            &SchedulerOwner::new("core"),
            TaskSchedule::Immediate,
            Box::new(|_| {}),
        )?;

        manager.disable_all(&mut host)?;
        assert_eq!(host.event_bus().listener_count_for::<DemoEvent>(), 0);
        assert_eq!(host.commands().command_count(), 0);
        for id in [global_id, region_id, entity_id, async_id] {
            assert_eq!(host.folia().task_state(id), None);
        }
        assert!(!host.scheduler_mut().is_scheduled(scheduler_id));
        assert_eq!(manager.state("core"), Some(&PluginState::Disabled));
        assert_eq!(manager.state("addon"), Some(&PluginState::Disabled));

        let recorded = log.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(
            recorded,
            vec![
                "core:load",
                "core:enable",
                "addon:load",
                "addon:enable",
                "addon:disable",
                "core:disable",
            ]
        );
        Ok(())
    }

    #[test]
    fn disabling_a_plugin_keeps_other_plugin_commands_registered() -> SdkResult<()> {
        let mut manager = PluginManager::new();
        for name in ["economy", "rogue"] {
            manager.register(Box::new(
                RecordingPlugin::new(name, &[], &[], Arc::new(Mutex::new(Vec::new()))).with_hooks(),
            ))?;
        }

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        assert_eq!(host.commands().command_count(), 2);

        manager.disable_plugin("rogue", &mut host)?;
        assert_eq!(host.commands().command_count(), 1);

        let mut target = LiveServerHost::new();
        let mut sink = crate::actor::VecMessageSink::new();
        let actor = crate::actor::CommandActor::console();
        assert_eq!(
            host.commands()
                .dispatch(&actor, &mut target, "/economy", &mut sink),
            Ok(CommandResult::Ok(None))
        );
        assert_eq!(
            host.commands()
                .dispatch(&actor, &mut target, "/rogue", &mut sink),
            Err(SdkError::CommandNotFound("rogue".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn plugin_context_exposes_config_logger_and_data_dir() -> SdkResult<()> {
        struct EnvPlugin {
            meta: PluginMeta,
        }

        impl Plugin for EnvPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                assert_eq!(ctx.data_dir(), Path::new("plugins").join(&self.meta.name));
                assert_eq!(ctx.config().namespace(), self.meta.name.as_str());
                ctx.logger().info(&self.meta.name, "enabled");
                ctx.config().save_raw("settings.toml", "enabled = true")?;
                assert_eq!(
                    ctx.config().load_raw("settings.toml")?.as_deref(),
                    Some("enabled = true")
                );
                Ok(())
            }
        }

        let mut manager = PluginManager::new();
        manager.register(Box::new(EnvPlugin {
            meta: PluginMeta::new("env", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        // The host store is rooted at the plugins directory; the plugin scope is its name.
        assert_eq!(
            host.server()
                .config()
                .load_raw("env/settings.toml")?
                .as_deref(),
            Some("enabled = true")
        );
        assert_eq!(host.server().config().load_raw("settings.toml")?, None);
        assert_eq!(
            host.server().logger().entries(),
            vec![crate::lifecycle::LogEntry {
                level: crate::lifecycle::LogLevel::Info,
                plugin: "env".to_owned(),
                message: "enabled".to_owned(),
            }]
        );
        Ok(())
    }

    #[test]
    fn plugin_config_is_isolated_per_plugin() -> SdkResult<()> {
        struct ConfigPlugin {
            meta: PluginMeta,
            contents: &'static str,
            seen: Arc<Mutex<Option<String>>>,
        }

        impl Plugin for ConfigPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                let config = ctx.config();
                config.save_raw("config.txt", self.contents)?;
                let read_back = config.load_raw("config.txt")?;
                if let Ok(mut slot) = self.seen.lock() {
                    *slot = read_back;
                }
                Ok(())
            }
        }

        let alpha_seen = Arc::new(Mutex::new(None));
        let beta_seen = Arc::new(Mutex::new(None));

        let mut manager = PluginManager::new();
        manager.register(Box::new(ConfigPlugin {
            meta: PluginMeta::new("alpha", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            contents: "who = \"alpha\"\n",
            seen: Arc::clone(&alpha_seen),
        }))?;
        manager.register(Box::new(ConfigPlugin {
            meta: PluginMeta::new("beta", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            contents: "who = \"beta\"\n",
            seen: Arc::clone(&beta_seen),
        }))?;

        let mut host = LiveServerHost::new();
        assert_eq!(manager.enable_all(&mut host)?, vec!["alpha", "beta"]);

        assert_eq!(
            alpha_seen
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default()
                .as_deref(),
            Some("who = \"alpha\"\n")
        );
        assert_eq!(
            beta_seen
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default()
                .as_deref(),
            Some("who = \"beta\"\n")
        );

        // Same file name, different plugin scopes: no collision in the single host store.
        assert_eq!(
            host.server()
                .config()
                .load_raw("alpha/config.txt")?
                .as_deref(),
            Some("who = \"alpha\"\n")
        );
        assert_eq!(
            host.server()
                .config()
                .load_raw("beta/config.txt")?
                .as_deref(),
            Some("who = \"beta\"\n")
        );
        assert_eq!(host.server().config().load_raw("config.txt")?, None);
        Ok(())
    }

    #[test]
    fn host_config_remains_the_shared_escape_hatch() -> SdkResult<()> {
        struct SharedPlugin {
            meta: PluginMeta,
            observed: Arc<Mutex<(Option<String>, Option<String>)>>,
        }

        impl Plugin for SharedPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                ctx.config()
                    .save_raw("config.txt", "scope = \"plugin\"\n")?;
                ctx.host_config()
                    .save_raw("host.txt", "scope = \"host\"\n")?;

                let plugin_view = ctx.config().load_raw("host.txt")?;
                let host_view = ctx.host_config().load_raw("host.txt")?;
                if let Ok(mut slot) = self.observed.lock() {
                    *slot = (plugin_view, host_view);
                }
                assert_eq!(ctx.host_config().load_raw("config.txt")?, None);
                Ok(())
            }
        }

        let observed: Arc<Mutex<(Option<String>, Option<String>)>> =
            Arc::new(Mutex::new((None, None)));
        let mut manager = PluginManager::new();
        manager.register(Box::new(SharedPlugin {
            meta: PluginMeta::new("shared", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            observed: Arc::clone(&observed),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        let (plugin_view, host_view) = observed
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        assert_eq!(plugin_view, None);
        assert_eq!(host_view.as_deref(), Some("scope = \"host\"\n"));

        assert_eq!(
            host.server().config().load_raw("host.txt")?,
            Some("scope = \"host\"\n".to_owned())
        );
        assert_eq!(host.server().config().load_raw("config.txt")?, None);
        assert_eq!(
            host.server()
                .config()
                .load_raw("shared/config.txt")?
                .as_deref(),
            Some("scope = \"plugin\"\n")
        );
        Ok(())
    }

    #[test]
    fn scoped_config_works_with_load_or_default_helper() -> SdkResult<()> {
        struct HelperPlugin {
            meta: PluginMeta,
            greeting: Arc<Mutex<Option<String>>>,
        }

        impl Plugin for HelperPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                let raw = crate::config::load_or_default_raw(
                    &ctx.config(),
                    "config.txt",
                    "hello = \"default\"\n",
                )?;
                if let Ok(mut slot) = self.greeting.lock() {
                    *slot = Some(raw);
                }
                Ok(())
            }
        }

        let greeting = Arc::new(Mutex::new(None));
        let mut manager = PluginManager::new();
        manager.register(Box::new(HelperPlugin {
            meta: PluginMeta::new("helper", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            greeting: Arc::clone(&greeting),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        assert_eq!(
            greeting
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default()
                .as_deref(),
            Some("hello = \"default\"\n")
        );
        assert_eq!(
            host.server()
                .config()
                .load_raw("helper/config.txt")?
                .as_deref(),
            Some("hello = \"default\"\n")
        );
        Ok(())
    }

    #[test]
    fn unversioned_plugin_is_refused_with_the_fix_line() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            RecordingPlugin::new("legacy", &[], &[], Arc::clone(&log)).without_api_version(),
        ))?;

        let mut host = LiveServerHost::new();
        assert!(manager.enable_all(&mut host)?.is_empty());
        assert_eq!(
            manager.state("legacy"),
            Some(&PluginState::Failed(
                "plugin error: 'legacy' does not declare an api_version; add .with_api_version(ApiVersion::new(8, 0)) to its PluginMeta"
                    .to_owned()
            ))
        );
        assert!(
            log.lock()
                .map(|guard| guard.clone())
                .unwrap_or_default()
                .is_empty(),
            "a refused plugin must not reach on_enable"
        );

        let mut host = LiveServerHost::new();
        assert!(matches!(
            manager.enable_plugin("legacy", &mut host),
            Err(SdkError::PluginError(message))
                if message.contains("with_api_version(ApiVersion::new(8, 0))")
        ));
        Ok(())
    }

    #[test]
    fn host_rejects_6x_plugins_and_accepts_8_0() -> SdkResult<()> {
        assert_eq!(CURRENT_API_VERSION, ApiVersion::new(8, 0));

        let mut manager = PluginManager::new();
        manager.register(Box::new(
            RecordingPlugin::new("legacy", &[], &[], Arc::new(Mutex::new(Vec::new())))
                .requiring_api(ApiVersion::new(6, 0)),
        ))?;
        manager.register(Box::new(
            RecordingPlugin::new("current", &[], &[], Arc::new(Mutex::new(Vec::new())))
                .requiring_api(ApiVersion::new(8, 0)),
        ))?;

        let mut host = LiveServerHost::new();
        assert_eq!(manager.enable_all(&mut host)?, vec!["current"]);
        assert_eq!(manager.state("current"), Some(&PluginState::Enabled));
        let Some(PluginState::Failed(reason)) = manager.state("legacy") else {
            return Err(SdkError::PluginError(
                "a 6.0 plugin must be refused on an 8.0 host".to_owned(),
            ));
        };
        assert!(reason.contains("requires API 6.0"));
        assert!(reason.contains("host provides 8.0"));
        Ok(())
    }

    #[test]
    fn disabling_a_plugin_drops_its_queued_folia_submissions() -> SdkResult<()> {
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::folia::FoliaTaskTarget;

        struct SubmitPlugin {
            meta: PluginMeta,
            hits: Arc<AtomicU32>,
        }

        impl Plugin for SubmitPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                let hits = Arc::clone(&self.hits);
                ctx.folia_handle().submit(
                    FoliaTaskTarget::Global,
                    Box::new(move |_ctx| {
                        hits.fetch_add(1, Ordering::SeqCst);
                    }),
                )?;
                Ok(())
            }
        }

        let retired_hits = Arc::new(AtomicU32::new(0));
        let sibling_hits = Arc::new(AtomicU32::new(0));
        let mut manager = PluginManager::new();
        manager.register(Box::new(SubmitPlugin {
            meta: PluginMeta::new("retired", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            hits: Arc::clone(&retired_hits),
        }))?;
        manager.register(Box::new(SubmitPlugin {
            meta: PluginMeta::new("sibling", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            hits: Arc::clone(&sibling_hits),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        assert_eq!(host.folia().folia_handle().pending_len(), 2);

        manager.disable_plugin("retired", &mut host)?;
        assert_eq!(host.folia().folia_handle().pending_len(), 1);

        host.advance_folia(2);
        assert_eq!(retired_hits.load(Ordering::SeqCst), 0);
        assert_eq!(sibling_hits.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn captured_folia_handle_rejects_submissions_after_disable_and_reload() -> SdkResult<()> {
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::error::ScheduleError;
        use crate::folia::{FoliaSchedulerHandle, FoliaTaskTarget};

        struct CapturePlugin {
            meta: PluginMeta,
            latest: Arc<Mutex<Option<FoliaSchedulerHandle>>>,
        }

        impl Plugin for CapturePlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
                *latest = Some(ctx.folia_handle());
                Ok(())
            }
        }

        let latest = Arc::new(Mutex::new(None));
        let mut manager = PluginManager::new();
        manager.register(Box::new(CapturePlugin {
            meta: PluginMeta::new("captured", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            latest: Arc::clone(&latest),
        }))?;

        let mut host = LiveServerHost::new();
        let hits = Arc::new(AtomicU32::new(0));
        let submit = |handle: &FoliaSchedulerHandle, hits: &Arc<AtomicU32>| {
            let task_hits = Arc::clone(hits);
            handle.submit(
                FoliaTaskTarget::Global,
                Box::new(move |_| {
                    task_hits.fetch_add(1, Ordering::SeqCst);
                }),
            )
        };

        manager.enable_plugin("captured", &mut host)?;
        let before_disable = match latest.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(handle) => handle,
            None => panic!("enable captures a handle"),
        };
        submit(&before_disable, &hits)?;

        manager.disable_plugin("captured", &mut host)?;
        assert!(matches!(
            submit(&before_disable, &hits),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));

        manager.enable_plugin("captured", &mut host)?;
        let before_reload = match latest.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(handle) => handle,
            None => panic!("re-enable captures a fresh handle"),
        };
        assert!(matches!(
            submit(&before_disable, &hits),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        submit(&before_reload, &hits)?;

        manager.reload_plugin("captured", &mut host)?;
        assert!(matches!(
            submit(&before_reload, &hits),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        let after_reload = match latest.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(handle) => handle,
            None => panic!("reload captures a fresh handle"),
        };
        submit(&after_reload, &hits)?;

        host.advance_folia(1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[test]
    fn detects_dependency_cycles() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(RecordingPlugin::new(
            "a",
            &["b"],
            &[],
            Arc::clone(&log),
        )))?;
        manager.register(Box::new(RecordingPlugin::new("b", &["a"], &[], log)))?;

        let err = manager.resolve_load_order();
        assert!(matches!(err, Err(SdkError::CycleDetected(_))));
        Ok(())
    }

    #[test]
    fn soft_depends_do_not_create_cycles() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(RecordingPlugin::new(
            "a",
            &[],
            &["b"],
            Arc::clone(&log),
        )))?;
        manager.register(Box::new(RecordingPlugin::new("b", &["a"], &[], log)))?;

        assert_eq!(manager.resolve_load_order()?, vec!["a", "b"]);
        Ok(())
    }

    struct HookPlugin {
        meta: PluginMeta,
        depends: Vec<String>,
        fail_enable: bool,
        panic_disable: bool,
    }

    impl HookPlugin {
        fn new(name: &str, depends: &[&str]) -> Self {
            Self {
                meta: PluginMeta::new(name, "1.0.0").with_api_version(ApiVersion::new(8, 0)),
                depends: depends.iter().map(|dep| (*dep).to_owned()).collect(),
                fail_enable: false,
                panic_disable: false,
            }
        }

        fn failing(mut self) -> Self {
            self.fail_enable = true;
            self
        }

        fn panicking_disable(mut self) -> Self {
            self.panic_disable = true;
            self
        }

        fn requiring(mut self, api_version: ApiVersion) -> Self {
            self.meta = self.meta.with_api_version(api_version);
            self
        }
    }

    impl Plugin for HookPlugin {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn depends(&self) -> &[String] {
            &self.depends
        }

        fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            ctx.subscribe::<DemoEvent>(EventPriority::Normal, |_event: &mut DemoEvent, _| {});
            let owner = ctx.folia_owner();
            ctx.server()
                .global_scheduler_mut()
                .run(&owner, Box::new(|_| {}))?;
            ctx.folia_handle()
                .submit(crate::folia::FoliaTaskTarget::Global, Box::new(|_| {}))?;
            ctx.register_service(Arc::new(7u8))?;
            ctx.register_command(
                CommandSpec::new(self.meta.name.as_str()),
                Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
            )?;
            if self.fail_enable {
                return Err(SdkError::PluginError("enable failed".to_owned()));
            }
            Ok(())
        }

        fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if self.panic_disable {
                panic!("disable panic");
            }
            Ok(())
        }
    }

    #[test]
    fn partial_enable_failure_cleans_registrations_and_skips_dependents() -> SdkResult<()> {
        let mut manager = PluginManager::new();
        manager.register(Box::new(HookPlugin::new("broken", &[]).failing()))?;
        manager.register(Box::new(HookPlugin::new("child", &["broken"])))?;

        let mut host = LiveServerHost::new();
        let enabled = manager.enable_all(&mut host)?;

        assert!(enabled.is_empty());
        assert!(matches!(
            manager.state("broken"),
            Some(PluginState::Failed(_))
        ));
        assert!(matches!(
            manager.state("child"),
            Some(PluginState::Failed(_))
        ));

        assert_eq!(host.commands().command_count(), 0);
        assert_eq!(host.event_bus().listener_count_for::<DemoEvent>(), 0);
        assert!(host.services().get::<u8>().is_none());
        assert!(host.folia().folia_handle().is_empty());
        assert_eq!(host.folia().task_state(crate::folia::FoliaTaskId(1)), None);
        Ok(())
    }

    #[test]
    fn load_cycles_and_missing_dependencies_do_not_abort_boot() -> SdkResult<()> {
        let mut manager = PluginManager::new();
        manager.register(Box::new(HookPlugin::new("loop-a", &["loop-b"])))?;
        manager.register(Box::new(HookPlugin::new("loop-b", &["loop-a"])))?;
        manager.register(Box::new(HookPlugin::new("orphan", &["missing"])))?;
        manager.register(Box::new(HookPlugin::new("solo", &[])))?;

        let mut host = LiveServerHost::new();
        let enabled = manager.enable_all(&mut host)?;
        assert_eq!(enabled, vec!["solo"]);
        assert!(matches!(
            manager.state("loop-a"),
            Some(PluginState::Failed(_))
        ));
        assert!(matches!(
            manager.state("loop-b"),
            Some(PluginState::Failed(_))
        ));
        assert!(matches!(
            manager.state("orphan"),
            Some(PluginState::Failed(_))
        ));
        assert_eq!(manager.state("solo"), Some(&PluginState::Enabled));
        Ok(())
    }

    #[test]
    fn panicking_on_disable_still_cleans_every_registration() -> SdkResult<()> {
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            HookPlugin::new("volatile", &[]).panicking_disable(),
        ))?;
        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        assert_eq!(host.commands().command_count(), 1);
        assert_eq!(host.event_bus().listener_count_for::<DemoEvent>(), 1);
        assert!(host.services().get::<u8>().is_some());

        assert!(manager.disable_plugin("volatile", &mut host).is_err());
        assert_eq!(host.commands().command_count(), 0);
        assert_eq!(host.event_bus().listener_count_for::<DemoEvent>(), 0);
        assert!(host.services().get::<u8>().is_none());
        assert!(host.folia().folia_handle().is_empty());
        assert!(matches!(
            manager.state("volatile"),
            Some(PluginState::Failed(_))
        ));
        Ok(())
    }

    #[test]
    fn enable_plugin_requires_enabled_dependencies() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(RecordingPlugin::new(
            "parent",
            &[],
            &[],
            Arc::clone(&log),
        )))?;
        manager.register(Box::new(RecordingPlugin::new(
            "child",
            &["parent"],
            &[],
            log,
        )))?;

        let mut host = LiveServerHost::new();
        assert!(matches!(
            manager.enable_plugin("child", &mut host),
            Err(SdkError::PluginError(_))
        ));
        assert!(matches!(
            manager.state("child"),
            Some(PluginState::Failed(_))
        ));

        manager.enable_plugin("parent", &mut host)?;
        manager.enable_plugin("child", &mut host)?;
        assert_eq!(manager.state("child"), Some(&PluginState::Enabled));
        Ok(())
    }

    #[test]
    fn incompatible_api_version_is_rejected_and_isolated() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            HookPlugin::new("future", &[]).requiring(ApiVersion::new(4, 1)),
        ))?;
        manager.register(Box::new(
            RecordingPlugin::new("compat", &[], &[], Arc::clone(&log))
                .requiring_api(ApiVersion::new(8, 0)),
        ))?;

        let mut host = LiveServerHost::new();
        let enabled = manager.enable_all(&mut host)?;
        assert_eq!(enabled, vec!["compat"]);
        let Some(PluginState::Failed(reason)) = manager.state("future") else {
            return Err(SdkError::PluginError(
                "a 4.1 plugin must be refused on an 8.0 host".to_owned(),
            ));
        };
        assert!(reason.contains("requires API 4.1"));
        assert!(reason.contains("host provides 8.0"));

        let mut manager = PluginManager::new();
        manager.register(Box::new(
            HookPlugin::new("future", &[]).requiring(ApiVersion::new(8, 1)),
        ))?;
        let mut host = LiveServerHost::new();
        assert!(matches!(
            manager.enable_plugin("future", &mut host),
            Err(SdkError::PluginError(_))
        ));
        assert!(matches!(
            manager.state("future"),
            Some(PluginState::Failed(_))
        ));
        Ok(())
    }

    struct StatefulPlugin {
        meta: PluginMeta,
        log: Arc<Mutex<Vec<String>>>,
        panic_restore: bool,
    }

    impl Plugin for StatefulPlugin {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn on_enable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push("enable".to_owned());
            }
            Ok(())
        }

        fn on_disable(&mut self, _ctx: &mut PluginContext<'_>) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push("disable".to_owned());
            }
            Ok(())
        }

        fn save_state(&self) -> SdkResult<Option<Vec<u8>>> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push("save".to_owned());
            }
            Ok(Some(b"snapshot".to_vec()))
        }

        fn restore_state(&mut self, state: &[u8]) -> SdkResult<()> {
            if let Ok(mut guard) = self.log.lock() {
                guard.push(format!("restore:{}", String::from_utf8_lossy(state)));
            }
            if self.panic_restore {
                panic!("restore panic");
            }
            Ok(())
        }
    }

    #[test]
    fn reload_plugin_saves_disables_enables_and_restores() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(StatefulPlugin {
            meta: PluginMeta::new("hot", "1.0.0")
                .with_api_version(ApiVersion::new(8, 0))
                .with_threading(ThreadingMode::Concurrent),
            log: Arc::clone(&log),
            panic_restore: false,
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        manager.reload_plugin("hot", &mut host)?;

        assert_eq!(manager.state("hot"), Some(&PluginState::Enabled));
        let recorded = log.lock().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(
            recorded,
            vec!["enable", "save", "disable", "enable", "restore:snapshot"]
        );
        Ok(())
    }

    #[test]
    fn reload_plugin_contains_a_panicking_restore() -> SdkResult<()> {
        let mut manager = PluginManager::new();
        manager.register(Box::new(StatefulPlugin {
            meta: PluginMeta::new("volatile", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            log: Arc::new(Mutex::new(Vec::new())),
            panic_restore: true,
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;
        let err = manager.reload_plugin("volatile", &mut host);
        assert!(matches!(err, Err(SdkError::PluginError(_))));
        assert_eq!(manager.state("volatile"), Some(&PluginState::Enabled));
        Ok(())
    }

    #[test]
    fn custom_events_are_stamped_with_source_plugin() -> SdkResult<()> {
        struct EmitterPlugin {
            meta: PluginMeta,
            received: Arc<Mutex<Vec<CustomPluginEvent>>>,
        }

        impl Plugin for EmitterPlugin {
            fn meta(&self) -> &PluginMeta {
                &self.meta
            }

            fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
                let received = Arc::clone(&self.received);
                ctx.subscribe::<CustomPluginEvent>(EventPriority::Normal, move |event, _| {
                    if let Ok(mut guard) = received.lock() {
                        guard.push(event.clone());
                    }
                });
                ctx.emit_custom_event("trade:completed", vec![7, 8, 9])
            }
        }

        let received = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(EmitterPlugin {
            meta: PluginMeta::new("emitter", "1.0.0").with_api_version(ApiVersion::new(8, 0)),
            received: Arc::clone(&received),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        let events = received
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        assert_eq!(events.len(), 1);
        let Some(event) = events.first() else {
            return Err(SdkError::PluginError("missing custom event".to_owned()));
        };
        assert_eq!(event.channel(), "trade:completed");
        assert_eq!(event.source_plugin(), "emitter");
        assert_eq!(event.payload(), &[7, 8, 9]);
        Ok(())
    }

    #[test]
    fn threading_mode_reports_declared_preference() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(RecordingPlugin::new(
            "serial",
            &[],
            &[],
            Arc::clone(&log),
        )))?;
        manager.register(Box::new(
            RecordingPlugin::new("concurrent", &[], &[], log)
                .with_threading(ThreadingMode::Concurrent),
        ))?;

        assert_eq!(
            manager.threading_mode("serial"),
            Some(ThreadingMode::Serialized)
        );
        assert_eq!(
            manager.threading_mode("concurrent"),
            Some(ThreadingMode::Concurrent)
        );
        assert_eq!(manager.threading_mode("missing"), None);
        Ok(())
    }
    #[test]
    fn cleanup_plugin_contains_early_and_capability_panics_and_revokes_generations() {
        use crate::advancement::{
            AdvancementHandle, AdvancementHost, AdvancementOwner, AdvancementRequest,
        };
        use crate::capabilities::BatchHost;
        use crate::command::CommandDispatcher;
        use crate::component::Component;
        use crate::config::ConfigStore;
        use crate::event::EventBus;
        use crate::feedback::FeedbackSink;
        use crate::folia::{
            AsyncScheduler, EntityScheduler, FoliaSchedulerHandle, GlobalRegionScheduler,
            RegionScheduler,
        };
        use crate::identity::{PlayerId, PlayerRef, WorldId};
        use crate::lifecycle::PluginLogger;
        use crate::pdc::NamespacedKey;
        use crate::permission::PermissionProvider;
        use crate::player::{OfflinePlayer, Player};
        use crate::plugin::ServiceRegistry;
        use crate::progression::AdvancementProgress;
        use crate::recipe::RecipeRegistry;
        use crate::scoreboard::Scoreboard;
        use crate::server::{CommandHost, DynScheduler, ServerContext};
        use crate::world::World;

        struct PanicAdvancement;

        impl AdvancementHost for PanicAdvancement {
            fn award_advancement(
                &mut self,
                _owner: &AdvancementOwner,
                _request: AdvancementRequest,
            ) -> SdkResult<AdvancementHandle> {
                unimplemented!()
            }

            fn revoke_advancement(
                &mut self,
                _owner: &AdvancementOwner,
                _handle: AdvancementHandle,
            ) -> SdkResult<bool> {
                unimplemented!()
            }

            fn advancement_progress(
                &self,
                _owner: &AdvancementOwner,
                _player: PlayerId,
                _advancement: &NamespacedKey,
            ) -> Option<AdvancementProgress> {
                unimplemented!()
            }

            fn advancement_count(&self, _owner: &AdvancementOwner) -> usize {
                unimplemented!()
            }

            fn cleanup_plugin(&mut self, _token: &HostTeardownToken, _plugin: &str) -> usize {
                panic!("host teardown panic");
            }
        }

        struct PanicHost {
            event_bus: EventBus,
            services: ServiceRegistry,
            commands: CommandDispatcher,
            advancement: PanicAdvancement,
            revoked: Option<String>,
        }

        impl CommandHost for PanicHost {
            fn commands_mut(&mut self) -> &mut CommandDispatcher {
                &mut self.commands
            }
        }

        impl FoliaHost for PanicHost {
            fn cancel_plugin(&mut self, _plugin: &str) -> usize {
                0
            }
        }

        impl PluginHost for PanicHost {
            fn cancel_plugin_tasks(&mut self, _name: &str) -> usize {
                panic!("task teardown panic");
            }

            fn revoke_plugin_generations(&mut self, name: &str) {
                self.revoked = Some(name.to_owned());
            }
        }

        impl ServerContext for PanicHost {
            fn batch_host(&mut self) -> Option<&mut dyn BatchHost> {
                None
            }

            fn chunk_world_host(&mut self) -> Option<&mut dyn crate::chunk_world::ChunkWorldHost> {
                None
            }

            fn display_host(&mut self) -> Option<&mut dyn crate::display::DisplayHost> {
                None
            }

            fn inventory_tx_host(
                &mut self,
            ) -> Option<&mut dyn crate::inventory_tx::InventoryTxHost> {
                None
            }

            fn network_host(&mut self) -> Option<&mut dyn crate::network::NetworkHost> {
                None
            }

            fn custom_entity_host(
                &mut self,
            ) -> Option<&mut dyn crate::custom_entity::CustomEntityHost> {
                None
            }

            fn effect_host(&mut self) -> Option<&mut dyn crate::effect::EffectHost> {
                None
            }

            fn hologram_host(&mut self) -> Option<&mut dyn crate::hologram::HologramHost> {
                None
            }

            fn advancement_host(&mut self) -> Option<&mut dyn AdvancementHost> {
                Some(&mut self.advancement)
            }

            fn loot_host(&mut self) -> Option<&mut dyn crate::loot::LootHost> {
                None
            }

            fn enchantment_host(&mut self) -> Option<&mut dyn crate::enchantment::EnchantmentHost> {
                None
            }

            fn player_by_entity(&self, _id: EntityId) -> Option<PlayerId> {
                None
            }

            fn is_primary_thread(&self) -> bool {
                true
            }

            fn tick_phase(&self) -> crate::server::TickPhase {
                crate::server::TickPhase::Idle
            }

            fn with_world(&mut self, _id: &WorldId, _f: &mut dyn FnMut(&mut dyn World)) -> bool {
                false
            }

            fn world_ids(&self) -> Vec<WorldId> {
                Vec::new()
            }

            fn online_players(&self) -> Vec<PlayerRef> {
                Vec::new()
            }

            fn with_player(&mut self, _id: PlayerId, _f: &mut dyn FnMut(&mut dyn Player)) -> bool {
                false
            }

            fn player_by_name(&self, _name: &str) -> Option<PlayerId> {
                None
            }

            fn online_player_ids(&self) -> Vec<PlayerId> {
                Vec::new()
            }

            fn offline_player(&self, _id: PlayerId) -> Option<&dyn OfflinePlayer> {
                None
            }

            fn offline_player_by_name(&self, _name: &str) -> Option<&dyn OfflinePlayer> {
                None
            }

            fn broadcast(&mut self, _msg: &Component) {}

            fn feedback_mut(&mut self) -> &mut dyn FeedbackSink {
                unimplemented!()
            }

            fn permissions(&self) -> &dyn PermissionProvider {
                unimplemented!()
            }

            fn permissions_mut(&mut self) -> &mut dyn PermissionProvider {
                unimplemented!()
            }

            fn config(&self) -> &dyn ConfigStore {
                unimplemented!()
            }

            fn logger(&self) -> &dyn PluginLogger {
                unimplemented!()
            }

            fn data_dir(&self) -> &Path {
                unimplemented!()
            }

            fn folia_handle(&self) -> FoliaSchedulerHandle {
                unimplemented!()
            }

            fn scheduler_mut(&mut self) -> &mut dyn DynScheduler {
                unimplemented!()
            }

            fn services(&self) -> &ServiceRegistry {
                &self.services
            }

            fn services_mut(&mut self) -> &mut ServiceRegistry {
                &mut self.services
            }

            fn scoreboard(&self) -> &Scoreboard {
                unimplemented!()
            }

            fn scoreboard_mut(&mut self) -> &mut Scoreboard {
                unimplemented!()
            }

            fn ban_list_mut(&mut self) -> &mut crate::admin::BanList {
                unimplemented!()
            }

            fn whitelist_mut(&mut self) -> &mut crate::admin::Whitelist {
                unimplemented!()
            }

            fn operators_mut(&mut self) -> &mut crate::admin::OperatorList {
                unimplemented!()
            }

            fn register_command(
                &mut self,
                _owner: CommandOwner<'_>,
                _spec: CommandSpec,
                _handler: CommandHandler,
            ) -> SdkResult<()> {
                unimplemented!()
            }

            fn register_command_with_completer(
                &mut self,
                _owner: CommandOwner<'_>,
                _spec: CommandSpec,
                _handler: CommandHandler,
                _completer: TabCompleter,
            ) -> SdkResult<()> {
                unimplemented!()
            }

            fn recipes_mut(&mut self) -> &mut RecipeRegistry {
                unimplemented!()
            }

            fn event_bus(&self) -> &EventBus {
                &self.event_bus
            }

            fn event_bus_mut(&mut self) -> &mut EventBus {
                &mut self.event_bus
            }

            fn global_scheduler_mut(&mut self) -> &mut dyn GlobalRegionScheduler {
                unimplemented!()
            }

            fn region_scheduler_mut(&mut self) -> &mut dyn RegionScheduler {
                unimplemented!()
            }

            fn entity_scheduler_mut(&mut self) -> &mut dyn EntityScheduler {
                unimplemented!()
            }

            fn async_scheduler_mut(&mut self) -> &mut dyn AsyncScheduler {
                unimplemented!()
            }

            fn dispatch_depth(&self) -> usize {
                0
            }

            fn enter_dispatch(&mut self) -> SdkResult<()> {
                Ok(())
            }

            fn exit_dispatch(&mut self) {}
        }

        let mut host = PanicHost {
            event_bus: EventBus::new(),
            services: ServiceRegistry::new(),
            commands: CommandDispatcher::new(),
            advancement: PanicAdvancement,
            revoked: None,
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            PluginManager::cleanup_plugin(&mut host, "volatile");
        }));
        assert!(result.is_ok());
        assert_eq!(host.revoked.as_deref(), Some("volatile"));
    }
}
