use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::RwLock;

use crate::error::{SdkError, SdkResult};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ConfigFormat {
    Toml,
    Json,
    Yaml,
    Plain,
}

impl ConfigFormat {
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Toml => "toml",
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Plain => "txt",
        }
    }

    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "toml" => Some(Self::Toml),
            "json" => Some(Self::Json),
            "yaml" | "yml" => Some(Self::Yaml),
            "txt" | "plain" | "conf" | "cfg" => Some(Self::Plain),
            _ => None,
        }
    }
}

/// Raw key/value configuration store.
///
/// # Path contract
///
/// A path is a relative, `/`-separated key resolved beneath the store's root.
/// [`ScopedConfigStore`] rejects an empty path (including `.` and `./`), a path containing a NUL
/// byte, any `..` component and any absolute path *before* prefixing the plugin namespace, so a
/// plugin cannot escape `plugins/<name>/` by relying on the underlying store. Rejection is
/// [`SdkError::ConfigError`].
///
/// A store that maps keys onto a filesystem must apply the same rules when resolving (see
/// [`FileConfigStore`]); scoping alone is not a substitute for validating the path.
/// Format-agnostic scalar value for typed [`ConfigStore`] access.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ConfigValue {
    String(String),
    Bool(bool),
    I64(i64),
    F64(f64),
}

impl From<&str> for ConfigValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for ConfigValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<bool> for ConfigValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for ConfigValue {
    fn from(value: i64) -> Self {
        Self::I64(value)
    }
}

impl From<f64> for ConfigValue {
    fn from(value: f64) -> Self {
        Self::F64(value)
    }
}

pub trait ConfigStore: Send + Sync {
    fn load_raw(&self, path: &str) -> SdkResult<Option<String>>;

    fn save_raw(&self, path: &str, contents: &str) -> SdkResult<()>;

    fn exists(&self, path: &str) -> bool;

    fn delete(&self, path: &str) -> SdkResult<bool>;

    fn get_string(&self, _path: &str) -> SdkResult<Option<String>> {
        Err(SdkError::Unsupported(
            "typed config access is not supported by this store".to_owned(),
        ))
    }

    fn get_bool(&self, _path: &str) -> SdkResult<Option<bool>> {
        Err(SdkError::Unsupported(
            "typed config access is not supported by this store".to_owned(),
        ))
    }

    fn get_i64(&self, _path: &str) -> SdkResult<Option<i64>> {
        Err(SdkError::Unsupported(
            "typed config access is not supported by this store".to_owned(),
        ))
    }

    fn get_f64(&self, _path: &str) -> SdkResult<Option<f64>> {
        Err(SdkError::Unsupported(
            "typed config access is not supported by this store".to_owned(),
        ))
    }

    fn set(&self, _path: &str, _value: ConfigValue) -> SdkResult<()> {
        Err(SdkError::Unsupported(
            "typed config writes are not supported by this store".to_owned(),
        ))
    }

    fn add_default(&self, _path: &str, _value: ConfigValue) -> SdkResult<bool> {
        Err(SdkError::Unsupported(
            "typed config defaults are not supported by this store".to_owned(),
        ))
    }

    fn get_keys(&self, _path: &str) -> SdkResult<Vec<String>> {
        Err(SdkError::Unsupported(
            "key enumeration is not supported by this store".to_owned(),
        ))
    }
}

/// Config-store view that prefixes every path with one plugin's namespace.
///
/// [`PluginContext::config`](crate::manager::PluginContext::config) returns one by value; the host
/// keeps a single shared store rooted at the plugins directory, and every path is prefixed with
/// the plugin name, so `config.txt` resolves under `plugins/<name>/` (the same root as
/// `data_dir()`) without a per-plugin store materialized in the host.
#[derive(Clone, Copy)]
pub struct ScopedConfigStore<'a> {
    inner: &'a dyn ConfigStore,
    namespace: &'a str,
}

impl<'a> ScopedConfigStore<'a> {
    /// Wraps `inner`, prefixing every relative path with `namespace`.
    #[must_use]
    pub fn new(inner: &'a dyn ConfigStore, namespace: &'a str) -> Self {
        Self { inner, namespace }
    }

