//! Operational host contracts: fault governance, metrics snapshots, audit sinks, drain state,
//! and plugin service contracts.

use std::collections::BTreeMap;

use crate::error::SdkResult;
use crate::plugin::ApiVersion;

/// Kind of fault observed while running a plugin.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum FaultKind {
    Panic,
    TickOverrun,
    Error,
    Timeout,
    QuotaExceeded,
    #[default]
    Other,
}

impl FaultKind {
    pub const fn new() -> Self {
        Self::Other
    }
}

/// Current health classification of one plugin.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PluginHealth {
    #[default]
    Healthy,
    Degraded,
    Failing,
    Quarantined,
}

impl PluginHealth {
    pub const fn new() -> Self {
        Self::Healthy
    }

    pub const fn is_healthy(self) -> bool {
        matches!(self, Self::Healthy)
    }
}

/// Host surface that tracks plugin faults and health transitions.
pub trait FaultGovernor {
    fn record_fault(&mut self, plugin: &str, kind: FaultKind, detail: &str);

    fn plugin_health(&self, plugin: &str) -> PluginHealth;

    fn fault_history(&self, plugin: &str, limit: usize) -> Vec<FaultKind>;

    fn reset_plugin(&mut self, plugin: &str);
}

/// Point-in-time numeric metrics from the host.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MetricSnapshot {
    pub tick: u64,
    pub timestamp_millis: u64,
    pub metrics: BTreeMap<String, f64>,
}

impl MetricSnapshot {
    pub fn new(tick: u64) -> Self {
        Self {
            tick,
            timestamp_millis: 0,
            metrics: BTreeMap::new(),
        }
    }

    pub fn with_timestamp_millis(mut self, timestamp_millis: u64) -> Self {
        self.timestamp_millis = timestamp_millis;
        self
    }

    pub fn with_metric(mut self, name: impl Into<String>, value: f64) -> Self {
        self.metrics.insert(name.into(), value);
        self
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        self.metrics.get(name).copied()
    }
}

/// One append-only audit event.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AuditRecord {
    pub timestamp_millis: u64,
    pub plugin: String,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub detail: Option<String>,
    pub success: bool,
}

impl AuditRecord {
    pub fn new(
        plugin: impl Into<String>,
        actor: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            timestamp_millis: 0,
            plugin: plugin.into(),
            actor: actor.into(),
            action: action.into(),
            target: None,
            detail: None,
            success: true,
        }
    }

    pub fn with_timestamp_millis(mut self, timestamp_millis: u64) -> Self {
        self.timestamp_millis = timestamp_millis;
        self
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn with_success(mut self, success: bool) -> Self {
        self.success = success;
        self
    }
}

/// Host surface for recording audit events.
pub trait AuditSink {
    fn record(&mut self, record: AuditRecord) -> SdkResult<()>;

    fn flush(&mut self) -> SdkResult<()> {
        Ok(())
    }
}

/// Server or plugin drain lifecycle phase.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DrainPhase {
    #[default]
    Running,
    Draining,
    Drained,
    Stopped,
}

impl DrainPhase {
    pub const fn new() -> Self {
        Self::Running
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Drained | Self::Stopped)
    }
}

/// Declaration of a service a plugin provides or requires.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ServiceContract {
    pub name: String,
    pub provider: String,
    pub api_version: Option<ApiVersion>,
    pub required: bool,
    pub description: Option<String>,
}

impl ServiceContract {
    pub fn new(name: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            provider: provider.into(),
            api_version: None,
            required: true,
            description: None,
        }
    }

    pub fn with_api_version(mut self, api_version: ApiVersion) -> Self {
        self.api_version = Some(api_version);
        self
    }

    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Resolved load order and per-plugin failures for a startup pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct LoadPlan {
    pub order: Vec<String>,
    pub failures: BTreeMap<String, String>,
    pub contracts: Vec<ServiceContract>,
}

impl LoadPlan {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_order(mut self, order: Vec<String>) -> Self {
        self.order = order;
        self
    }

    pub fn with_contracts(mut self, contracts: Vec<ServiceContract>) -> Self {
        self.contracts = contracts;
        self
    }

    pub fn record_failure(mut self, plugin: impl Into<String>, reason: impl Into<String>) -> Self {
        self.failures.insert(plugin.into(), reason.into());
        self
    }

    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }
}
