use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::error::SdkResult;
use crate::plugin::{ServiceOwner, ServiceRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Trace => f.write_str("TRACE"),
            Self::Debug => f.write_str("DEBUG"),
            Self::Info => f.write_str("INFO"),
            Self::Warn => f.write_str("WARN"),
            Self::Error => f.write_str("ERROR"),
        }
    }
}

/// A host's log sink for plugin-facing lines, handed to plugins through `ServerContext::logger`
/// (and through it, [`BootstrapContext::log`]).
///
/// Implementing this trait is where a host answers "where do a plugin's log lines go"; the SDK
/// never prints plugin lines on its own. [`RecordingLogger`] satisfies the type but only keeps
/// entries in memory, so a host that returns it leaves every ordinary `info` and `warn` line
/// invisible to an operator. A production host backs this trait with the server console, the log
/// file, or the platform logger - [`LineLogger`] covers the console/file case over any
/// [`std::io::Write`] - or implements it directly over its own platform logger. Contained
/// handler-panic reports arrive on this same sink, so a silent sink hides those too.
pub trait PluginLogger: Send + Sync {
    fn log(&self, level: LogLevel, plugin: &str, message: &str);

    fn trace(&self, plugin: &str, message: &str) {
        self.log(LogLevel::Trace, plugin, message);
    }

    fn debug(&self, plugin: &str, message: &str) {
        self.log(LogLevel::Debug, plugin, message);
    }

    fn info(&self, plugin: &str, message: &str) {
        self.log(LogLevel::Info, plugin, message);
    }

    fn warn(&self, plugin: &str, message: &str) {
        self.log(LogLevel::Warn, plugin, message);
    }

