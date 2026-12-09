use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::command::{CommandHandler, CommandOwner, CommandSpec, TabCompleter};
use crate::config::ConfigStore;
use crate::error::{SdkError, SdkResult};
use crate::event::{Cancellable, EventPriority, SubscriptionId, dispatch_event};
use crate::folia::FoliaSchedulerHandle;
use crate::lifecycle::PluginLogger;
use crate::live_host::LiveServerHost;
use crate::plugin::PluginMeta;
use crate::server::{CommandHost, ServerContext};

#[derive(Clone, Debug, PartialEq, Eq)]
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
}

impl LiveServerHost {
    /// Host-side entry point for owner-bound registration; plugins only receive contexts from the manager.
    pub fn plugin_context<'a>(&'a mut self, plugin_name: &'a str) -> PluginContext<'a> {
        PluginContext::new(self, plugin_name)
    }
}

impl<'a> PluginContext<'a> {
    pub(crate) fn new(server: &'a mut dyn ServerContext, plugin_name: &'a str) -> Self {
        Self {
            server,
            plugin_name,
        }
    }

    pub const fn plugin_name(&self) -> &'a str {
        self.plugin_name
    }

    pub fn server(&mut self) -> &mut dyn ServerContext {
        self.server
    }

    pub fn config(&self) -> &dyn ConfigStore {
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
        self.server.folia_handle().owned_by(self.plugin_name)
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
        self.server
            .event_bus_mut()
            .subscribe(self.plugin_name, priority, handler)
    }

    pub fn subscribe_cancellable<E: Cancellable + 'static>(
        &mut self,
        priority: EventPriority,
        ignore_cancelled: bool,
        handler: impl Fn(&mut E, &mut dyn ServerContext) + Send + Sync + 'static,
    ) -> SubscriptionId {
        self.server.event_bus_mut().subscribe_cancellable(
            self.plugin_name,
            priority,
            ignore_cancelled,
            handler,
        )
    }

    pub fn dispatch<E: 'static>(&mut self, event: &mut E) -> SdkResult<()> {
        dispatch_event(self.server, event)
    }
}

pub trait Plugin: Send {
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
}

struct PluginEntry {
    plugin: Box<dyn Plugin>,
    state: PluginState,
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

    pub fn enable_all(&mut self, server: &mut dyn ServerContext) -> SdkResult<Vec<String>> {
        let order = self.resolve_load_order()?;
        let mut enabled = Vec::with_capacity(order.len());

        for name in order {
            let Some(entry) = self.entries.get_mut(&name) else {
                continue;
            };

            {
                let mut ctx = PluginContext::new(server, &name);
                if let Err(err) = entry.plugin.on_load(&mut ctx) {
                    entry.state = PluginState::Failed(err.to_string());
                    return Err(err);
                }
            }
            entry.state = PluginState::Loaded;

            {
                let mut ctx = PluginContext::new(server, &name);
                if let Err(err) = entry.plugin.on_enable(&mut ctx) {
                    entry.state = PluginState::Failed(err.to_string());
                    return Err(err);
                }
            }
            entry.state = PluginState::Enabled;
            self.enable_order.push(name.clone());
            enabled.push(name);
        }

        Ok(enabled)
    }

    pub fn disable_plugin(&mut self, name: &str, server: &mut dyn CommandHost) -> SdkResult<()> {
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };

        let result = {
            let mut ctx = PluginContext::new(server, name);
            entry.plugin.on_disable(&mut ctx)
        };
        server.event_bus_mut().unsubscribe_plugin(name);
        server.scheduler_mut().cancel_plugin(name);
        server.global_scheduler_mut().cancel_plugin(name);
        server.region_scheduler_mut().cancel_plugin(name);
        server.entity_scheduler_mut().cancel_plugin(name);
        server.async_scheduler_mut().cancel_plugin(name);
        server.commands_mut().unregister_plugin(name);
        self.enable_order.retain(|n| n != name);

        match result {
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

    pub fn disable_all(&mut self, server: &mut dyn CommandHost) -> SdkResult<()> {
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
                ctx.subscribe(EventPriority::Normal, |e: &mut DemoEvent, _| {
                    e.hits += 1;
                });
                ctx.server()
                    .global_scheduler_mut()
                    .run_delayed(&name, 5, Box::new(|_| {}))?;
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
        dispatch_event(&mut host, &mut ev)?;
        assert_eq!(ev.hits, 1);
        assert_eq!(host.commands().command_count(), 1);

        let world = WorldId::new("overworld")?;
        let global_id = host
            .global_scheduler_mut()
            .run_delayed("core", 5, Box::new(|_| {}))?;
        let region_id = host.region_scheduler_mut().run_delayed(
            "core",
            world,
            ChunkPos::new(0, 0),
            5,
            Box::new(|_| {}),
        )?;
        let entity_id = host.entity_scheduler_mut().run_delayed(
            "core",
            EntityId::new(9),
            5,
            Box::new(|_| {}),
            None,
        )?;
        let async_id = host
            .async_scheduler_mut()
            .run_now("core", Box::new(|_scheduler| {}))?;
        let scheduler_id =
            host.scheduler_mut()
                .schedule("core", TaskSchedule::Immediate, Box::new(|_| {}))?;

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
                ctx.logger().info(&self.meta.name, "enabled");
                ctx.config().save_raw("settings.toml", "enabled = true")
            }
        }

        let mut manager = PluginManager::new();
        manager.register(Box::new(EnvPlugin {
            meta: PluginMeta::new("env", "1.0.0"),
        }))?;

        let mut host = LiveServerHost::new();
        manager.enable_all(&mut host)?;

        assert_eq!(
            host.server().config().load_raw("settings.toml")?.as_deref(),
            Some("enabled = true")
        );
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
                );
                Ok(())
            }
        }

        let retired_hits = Arc::new(AtomicU32::new(0));
        let sibling_hits = Arc::new(AtomicU32::new(0));
        let mut manager = PluginManager::new();
        manager.register(Box::new(SubmitPlugin {
            meta: PluginMeta::new("retired", "1.0.0"),
            hits: Arc::clone(&retired_hits),
        }))?;
        manager.register(Box::new(SubmitPlugin {
            meta: PluginMeta::new("sibling", "1.0.0"),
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
}
