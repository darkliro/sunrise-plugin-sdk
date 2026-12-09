use std::collections::{BTreeMap, BTreeSet};

use crate::error::{SdkError, SdkResult};
use crate::plugin::PluginMeta;
use crate::server::Server;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Registered,
    Loaded,
    Enabled,
    Disabled,
    Failed(String),
}

pub trait Plugin: Send {
    fn meta(&self) -> &PluginMeta;

    fn depends(&self) -> &[String] {
        &[]
    }

    fn on_load(&mut self, _server: &mut dyn Server) -> SdkResult<()> {
        Ok(())
    }

    fn on_enable(&mut self, _server: &mut dyn Server) -> SdkResult<()> {
        Ok(())
    }

    fn on_disable(&mut self, _server: &mut dyn Server) -> SdkResult<()> {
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

            for soft_dep in &entry.plugin.meta().soft_depends {
                if self.entries.contains_key(soft_dep.as_str())
                    && seen_deps.insert(soft_dep.as_str())
                {
                    if let Some(list) = dependents.get_mut(soft_dep.as_str()) {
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

        while let Some(current) = ready.pop_first() {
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

    pub fn enable_all(&mut self, server: &mut dyn Server) -> SdkResult<Vec<String>> {
        let order = self.resolve_load_order()?;
        let mut enabled = Vec::with_capacity(order.len());

        for name in order {
            let Some(entry) = self.entries.get_mut(&name) else {
                continue;
            };

            if let Err(err) = entry.plugin.on_load(server) {
                entry.state = PluginState::Failed(err.to_string());
                return Err(err);
            }
            entry.state = PluginState::Loaded;

            if let Err(err) = entry.plugin.on_enable(server) {
                entry.state = PluginState::Failed(err.to_string());
                return Err(err);
            }
            entry.state = PluginState::Enabled;
            self.enable_order.push(name.clone());
            enabled.push(name);
        }

        Ok(enabled)
    }

    pub fn disable_plugin(&mut self, name: &str, server: &mut dyn Server) -> SdkResult<()> {
        let Some(entry) = self.entries.get_mut(name) else {
            return Err(SdkError::PluginError(format!("plugin not found: {name}")));
        };

        let result = entry.plugin.on_disable(server);
        server.event_bus_mut().unsubscribe_plugin(name);
        server.scheduler_mut().cancel_plugin(name);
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

    pub fn disable_all(&mut self, server: &mut dyn Server) -> SdkResult<()> {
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
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::event::EventPriority;
    use crate::scheduler::TaskSchedule;
    use crate::server::MockServer;

    struct DummyEvent {
        hits: u32,
    }

    struct TestPlugin {
        meta: PluginMeta,
        depends: Vec<String>,
        log: Arc<Mutex<Vec<String>>>,
        fail_on_load: Option<String>,
        fail_on_enable: Option<String>,
        subscribe_and_schedule: bool,
    }

    impl TestPlugin {
        fn new(name: &str, log: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                meta: PluginMeta::new(name, "1.0.0"),
                depends: Vec::new(),
                log,
                fail_on_load: None,
                fail_on_enable: None,
                subscribe_and_schedule: false,
            }
        }

        fn with_depends(mut self, deps: &[&str]) -> Self {
            self.depends = deps.iter().map(|s| (*s).to_string()).collect();
            self
        }

        fn with_soft_depends(mut self, deps: &[&str]) -> Self {
            self.meta.soft_depends = deps.iter().map(|s| (*s).to_string()).collect();
            self
        }

        fn fail_load(mut self, msg: &str) -> Self {
            self.fail_on_load = Some(msg.to_string());
            self
        }

        fn fail_enable(mut self, msg: &str) -> Self {
            self.fail_on_enable = Some(msg.to_string());
            self
        }

        fn with_resources(mut self) -> Self {
            self.subscribe_and_schedule = true;
            self
        }

        fn record(&self, event: &str) {
            if let Ok(mut guard) = self.log.lock() {
                guard.push(format!("{}:{event}", self.meta.name));
            }
        }
    }

    impl Plugin for TestPlugin {
        fn meta(&self) -> &PluginMeta {
            &self.meta
        }

        fn depends(&self) -> &[String] {
            &self.depends
        }

        fn on_load(&mut self, _server: &mut dyn Server) -> SdkResult<()> {
            self.record("load");
            if let Some(msg) = &self.fail_on_load {
                return Err(SdkError::PluginError(msg.clone()));
            }
            Ok(())
        }

        fn on_enable(&mut self, server: &mut dyn Server) -> SdkResult<()> {
            self.record("enable");
            if let Some(msg) = &self.fail_on_enable {
                return Err(SdkError::PluginError(msg.clone()));
            }
            if self.subscribe_and_schedule {
                server.event_bus_mut().subscribe::<DummyEvent>(
                    self.meta.name.clone(),
                    EventPriority::Normal,
                    |ev| {
                        ev.hits += 1;
                    },
                );
                let _ = server.scheduler_mut().schedule(
                    &self.meta.name,
                    TaskSchedule::Repeating {
                        delay: 1,
                        period: 1,
                    },
                    Box::new(|_| {}),
                )?;
            }
            Ok(())
        }

        fn on_disable(&mut self, _server: &mut dyn Server) -> SdkResult<()> {
            self.record("disable");
            Ok(())
        }
    }

    #[test]
    fn duplicate_registration_is_rejected() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(TestPlugin::new("core", Arc::clone(&log))))?;
        let err = manager.register(Box::new(TestPlugin::new("core", log)));
        assert!(matches!(err, Err(SdkError::PluginError(_))));
        Ok(())
    }

    #[test]
    fn topological_order_respects_hard_and_soft_depends() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();

        // app hard-depends on api, soft-depends on metrics (present) and optional (absent)
        manager.register(Box::new(
            TestPlugin::new("app", Arc::clone(&log))
                .with_depends(&["api"])
                .with_soft_depends(&["metrics", "absent_optional"]),
        ))?;
        manager.register(Box::new(
            TestPlugin::new("api", Arc::clone(&log)).with_depends(&["core"]),
        ))?;
        manager.register(Box::new(
            TestPlugin::new("metrics", Arc::clone(&log)).with_soft_depends(&["core"]),
        ))?;
        manager.register(Box::new(TestPlugin::new("core", Arc::clone(&log))))?;

        let order = manager.resolve_load_order()?;
        let pos = |name: &str| order.iter().position(|n| n == name);

        assert!(pos("core") < pos("api"));
        assert!(pos("core") < pos("metrics"));
        assert!(pos("api") < pos("app"));
        assert!(pos("metrics") < pos("app"));

        let mut server = MockServer::new();
        let enabled = manager.enable_all(&mut server)?;
        assert_eq!(enabled, order);
        assert_eq!(manager.state("app"), Some(&PluginState::Enabled));
        assert_eq!(
            manager.enabled_plugins(),
            vec!["core", "api", "metrics", "app"]
        );
        Ok(())
    }

    #[test]
    fn missing_hard_dependency_returns_plugin_error() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            TestPlugin::new("app", log).with_depends(&["missing"]),
        ))?;

        let err = manager.resolve_load_order();
        assert!(matches!(err, Err(SdkError::PluginError(_))));
        Ok(())
    }

