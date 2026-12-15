use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{SdkError, SdkResult};

static NEXT_OWNER_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Mints a fresh host-wide plugin owner generation.
pub(crate) fn next_owner_generation() -> u64 {
    NEXT_OWNER_GENERATION.fetch_add(1, Ordering::SeqCst)
}

/// Monotonic ceiling of every generation issued so far; a host records this as the cutoff when it
/// revokes a plugin, so every existing token is stale and every later mint is fresh.
pub fn owner_generation_ceiling() -> u64 {
    NEXT_OWNER_GENERATION
        .load(Ordering::SeqCst)
        .saturating_sub(1)
}

#[derive(Debug)]
pub(crate) struct OwnerInner {
    pub(crate) plugin: Arc<str>,
    pub(crate) generation: u64,
}

impl OwnerInner {
    pub(crate) fn new(plugin: &str, generation: u64) -> Arc<Self> {
        Arc::new(Self {
            plugin: Arc::from(plugin),
            generation,
        })
    }
}

macro_rules! define_owned_owner {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug)]
        pub struct $name {
            inner: std::sync::Arc<$crate::plugin::OwnerInner>,
        }

        impl $name {
            #[allow(dead_code)]
            pub(crate) fn new(plugin: &str) -> Self {
                Self::with_generation(plugin, $crate::plugin::next_owner_generation())
            }

            pub(crate) fn with_generation(plugin: &str, generation: u64) -> Self {
                Self {
                    inner: $crate::plugin::OwnerInner::new(plugin, generation),
                }
            }

            /// Name of the plugin this token was minted for.
            pub fn plugin_name(&self) -> &str {
                &self.inner.plugin
            }

            /// Generation this token was minted in; hosts reject tokens at or below a revoke cutoff.
            pub fn generation(&self) -> u64 {
                self.inner.generation
            }

            #[allow(dead_code)]
            pub(crate) fn plugin(&self) -> &str {
                &self.inner.plugin
            }
        }
    };
}

pub(crate) use define_owned_owner;

/// Declared host-scheduling metadata queried via `PluginManager::threading_mode`; the in-memory `TestFoliaScheduler` stays single-threaded and never spawns OS threads, a host decides whether to honour it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ThreadingMode {
    #[default]
    Serialized,
    Concurrent,
}

/// Plugin API version negotiated against the host at enable time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ApiVersion {
    pub major: u16,
    pub minor: u16,
}

/// API version implemented by this crate.
///
/// The host accepts a plugin that shares its major and requires a minor at most the host's, so a
/// 6.0 host accepts 6.0 plugins and rejects every 5.x plugin. The v6 cut is a coordinated flag
/// day, not a rolling upgrade: the batch capability adds a required `ServerContext` method, damage
/// events carry the victim's world and position, player health is `f64`, `WorldId` preserves case
/// while comparing case-insensitively, and the server-less scheduler entry point is renamed. Every
/// plugin that wants to load on a 6.0 host must re-declare `ApiVersion::new(6, 0)` in its
/// `PluginMeta`; because the major changes, the mismatch surfaces at enable time with an
/// actionable error instead of adapting silently.
pub const CURRENT_API_VERSION: ApiVersion = ApiVersion { major: 8, minor: 0 };

impl ApiVersion {
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Compatible only within the same major and with no newer minor requirement.
    pub const fn is_compatible_with(&self, host: ApiVersion) -> bool {
        self.major == host.major && self.minor <= host.minor
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PluginMeta {
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub soft_depends: Vec<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub threading: ThreadingMode,
    /// API version the plugin was built against; the manager refuses a plugin that omits it
    /// instead of loading it silently.
    #[cfg_attr(feature = "serde", serde(default))]
    pub api_version: Option<ApiVersion>,
}

impl PluginMeta {
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            authors: Vec::new(),
            soft_depends: Vec::new(),
            threading: ThreadingMode::default(),
            api_version: None,
        }
    }

    pub fn with_threading(mut self, threading: ThreadingMode) -> Self {
        self.threading = threading;
        self
    }

    pub fn with_api_version(mut self, api_version: ApiVersion) -> Self {
        self.api_version = Some(api_version);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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

/// Unforgeable service-registration owner; only [`PluginContext`](crate::manager::PluginContext)
/// and the crate-internal host surface mint one.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = ServiceOwner::new("rogue");
/// ```
///
/// The host owner has no public constructor either; hosts register through
/// [`CommandHost`](crate::server::CommandHost).
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = ServiceOwner::host();
/// ```
#[derive(Clone, Copy)]
pub struct ServiceOwner<'a> {
    plugin: &'a str,
}

impl<'a> ServiceOwner<'a> {
    pub(crate) const fn new(plugin: &'a str) -> Self {
        Self { plugin }
    }

    pub(crate) const fn host() -> Self {
        Self::new(crate::server::HOST_OWNER)
    }

    /// Name of the plugin this token was minted for.
    pub const fn plugin_name(&self) -> &'a str {
        self.plugin
    }