    fn error(&self, plugin: &str, message: &str) {
        self.log(LogLevel::Error, plugin, message);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LogEntry {
    pub level: LogLevel,
    pub plugin: String,
    pub message: String,
}

/// Test and diagnostic logger: it retains every line in memory and writes nowhere.
///
/// This is the default the reference host hands to plugins (see
/// [`crate::live_host::LiveServerHost`]) because tests read the entries back with [`entries`]
/// and [`take_entries`]. That default is deliberate and is not a production sink: an operator
/// sees nothing that lands here. Use it to assert and to inspect; implement [`PluginLogger`]
/// over the real server log for a production host.
///
/// [`entries`]: RecordingLogger::entries
/// [`take_entries`]: RecordingLogger::take_entries
#[derive(Debug, Default)]
pub struct RecordingLogger {
    entries: Mutex<Vec<LogEntry>>,
}

impl RecordingLogger {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_entries(&self) -> MutexGuard<'_, Vec<LogEntry>> {
        match self.entries.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn entries(&self) -> Vec<LogEntry> {
        self.lock_entries().clone()
    }

    pub fn take_entries(&self) -> Vec<LogEntry> {
        std::mem::take(&mut *self.lock_entries())
    }

    pub fn clear(&self) {
        self.lock_entries().clear();
    }

    pub fn len(&self) -> usize {
        self.lock_entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock_entries().is_empty()
    }
}

impl PluginLogger for RecordingLogger {
    fn log(&self, level: LogLevel, plugin: &str, message: &str) {
        self.lock_entries().push(LogEntry {
            level,
            plugin: plugin.to_string(),
            message: message.to_string(),
        });
    }
}

/// Line-oriented production sink: writes `[LEVEL] plugin: message` to any [`std::io::Write`].
///
/// This is the non-recording counterpart of [`RecordingLogger`]. Back it with stdout, stderr, or
/// an opened log file to give operators the plugin lines the SDK itself never prints. The host
/// owns the choice: on the reference host the injection point is
/// [`LiveServerHost::with_logger`](crate::live_host::LiveServerHost::with_logger), and the sink
/// then also receives contained-fault reports.
///
/// Lines carry no timestamp or thread: the writer is expected to be a sink that stamps its own
/// lines, or the embedder implements [`PluginLogger`] directly when it needs more. Write errors
/// are swallowed on purpose - a full disk must not fail a plugin action or interrupt fault
/// containment - so check the file out of band if the log matters.
#[derive(Default)]
pub struct LineLogger<W> {
    writer: Mutex<W>,
}

impl<W: Write + Send> LineLogger<W> {
    pub fn new(writer: W) -> Self {
        Self {
            writer: Mutex::new(writer),
        }
    }

    fn lock_writer(&self) -> MutexGuard<'_, W> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Flushes whatever the writer buffers; a no-op for unbuffered sinks.
    pub fn flush(&self) {
        let mut writer = self.lock_writer();
        let _ = writer.flush();
    }

    /// Returns the writer, e.g. to close a file or split a buffer back out.
    pub fn into_inner(self) -> W {
        match self.writer.into_inner() {
            Ok(writer) => writer,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl<W: Write + Send> PluginLogger for LineLogger<W> {
    fn log(&self, level: LogLevel, plugin: &str, message: &str) {
        let mut writer = self.lock_writer();
        let _ = writeln!(writer, "[{level}] {plugin}: {message}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LifecyclePhase {
    CommandsRegister,
    DatapackDiscover,
    Reload,
    Shutdown,
}

pub struct BootstrapContext {
    plugin_name: String,
    data_dir: PathBuf,
    logger: Arc<dyn PluginLogger>,
    services: ServiceRegistry,
}

impl BootstrapContext {
    pub fn new(
        plugin_name: impl Into<String>,
        data_dir: impl Into<PathBuf>,
        logger: Arc<dyn PluginLogger>,
        services: ServiceRegistry,
    ) -> Self {
        Self {
            plugin_name: plugin_name.into(),
            data_dir: data_dir.into(),
            logger,
            services,
        }
    }

    pub fn plugin_name(&self) -> &str {
        &self.plugin_name
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn logger(&self) -> &Arc<dyn PluginLogger> {
        &self.logger
    }

    pub fn services(&self) -> &ServiceRegistry {
        &self.services
    }

    pub fn services_mut(&mut self) -> &mut ServiceRegistry {
        &mut self.services
    }

    /// Registers `service` under this bootstrap's plugin name.
    pub fn register_service<T: Send + Sync + 'static>(&mut self, service: Arc<T>) -> SdkResult<()> {
        self.services
            .register(ServiceOwner::new(&self.plugin_name), service)
    }

    pub fn into_services(self) -> ServiceRegistry {
        self.services
    }

    pub fn log(&self, level: LogLevel, message: &str) {
        self.logger.log(level, &self.plugin_name, message);
    }
}

pub trait PluginBootstrap: Send + Sync {
    fn bootstrap(&mut self, ctx: &mut BootstrapContext) -> SdkResult<()>;
}

pub type LifecycleHandler = Box<dyn FnMut() -> SdkResult<()> + Send + Sync>;

struct RegisteredHandler {
    plugin: String,
    handler: LifecycleHandler,
}

#[derive(Default)]
pub struct LifecycleEventManager {
    handlers: BTreeMap<LifecyclePhase, Vec<RegisteredHandler>>,
}

impl LifecycleEventManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_handler(
        &mut self,
        phase: LifecyclePhase,
        plugin: impl Into<String>,
        handler: LifecycleHandler,
    ) {
        self.handlers
            .entry(phase)
            .or_default()
            .push(RegisteredHandler {
                plugin: plugin.into(),
                handler,
            });
    }

    pub fn fire(&mut self, phase: LifecyclePhase) -> SdkResult<usize> {
        let Some(entries) = self.handlers.get_mut(&phase) else {
            return Ok(0);
        };
        let mut invoked = 0;
        for entry in entries.iter_mut() {
            (entry.handler)()?;
            invoked += 1;
        }
        Ok(invoked)
    }

    pub fn unregister_plugin(&mut self, plugin: &str) -> usize {
        let mut removed = 0;
        for entries in self.handlers.values_mut() {
            let before = entries.len();
            entries.retain(|entry| entry.plugin != plugin);
            removed += before - entries.len();
        }
        removed
    }

    pub fn handler_count(&self, phase: LifecyclePhase) -> usize {
        self.handlers.get(&phase).map_or(0, Vec::len)
    }

    pub fn total_handlers(&self) -> usize {
        self.handlers.values().map(Vec::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestBootstrap {
        ran: bool,
    }

    impl PluginBootstrap for TestBootstrap {
        fn bootstrap(&mut self, ctx: &mut BootstrapContext) -> SdkResult<()> {
            ctx.log(LogLevel::Info, "bootstrapping");
            ctx.register_service::<u32>(Arc::new(42))?;
            self.ran = true;
            Ok(())
        }
    }

    #[test]
    fn recording_logger_captures_and_clears_entries() {
        let logger = RecordingLogger::new();
        assert!(logger.is_empty());

        logger.trace("alpha", "t");
        logger.debug("alpha", "d");
        logger.info("alpha", "i");
        logger.warn("beta", "w");
        logger.error("beta", "e");

        assert_eq!(logger.len(), 5);
        let entries = logger.entries();
        assert_eq!(entries[0].level, LogLevel::Trace);
        assert_eq!(entries[4].level, LogLevel::Error);
        assert_eq!(entries[4].plugin, "beta");

        let taken = logger.take_entries();
        assert_eq!(taken.len(), 5);
        assert!(logger.is_empty());
    }

    fn locked<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
        slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn line_logger_formats_lines_and_swallows_write_errors() {
        struct Buffer(Arc<Mutex<Vec<u8>>>);

        impl Write for Buffer {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                locked(&self.0).extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buffer = Arc::new(Mutex::new(Vec::new()));
        let logger = LineLogger::new(Buffer(Arc::clone(&buffer)));
        logger.info("alpha", "hello");
        logger.warn("beta", "careful");
        logger.flush();

        let written = String::from_utf8_lossy(&locked(&buffer)).into_owned();
        assert_eq!(written, "[INFO] alpha: hello\n[WARN] beta: careful\n");

        let recovered = LineLogger::new(Buffer(Arc::clone(&buffer))).into_inner();
        assert!(Arc::ptr_eq(&recovered.0, &buffer));

        struct Broken;

        impl Write for Broken {
            fn write(&mut self, _bytes: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk full"))
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        // A broken sink must not fail a plugin action or break fault containment.
        LineLogger::new(Broken).error("alpha", "must not panic");
        LineLogger::new(Broken).flush();
    }

    #[test]
    fn bootstrap_context_provides_logger_dir_and_services() {
        let logger = Arc::new(RecordingLogger::new());
        let mut ctx = BootstrapContext::new(
            "my-plugin",
            "/var/lib/sunrise/plugins/my-plugin",
            logger.clone(),
            ServiceRegistry::new(),
        );
        assert_eq!(ctx.plugin_name(), "my-plugin");
        assert_eq!(
            ctx.data_dir(),
            Path::new("/var/lib/sunrise/plugins/my-plugin")
        );

        let mut bootstrap = TestBootstrap { ran: false };
        let res = bootstrap.bootstrap(&mut ctx);
        assert!(res.is_ok());
        assert!(bootstrap.ran);
        assert_eq!(ctx.services().get::<u32>().as_deref(), Some(&42));
        assert_eq!(logger.entries().len(), 1);
        assert_eq!(logger.entries()[0].message, "bootstrapping");
    }

    #[test]
    fn lifecycle_manager_fires_and_unregisters() {
        let mut mgr = LifecycleEventManager::new();
        let counter = Arc::new(AtomicUsize::new(0));

        let c1 = counter.clone();
        mgr.register_handler(
            LifecyclePhase::CommandsRegister,
            "alpha",
            Box::new(move || {
                c1.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        );

        let c2 = counter.clone();
        mgr.register_handler(
            LifecyclePhase::CommandsRegister,
            "beta",
            Box::new(move || {
                c2.fetch_add(10, Ordering::SeqCst);
                Ok(())
            }),
        );

        mgr.register_handler(LifecyclePhase::Shutdown, "alpha", Box::new(|| Ok(())));

        assert_eq!(mgr.total_handlers(), 3);
        assert_eq!(mgr.fire(LifecyclePhase::CommandsRegister), Ok(2));
        assert_eq!(counter.load(Ordering::SeqCst), 11);
        assert_eq!(mgr.fire(LifecyclePhase::DatapackDiscover), Ok(0));

        let removed = mgr.unregister_plugin("alpha");
        assert_eq!(removed, 2);
        assert_eq!(mgr.handler_count(LifecyclePhase::CommandsRegister), 1);
        assert_eq!(mgr.handler_count(LifecyclePhase::Shutdown), 0);
        assert_eq!(mgr.fire(LifecyclePhase::CommandsRegister), Ok(1));
        assert_eq!(counter.load(Ordering::SeqCst), 21);
    }

    #[test]
    fn lifecycle_manager_propagates_handler_error() {
        let mut mgr = LifecycleEventManager::new();
        mgr.register_handler(
            LifecyclePhase::Reload,
            "broken",
            Box::new(|| Err(SdkError::PluginError("reload failed".to_string()))),
        );
        mgr.register_handler(LifecyclePhase::Reload, "after", Box::new(|| Ok(())));

        let result = mgr.fire(LifecyclePhase::Reload);
        assert_eq!(
            result,
            Err(SdkError::PluginError("reload failed".to_string()))
        );
    }
}