    #[test]
    fn cycle_detection_returns_cycle_detected() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            TestPlugin::new("alpha", Arc::clone(&log)).with_depends(&["beta"]),
        ))?;
        manager.register(Box::new(
            TestPlugin::new("beta", Arc::clone(&log)).with_depends(&["gamma"]),
        ))?;
        manager.register(Box::new(
            TestPlugin::new("gamma", log).with_depends(&["alpha"]),
        ))?;

        let err = manager.resolve_load_order();
        assert_eq!(
            err,
            Err(SdkError::CycleDetected(vec![
                "alpha".to_string(),
                "beta".to_string(),
                "gamma".to_string(),
            ]))
        );
        Ok(())
    }

    #[test]
    fn disable_all_runs_in_reverse_enable_order() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(TestPlugin::new("base", Arc::clone(&log))))?;
        manager.register(Box::new(
            TestPlugin::new("mid", Arc::clone(&log)).with_depends(&["base"]),
        ))?;
        manager.register(Box::new(
            TestPlugin::new("top", Arc::clone(&log)).with_depends(&["mid"]),
        ))?;

        let mut server = MockServer::new();
        manager.enable_all(&mut server)?;
        manager.disable_all(&mut server)?;

        assert_eq!(manager.state("base"), Some(&PluginState::Disabled));
        assert_eq!(manager.state("mid"), Some(&PluginState::Disabled));
        assert_eq!(manager.state("top"), Some(&PluginState::Disabled));
        assert!(manager.enabled_plugins().is_empty());

        let entries = log.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(
            entries,
            vec![
                "base:load",
                "base:enable",
                "mid:load",
                "mid:enable",
                "top:load",
                "top:enable",
                "top:disable",
                "mid:disable",
                "base:disable",
            ]
        );
        Ok(())
    }

    #[test]
    fn disable_plugin_cleans_up_event_bus_and_scheduler() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            TestPlugin::new("worker", Arc::clone(&log)).with_resources(),
        ))?;
        manager.register(Box::new(TestPlugin::new("other", log).with_resources()))?;

        let mut server = MockServer::new();
        manager.enable_all(&mut server)?;

        let mut ev = DummyEvent { hits: 0 };
        server.event_bus().dispatch(&mut ev);
        assert_eq!(ev.hits, 2);

        manager.disable_plugin("worker", &mut server)?;
        assert_eq!(manager.state("worker"), Some(&PluginState::Disabled));
        assert_eq!(manager.enabled_plugins(), vec!["other"]);

        let mut ev_after = DummyEvent { hits: 0 };
        server.event_bus().dispatch(&mut ev_after);
        assert_eq!(ev_after.hits, 1);

        // Cancelling again for "worker" returns 0 because its tasks were already removed.
        assert_eq!(server.scheduler_mut().cancel_plugin("worker"), 0);
        // "other" still has its scheduled task intact.
        assert_eq!(server.scheduler_mut().cancel_plugin("other"), 1);
        Ok(())
    }

    #[test]
    fn failed_load_or_enable_marks_plugin_failed() -> SdkResult<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut manager = PluginManager::new();
        manager.register(Box::new(
            TestPlugin::new("broken_load", Arc::clone(&log)).fail_load("bad config"),
        ))?;

        let mut server = MockServer::new();
        let err = manager.enable_all(&mut server);
        assert!(matches!(err, Err(SdkError::PluginError(_))));
        assert_eq!(
            manager.state("broken_load"),
            Some(&PluginState::Failed("plugin error: bad config".to_string()))
        );

        let mut manager2 = PluginManager::new();
        manager2.register(Box::new(
            TestPlugin::new("broken_enable", log).fail_enable("init failed"),
        ))?;
        let err2 = manager2.enable_all(&mut server);
        assert!(matches!(err2, Err(SdkError::PluginError(_))));
        assert_eq!(
            manager2.state("broken_enable"),
            Some(&PluginState::Failed(
                "plugin error: init failed".to_string()
            ))
        );
        Ok(())
    }
}