    /// The prefix applied to every path, normally the plugin name.
    #[must_use]
    pub const fn namespace(&self) -> &'a str {
        self.namespace
    }

    fn scoped(&self, path: &str) -> SdkResult<String> {
        let relative = validate_relative_path(path)?;
        Ok(format!("{}/{}", self.namespace, relative.to_string_lossy()))
    }
}

impl ConfigStore for ScopedConfigStore<'_> {
    fn load_raw(&self, path: &str) -> SdkResult<Option<String>> {
        self.inner.load_raw(&self.scoped(path)?)
    }

    fn save_raw(&self, path: &str, contents: &str) -> SdkResult<()> {
        self.inner.save_raw(&self.scoped(path)?, contents)
    }

    fn exists(&self, path: &str) -> bool {
        match self.scoped(path) {
            Ok(key) => self.inner.exists(&key),
            Err(_) => false,
        }
    }

    fn delete(&self, path: &str) -> SdkResult<bool> {
        self.inner.delete(&self.scoped(path)?)
    }

    fn get_string(&self, path: &str) -> SdkResult<Option<String>> {
        self.inner.get_string(&self.scoped(path)?)
    }

    fn get_bool(&self, path: &str) -> SdkResult<Option<bool>> {
        self.inner.get_bool(&self.scoped(path)?)
    }

    fn get_i64(&self, path: &str) -> SdkResult<Option<i64>> {
        self.inner.get_i64(&self.scoped(path)?)
    }

    fn get_f64(&self, path: &str) -> SdkResult<Option<f64>> {
        self.inner.get_f64(&self.scoped(path)?)
    }

    fn set(&self, path: &str, value: ConfigValue) -> SdkResult<()> {
        self.inner.set(&self.scoped(path)?, value)
    }

    fn add_default(&self, path: &str, value: ConfigValue) -> SdkResult<bool> {
        self.inner.add_default(&self.scoped(path)?, value)
    }

    fn get_keys(&self, path: &str) -> SdkResult<Vec<String>> {
        let scoped = self.scoped(path)?;
        let prefix = format!("{scoped}/");
        self.inner.get_keys(&scoped).map(|keys| {
            keys.into_iter()
                .map(|key| key.strip_prefix(&prefix).unwrap_or(&key).to_owned())
                .collect()
        })
    }
}

/// Validates a store path and returns its normalized relative form.
///
/// Shared by [`ScopedConfigStore`] and [`FileConfigStore`] so scoping and filesystem resolution
/// reject exactly the same inputs: this is the isolation the SDK owns, not the host's.
fn validate_relative_path(path: &str) -> SdkResult<PathBuf> {
    if path.is_empty() || path.contains('\0') {
        return Err(SdkError::ConfigError(format!(
            "invalid config path: {path:?}"
        )));
    }

    let mut relative = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(SdkError::ConfigError(format!(
                    "path traversal not allowed in config path: {path}"
                )));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(SdkError::ConfigError(format!(
                    "absolute config path not allowed: {path}"
                )));
            }
        }
    }

    if relative.as_os_str().is_empty() {
        return Err(SdkError::ConfigError(format!(
            "empty config path: {path:?}"
        )));
    }

    Ok(relative)
}

#[derive(Debug, Default)]
pub struct MemoryConfigStore {
    entries: RwLock<BTreeMap<String, String>>,
}

impl MemoryConfigStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_entries(entries: BTreeMap<String, String>) -> Self {
        Self {
            entries: RwLock::new(entries),
        }
    }
}

impl ConfigStore for MemoryConfigStore {
    fn load_raw(&self, path: &str) -> SdkResult<Option<String>> {
        let guard = self
            .entries
            .read()
            .map_err(|_| SdkError::ConfigError("memory config store lock poisoned".to_owned()))?;
        Ok(guard.get(path).cloned())
    }

