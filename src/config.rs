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

pub trait ConfigStore: Send + Sync {
    fn load_raw(&self, path: &str) -> SdkResult<Option<String>>;

    fn save_raw(&self, path: &str, contents: &str) -> SdkResult<()>;

    fn exists(&self, path: &str) -> bool;

    fn delete(&self, path: &str) -> SdkResult<bool>;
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

        Ok(self.root.join(relative))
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