    pub(crate) const fn plugin(&self) -> &'a str {
        self.plugin
    }
}

struct RegisteredService {
    owner: String,
    service: Arc<dyn Any + Send + Sync>,
}

#[derive(Default)]
pub struct ServiceRegistry {
    services: HashMap<TypeId, RegisteredService>,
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

    pub fn register<T: Send + Sync + 'static>(
        &mut self,
        owner: ServiceOwner<'_>,
        service: Arc<T>,
    ) -> SdkResult<()> {
        let type_id = TypeId::of::<T>();
        let plugin = owner.plugin();
        if let Some(existing) = self.services.get(&type_id)
            && existing.owner != plugin
        {
            return Err(SdkError::PluginError(format!(
                "service {} is already owned by plugin '{}'",
                std::any::type_name::<T>(),
                existing.owner
            )));
        }
        self.services.insert(
            type_id,
            RegisteredService {
                owner: plugin.to_owned(),
                service,
            },
        );
        Ok(())
    }

    /// Removes every service owned by `plugin`, returning how many were unregistered.
    pub(crate) fn unregister_plugin(&mut self, plugin: &str) -> usize {
        let before = self.services.len();
        self.services.retain(|_, entry| entry.owner != plugin);
        before - self.services.len()
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let entry = self.services.get(&TypeId::of::<T>())?;
        Arc::clone(&entry.service).downcast::<T>().ok()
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
    fn plugin_meta_defaults_threading_and_api_version() {
        let meta = PluginMeta::new("Plain", "1.0.0");
        assert_eq!(meta.threading, ThreadingMode::Serialized);
        assert_eq!(meta.api_version, None);
        assert_eq!(ThreadingMode::default(), ThreadingMode::Serialized);
    }

    #[test]
    fn plugin_meta_builders_set_threading_and_api_version() {
        let meta = PluginMeta::new("Fast", "1.0.0")
            .with_threading(ThreadingMode::Concurrent)
            .with_api_version(ApiVersion::new(3, 3));
        assert_eq!(meta.threading, ThreadingMode::Concurrent);
        assert_eq!(meta.api_version, Some(ApiVersion::new(3, 3)));
    }

    #[test]
    fn api_version_compatibility_matrix() {
        let host = CURRENT_API_VERSION;
        assert_eq!(host, ApiVersion::new(7, 0));
        assert!(ApiVersion::new(7, 0).is_compatible_with(host));
        assert!(!ApiVersion::new(6, 0).is_compatible_with(host));
        assert!(!ApiVersion::new(6, 1).is_compatible_with(host));
        assert!(!ApiVersion::new(5, 0).is_compatible_with(host));
        assert!(!ApiVersion::new(4, 0).is_compatible_with(host));
        assert!(!ApiVersion::new(7, 1).is_compatible_with(host));
        assert!(!ApiVersion::new(3, 8).is_compatible_with(host));
        assert!(!ApiVersion::new(2, 4).is_compatible_with(host));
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
        assert!(
            registry
                .register(ServiceOwner::new("demo"), Arc::clone(&econ))
                .is_ok()
        );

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
        assert!(
            registry
                .register(ServiceOwner::new("demo"), Arc::clone(&replacement))
                .is_ok()
        );
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.get::<EconomyService>().as_deref(),
            Some(&*replacement)
        );
    }

    #[test]
    fn service_registry_multiple_types_and_shared_mutation() {
        let mut registry = ServiceRegistry::new();
        assert!(
            registry
                .register(
                    ServiceOwner::new("demo"),
                    Arc::new(EconomyService {
                        currency: "coins".to_string(),
                    })
                )
                .is_ok()
        );
        assert!(
            registry
                .register(
                    ServiceOwner::new("demo"),
                    Arc::new(CounterService {
                        count: AtomicU64::new(0),
                    })
                )
                .is_ok()
        );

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
    fn service_registry_rejects_cross_owner_overwrite_and_unregisters() {
        let mut registry = ServiceRegistry::new();
        assert_eq!(ServiceOwner::new("economy").plugin_name(), "economy");
        assert!(
            registry
                .register(
                    ServiceOwner::new("economy"),
                    Arc::new(EconomyService {
                        currency: "gold".to_string(),
                    })
                )
                .is_ok()
        );

        let err = registry.register(
            ServiceOwner::new("rogue"),
            Arc::new(EconomyService {
                currency: "stolen".to_string(),
            }),
        );
        assert!(matches!(err, Err(SdkError::PluginError(_))));
        assert_eq!(
            registry
                .get::<EconomyService>()
                .map(|service| service.currency.clone()),
            Some("gold".to_string())
        );

        assert_eq!(registry.unregister_plugin("rogue"), 0);
        assert!(registry.contains::<EconomyService>());
        assert_eq!(registry.unregister_plugin("economy"), 1);
        assert!(!registry.contains::<EconomyService>());
    }

    #[test]
    fn service_registry_debug_format() {
        let registry = ServiceRegistry::default();
        assert_eq!(format!("{registry:?}"), "ServiceRegistry { len: 0 }");
    }
}