    fn save_raw(&self, path: &str, contents: &str) -> SdkResult<()> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| SdkError::ConfigError("memory config store lock poisoned".to_owned()))?;
        guard.insert(path.to_owned(), contents.to_owned());
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        self.entries
            .read()
            .is_ok_and(|guard| guard.contains_key(path))
    }

    fn delete(&self, path: &str) -> SdkResult<bool> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| SdkError::ConfigError("memory config store lock poisoned".to_owned()))?;
        Ok(guard.remove(path).is_some())
    }
}

#[derive(Clone, Debug)]
pub struct FileConfigStore {
    root: PathBuf,
}

impl FileConfigStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_path(&self, path: &str) -> SdkResult<PathBuf> {
        Ok(self.root.join(validate_relative_path(path)?))
    }
}

impl ConfigStore for FileConfigStore {
    fn load_raw(&self, path: &str) -> SdkResult<Option<String>> {
        let full_path = self.resolve_path(path)?;
        match fs::read_to_string(&full_path) {
            Ok(contents) => Ok(Some(contents)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(SdkError::ConfigError(format!(
                "failed to read config {}: {err}",
                full_path.display()
            ))),
        }
    }

    fn save_raw(&self, path: &str, contents: &str) -> SdkResult<()> {
        let full_path = self.resolve_path(path)?;
        let Some(parent) = full_path.parent() else {
            return Err(SdkError::ConfigError(format!(
                "config path has no parent directory: {}",
                full_path.display()
            )));
        };
        fs::create_dir_all(parent).map_err(|err| {
            SdkError::ConfigError(format!(
                "failed to create config directory {}: {err}",
                parent.display()
            ))
        })?;

        let Some(file_name) = full_path.file_name().and_then(|n| n.to_str()) else {
            return Err(SdkError::ConfigError(format!(
                "invalid config file name: {}",
                full_path.display()
            )));
        };
        let tmp_path = full_path.with_file_name(format!("{file_name}.tmp.{}", std::process::id()));

        fs::write(&tmp_path, contents).map_err(|err| {
            SdkError::ConfigError(format!(
                "failed to write temporary config {}: {err}",
                tmp_path.display()
            ))
        })?;

        if let Err(err) = fs::rename(&tmp_path, &full_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SdkError::ConfigError(format!(
                "failed to atomically replace config {}: {err}",
                full_path.display()
            )));
        }

        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        self.resolve_path(path)
            .is_ok_and(|full_path| full_path.is_file())
    }

    fn delete(&self, path: &str) -> SdkResult<bool> {
        let full_path = self.resolve_path(path)?;
        match fs::remove_file(&full_path) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(SdkError::ConfigError(format!(
                "failed to delete config {}: {err}",
                full_path.display()
            ))),
        }
    }
}

