use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::error::{SdkError, SdkResult};

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PluginMeta {
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub soft_depends: Vec<String>,
}

impl PluginMeta {
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            authors: Vec::new(),
            soft_depends: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CommandResult {
    Ok(Option<String>),
    Denied(String),
    Usage(String),
    Error(String),
}

impl CommandResult {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_))
    }
}

#[derive(Default)]
pub struct ServiceRegistry {
    services: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl fmt::Debug for ServiceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceRegistry")
            .field("len", &self.services.len())
            .finish()
    }
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self {
            services: HashMap::new(),
        }
    }

    pub fn register<T: Send + Sync + 'static>(&mut self, service: Arc<T>) {
        self.services.insert(TypeId::of::<T>(), service);
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let entry = self.services.get(&TypeId::of::<T>())?;
        Arc::clone(entry).downcast::<T>().ok()
    }

    pub fn require<T: Send + Sync + 'static>(&self) -> SdkResult<Arc<T>> {
        self.get::<T>()
            .ok_or_else(|| SdkError::ServiceNotFound(std::any::type_name::<T>().to_string()))
    }

    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.services.contains_key(&TypeId::of::<T>())
    }

    pub fn len(&self) -> usize {
        self.services.len()
    }

    pub fn is_empty(&self) -> bool {
        self.services.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Debug, PartialEq, Eq)]
    struct EconomyService {
        currency: String,
    }

    struct CounterService {
        count: AtomicU64,
    }

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn plugin_meta_new_defaults_empty_lists() {
        let meta = PluginMeta::new("SunriseEssentials", "1.0.0");
        assert_eq!(meta.name, "SunriseEssentials");
        assert_eq!(meta.version, "1.0.0");
        assert!(meta.authors.is_empty());
        assert!(meta.soft_depends.is_empty());
    }

    #[test]
    fn plugin_meta_clone_and_eq() {
        let mut meta = PluginMeta::new("Vault", "0.2.0");
        meta.authors.push("Arthur".to_string());
        meta.soft_depends.push("LuckPerms".to_string());

        let cloned = meta.clone();
        assert_eq!(meta, cloned);
    }

    #[test]
    fn command_result_is_ok() {
        assert!(CommandResult::Ok(None).is_ok());
        assert!(CommandResult::Ok(Some("done".to_string())).is_ok());
        assert!(!CommandResult::Denied("no permission".to_string()).is_ok());
        assert!(!CommandResult::Usage("/tp <player>".to_string()).is_ok());
        assert!(!CommandResult::Error("boom".to_string()).is_ok());
    }

    #[test]
    fn service_registry_is_send_and_sync() {
        assert_send_sync::<ServiceRegistry>();
    }

    #[test]
    fn service_registry_empty_state() {
        let registry = ServiceRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert!(!registry.contains::<EconomyService>());
        assert!(registry.get::<EconomyService>().is_none());

        let err = registry.require::<EconomyService>();
        assert!(matches!(err, Err(SdkError::ServiceNotFound(_))));
        if let Err(SdkError::ServiceNotFound(name)) = err {
            assert!(name.contains("EconomyService"));
        }
    }

    #[test]
    fn service_registry_register_get_require_and_replace() {
        let mut registry = ServiceRegistry::new();
        let econ = Arc::new(EconomyService {
            currency: "gold".to_string(),
        });
        registry.register(Arc::clone(&econ));

        assert!(!registry.is_empty());
        assert_eq!(registry.len(), 1);
        assert!(registry.contains::<EconomyService>());
        assert!(!registry.contains::<CounterService>());

        let fetched = registry.get::<EconomyService>();
        assert_eq!(fetched.as_deref(), Some(&*econ));

        let required = registry.require::<EconomyService>();
        assert_eq!(required.as_deref(), Ok(&*econ));

        let replacement = Arc::new(EconomyService {
            currency: "emeralds".to_string(),
        });
        registry.register(Arc::clone(&replacement));
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.get::<EconomyService>().as_deref(),
            Some(&*replacement)
        );
    }

    #[test]
    fn service_registry_multiple_types_and_shared_mutation() {
        let mut registry = ServiceRegistry::new();
        registry.register(Arc::new(EconomyService {
            currency: "coins".to_string(),
        }));
        registry.register(Arc::new(CounterService {
            count: AtomicU64::new(0),
        }));

        assert_eq!(registry.len(), 2);

        let Ok(counter) = registry.require::<CounterService>() else {
            panic!("CounterService should be registered");
        };
        counter.count.fetch_add(1, Ordering::SeqCst);

        let Some(counter_again) = registry.get::<CounterService>() else {
            panic!("CounterService should still be registered");
        };
        assert_eq!(counter_again.count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn service_registry_debug_format() {
        let registry = ServiceRegistry::default();
        assert_eq!(format!("{registry:?}"), "ServiceRegistry { len: 0 }");
    }
}
