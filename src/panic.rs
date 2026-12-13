//! Panic containment and fault accounting for event dispatch.
//!
//! Handler panics are caught at the dispatch boundary so a faulty plugin cannot unwind through
//! the host. Containment requires this crate to be built with `panic = "unwind"`; under
//! `panic = "abort"` the process terminates before a guard can run, so the crate refuses to
//! build in that mode instead of silently losing the guarantee.
//!
//! Reporting is deliberately panic-free: a payload is reduced to a redacted message (string
//! payloads only, control characters removed, length capped), the logger call and the optional
//! fault hook each run inside their own `catch_unwind`, and stderr is the last-resort fallback.
//! Faults are counted in a process-wide atomic, and [`set_fault_hook`] lets the per-bus fault
//! ring (see [`crate::event::EventBus::faults`]) observe each one without widening this path.

use std::any::Any;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use crate::lifecycle::PluginLogger;

#[cfg(panic = "abort")]
compile_error!(
    "sunrise-plugin-sdk requires panic = \"unwind\": handler faults cannot be contained under panic = \"abort\""
);

/// Upper bound on a redacted payload, in bytes; keeps a hostile panic message out of logs.
const MAX_PANIC_MESSAGE_BYTES: usize = 256;

static HANDLER_FAULTS: AtomicU64 = AtomicU64::new(0);

/// One captured handler fault as the containment path sees it, before the bus enriches it into
/// the public [`crate::event::FaultRecord`]. `message` is already redacted; never log the raw
/// payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PanicReport {
    pub(crate) plugin: String,
    pub(crate) subscription: u64,
    pub(crate) event: &'static str,
    pub(crate) message: String,
    pub(crate) total: u64,
}

type FaultHook = Arc<dyn Fn(&PanicReport) + Send + Sync>;

static FAULT_HOOK: RwLock<Option<FaultHook>> = RwLock::new(None);

/// Number of handler faults contained since process start.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn fault_count() -> u64 {
    HANDLER_FAULTS.load(Ordering::Relaxed)
}

/// Installs the process-wide fault hook the per-bus fault ring reads faults from. Replaces any hook.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn set_fault_hook(hook: FaultHook) {
    let mut slot = FAULT_HOOK.write().unwrap_or_else(PoisonError::into_inner);
    *slot = Some(hook);
}

/// Records one contained handler fault: counts it, logs it, and offers it to the fault hook.
///
/// `logger` may be `None` for dispatch paths without a plugin logger (level events); the stderr
/// fallback still runs. Neither a panicking logger nor a panicking hook can break containment.
pub(crate) fn record_fault(
    logger: Option<&dyn PluginLogger>,
    plugin: &str,
    subscription: u64,
    event: &'static str,
    payload: &(dyn Any + Send),
) -> PanicReport {
    let total = HANDLER_FAULTS.fetch_add(1, Ordering::Relaxed) + 1;
    let record = PanicReport {
        plugin: redact(plugin),
        subscription,
        event,
        message: redact(payload_message(payload)),
        total,
    };
    log_record(logger, &record);
    notify_hook(&record);
    record
}

/// Describes a panic payload without running arbitrary `Display`/`Debug` code.
fn payload_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&'static str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.as_str()
    } else {
        "<non-string panic payload>"
    }
}

/// Keeps control characters out of logs and caps length at a char boundary.
fn redact(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.len() >= MAX_PANIC_MESSAGE_BYTES {
            out.push('…');
            break;
        }
        out.push(if ch.is_control() { ' ' } else { ch });
    }
    out
}

fn log_record(logger: Option<&dyn PluginLogger>, record: &PanicReport) {
    let line = format!(
        "contained handler panic in plugin '{}' (subscription {}) while dispatching {}: {} [fault #{}]",
        record.plugin, record.subscription, record.event, record.message, record.total
    );
    let logged = logger.map(|logger| {
        catch_unwind(AssertUnwindSafe(|| {
            logger.error(record.plugin.as_str(), &line)
        }))
        .is_ok()
    });
    if !matches!(logged, Some(true)) {
        // The fallback ignores write errors: reporting must never become a second fault.
        let _ = writeln!(std::io::stderr(), "[sunrise-plugin-sdk] {line}");
    }
}

fn notify_hook(record: &PanicReport) {
    let hook = FAULT_HOOK
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if let Some(hook) = hook {
        let _ = catch_unwind(AssertUnwindSafe(|| hook(record)));
    }
}