pub fn load_or_default_raw(
    store: &dyn ConfigStore,
    path: &str,
    default_contents: &str,
) -> SdkResult<String> {
    if let Some(existing) = store.load_raw(path)? {
        return Ok(existing);
    }
    store.save_raw(path, default_contents)?;
    Ok(default_contents.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn assert_send_sync<T: Send + Sync>() {}

    fn make_temp_root(label: &str) -> PathBuf {
        let seq = TEST_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "sunrise-sdk-config-test-{label}-{}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn config_format_extensions() {
        assert_eq!(ConfigFormat::Toml.extension(), "toml");
        assert_eq!(ConfigFormat::Json.extension(), "json");
        assert_eq!(ConfigFormat::Yaml.extension(), "yaml");
        assert_eq!(ConfigFormat::Plain.extension(), "txt");

        assert_eq!(
            ConfigFormat::from_extension("TOML"),
            Some(ConfigFormat::Toml)
        );
        assert_eq!(
            ConfigFormat::from_extension("json"),
            Some(ConfigFormat::Json)
        );
        assert_eq!(
            ConfigFormat::from_extension("yml"),
            Some(ConfigFormat::Yaml)
        );
        assert_eq!(
            ConfigFormat::from_extension("yaml"),
            Some(ConfigFormat::Yaml)
        );
        assert_eq!(
            ConfigFormat::from_extension("txt"),
            Some(ConfigFormat::Plain)
        );
        assert_eq!(ConfigFormat::from_extension("unknown"), None);
    }

    #[test]
    fn memory_store_round_trip() -> SdkResult<()> {
        assert_send_sync::<MemoryConfigStore>();
        let store = MemoryConfigStore::new();

        assert!(!store.exists("config.toml"));
        assert_eq!(store.load_raw("config.toml")?, None);
        assert!(!store.delete("config.toml")?);

        store.save_raw("config.toml", "key = 1\n")?;
        assert!(store.exists("config.toml"));
        assert_eq!(store.load_raw("config.toml")?, Some("key = 1\n".to_owned()));

        store.save_raw("config.toml", "key = 2\n")?;
        assert_eq!(store.load_raw("config.toml")?, Some("key = 2\n".to_owned()));

        assert!(store.delete("config.toml")?);
        assert!(!store.exists("config.toml"));
        assert!(!store.delete("config.toml")?);
        Ok(())
    }

    #[test]
    fn scoped_store_prefixes_paths_and_isolates_namespaces() -> SdkResult<()> {
        assert_send_sync::<ScopedConfigStore<'static>>();
        let store = MemoryConfigStore::new();
        let alpha = ScopedConfigStore::new(&store, "alpha");
        let beta = ScopedConfigStore::new(&store, "beta");

        assert_eq!(alpha.namespace(), "alpha");
        alpha.save_raw("config.txt", "who = \"alpha\"\n")?;
        beta.save_raw("config.txt", "who = \"beta\"\n")?;

        assert_eq!(
            store.load_raw("alpha/config.txt")?,
            Some("who = \"alpha\"\n".to_owned())
        );
        assert_eq!(
            store.load_raw("beta/config.txt")?,
            Some("who = \"beta\"\n".to_owned())
        );
        assert_eq!(store.load_raw("config.txt")?, None);
        assert_eq!(
            alpha.load_raw("config.txt")?.as_deref(),
            Some("who = \"alpha\"\n")
        );
        assert_eq!(
            beta.load_raw("config.txt")?.as_deref(),
            Some("who = \"beta\"\n")
        );

        assert!(alpha.exists("config.txt"));
        assert!(alpha.delete("config.txt")?);
        assert!(!alpha.exists("config.txt"));
        assert!(beta.exists("config.txt"));
        Ok(())
    }

    #[test]
    fn scoped_file_store_resolves_under_the_plugin_root() -> SdkResult<()> {
        let root = make_temp_root("scoped");
        let _ = fs::remove_dir_all(&root);
        let store = FileConfigStore::new(&root);
        let plugin = ScopedConfigStore::new(&store, "demo");

        plugin.save_raw("config.txt", "enabled = true\n")?;
        assert_eq!(
            plugin.load_raw("config.txt")?.as_deref(),
            Some("enabled = true\n")
        );
        assert!(root.join("demo").join("config.txt").is_file());
        assert!(!root.join("config.txt").exists());
        // The scope is a prefix, not an escape: the underlying store still rejects traversal.
        assert!(matches!(
            plugin.load_raw("../escape.txt"),
            Err(SdkError::ConfigError(_))
        ));

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn scoped_store_rejects_traversal_absolute_nul_and_empty_paths() {
        // A MemoryConfigStore accepts any key, so a rejection here proves the scoped view
        // enforces the contract itself rather than leaning on the host's store.
        let store = MemoryConfigStore::new();
        let plugin = ScopedConfigStore::new(&store, "demo");

        for bad_path in [
            "",
            ".",
            "./",
            "..",
            "../outside.toml",
            "sub/../../outside.toml",
            "/etc/passwd",
            "bad\0path.toml",
        ] {
            assert!(
                matches!(plugin.load_raw(bad_path), Err(SdkError::ConfigError(_))),
                "load_raw should reject {bad_path:?}"
            );
            assert!(
                matches!(
                    plugin.save_raw(bad_path, "x"),
                    Err(SdkError::ConfigError(_))
                ),
                "save_raw should reject {bad_path:?}"
            );
            assert!(
                matches!(plugin.delete(bad_path), Err(SdkError::ConfigError(_))),
                "delete should reject {bad_path:?}"
            );
            assert!(
                !plugin.exists(bad_path),
                "exists should be false for {bad_path:?}"
            );
        }

        // Normalization still collapses `.` segments inside an otherwise valid path.
        assert!(plugin.save_raw("nested/./config.txt", "ok").is_ok());
        assert_eq!(
            store
                .load_raw("demo/nested/config.txt")
                .ok()
                .flatten()
                .as_deref(),
            Some("ok")
        );
    }

    #[test]
    fn memory_store_poisoned_lock_maps_to_config_error() {
        let store = Arc::new(MemoryConfigStore::new());
        let poisoner = Arc::clone(&store);
        let handle = std::thread::spawn(move || {
            let _guard = poisoner.entries.write();
            panic!("intentional lock poison");
        });
        let _ = handle.join();

        assert!(matches!(
            store.load_raw("a.toml"),
            Err(SdkError::ConfigError(_))
        ));
        assert!(matches!(
            store.save_raw("a.toml", "x"),
            Err(SdkError::ConfigError(_))
        ));
        assert!(matches!(
            store.delete("a.toml"),
            Err(SdkError::ConfigError(_))
        ));
        assert!(!store.exists("a.toml"));
    }

    #[test]
    fn load_or_default_raw_writes_when_missing_and_preserves_existing() -> SdkResult<()> {
        let store = MemoryConfigStore::new();

        let first = load_or_default_raw(&store, "plugin.toml", "enabled = true\n")?;
        assert_eq!(first, "enabled = true\n");
        assert!(store.exists("plugin.toml"));

        store.save_raw("plugin.toml", "enabled = false\n")?;
        let second = load_or_default_raw(&store, "plugin.toml", "enabled = true\n")?;
        assert_eq!(second, "enabled = false\n");
        Ok(())
    }

    #[test]
    fn file_store_atomic_round_trip() -> SdkResult<()> {
        assert_send_sync::<FileConfigStore>();
        let root = make_temp_root("roundtrip");
        let _ = fs::remove_dir_all(&root);
        let store = FileConfigStore::new(&root);
        assert_eq!(store.root(), root.as_path());

        assert!(!store.exists("nested/config.toml"));
        assert_eq!(store.load_raw("nested/config.toml")?, None);

        store.save_raw("nested/config.toml", "port = 25565\n")?;
        assert!(store.exists("nested/config.toml"));
        assert_eq!(
            store.load_raw("nested/config.toml")?,
            Some("port = 25565\n".to_owned())
        );

        let tmp_sibling = root
            .join("nested")
            .join(format!("config.toml.tmp.{}", std::process::id()));
        assert!(!tmp_sibling.exists());

        store.save_raw("nested/config.toml", "port = 25566\n")?;
        assert_eq!(
            store.load_raw("nested/config.toml")?,
            Some("port = 25566\n".to_owned())
        );

        let loaded = load_or_default_raw(&store, "nested/default.yaml", "mode: survival\n")?;
        assert_eq!(loaded, "mode: survival\n");
        assert!(store.exists("nested/default.yaml"));

        assert!(store.delete("nested/config.toml")?);
        assert!(!store.exists("nested/config.toml"));
        assert!(!store.delete("nested/config.toml")?);

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn file_store_rejects_path_traversal_and_absolute_paths() {
        let root = make_temp_root("traversal");
        let store = FileConfigStore::new(&root);

        for bad_path in [
            "",
            ".",
            "./",
            "..",
            "../outside.toml",
            "sub/../../outside.toml",
            "/etc/passwd",
            "bad\0path.toml",
        ] {
            assert!(
                matches!(store.load_raw(bad_path), Err(SdkError::ConfigError(_))),
                "load_raw should reject {bad_path:?}"
            );
            assert!(
                matches!(store.save_raw(bad_path, "x"), Err(SdkError::ConfigError(_))),
                "save_raw should reject {bad_path:?}"
            );
            assert!(
                matches!(store.delete(bad_path), Err(SdkError::ConfigError(_))),
                "delete should reject {bad_path:?}"
            );
            assert!(
                !store.exists(bad_path),
                "exists should be false for {bad_path:?}"
            );
        }
    }
}
