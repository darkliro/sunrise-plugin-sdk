//! World snapshot and world lifecycle host contracts.

use std::fmt;
use std::path::PathBuf;

use crate::config::validate_relative_path;
use crate::environment::Environment;
use crate::error::SdkResult;
use crate::identity::WorldId;

crate::plugin::define_owned_owner!(
    /// Owned, generation-tagged snapshot token; only
    /// [`PluginContext`](crate::manager::PluginContext) mints one.
    SnapshotOwner
);

/// On-disk shape of a world snapshot artifact.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SnapshotFormat {
    #[default]
    TarGz,
    Zip,
    Directory,
}

impl SnapshotFormat {
    pub const fn new() -> Self {
        Self::TarGz
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
            Self::Directory => "",
        }
    }
}

/// A queued world snapshot request. `path` is relative and cannot escape the snapshot root.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct SnapshotRequest {
    pub world: WorldId,
    pub path: PathBuf,
    pub format: SnapshotFormat,
    pub include_entities: bool,
}

impl SnapshotRequest {
    pub fn new(world: WorldId, path: impl Into<String>, format: SnapshotFormat) -> SdkResult<Self> {
        let raw = path.into();
        let relative = validate_relative_path(&raw)?;
        Ok(Self {
            world,
            path: relative,
            format,
            include_entities: true,
        })
    }

    pub fn with_include_entities(mut self, include_entities: bool) -> Self {
        self.include_entities = include_entities;
        self
    }
}

/// Identifier of a queued or completed snapshot job.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SnapshotJobId(pub u64);

impl SnapshotJobId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }
}

/// A produced snapshot artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct SnapshotArtifact {
    pub job: SnapshotJobId,
    pub world: WorldId,
    pub path: PathBuf,
    pub format: SnapshotFormat,
    pub size_bytes: u64,
    pub checksum: Option<String>,
}

impl SnapshotArtifact {
    pub fn new(
        job: SnapshotJobId,
        world: WorldId,
        path: impl Into<PathBuf>,
        format: SnapshotFormat,
        size_bytes: u64,
    ) -> Self {
        Self {
            job,
            world,
            path: path.into(),
            format,
            size_bytes,
            checksum: None,
        }
    }

    pub fn with_checksum(mut self, checksum: impl Into<String>) -> Self {
        self.checksum = Some(checksum.into());
        self
    }
}

/// Why a snapshot job failed or was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SnapshotError {
    InvalidRequest(String),
    NotFound(String),
    Busy(String),
    Io(String),
    Failed(String),
    Cancelled,
}

impl SnapshotError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(msg) => write!(f, "invalid snapshot request: {msg}"),
            Self::NotFound(msg) => write!(f, "snapshot not found: {msg}"),
            Self::Busy(msg) => write!(f, "snapshot busy: {msg}"),
            Self::Io(msg) => write!(f, "snapshot I/O error: {msg}"),
            Self::Failed(msg) => write!(f, "snapshot failed: {msg}"),
            Self::Cancelled => write!(f, "snapshot cancelled"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Terminal state of one snapshot job.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SnapshotOutcome {
    Completed(SnapshotArtifact),
    Failed(SnapshotError),
    Cancelled,
}

impl SnapshotOutcome {
    pub fn completed(artifact: SnapshotArtifact) -> Self {
        Self::Completed(artifact)
    }
}

/// Result record returned by [`WorldSnapshotHost::take_snapshot_results`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct SnapshotResult {
    pub job: SnapshotJobId,
    pub outcome: SnapshotOutcome,
}

impl SnapshotResult {
    pub fn new(job: SnapshotJobId, outcome: SnapshotOutcome) -> Self {
        Self { job, outcome }
    }

    pub fn is_completed(&self) -> bool {
        matches!(self.outcome, SnapshotOutcome::Completed(_))
    }

    pub fn artifact(&self) -> Option<&SnapshotArtifact> {
        match &self.outcome {
            SnapshotOutcome::Completed(artifact) => Some(artifact),
            _ => None,
        }
    }
}

/// Owner-bound host surface for asynchronous world snapshots.
pub trait WorldSnapshotHost {
    fn snapshot_world(
        &mut self,
        owner: &SnapshotOwner,
        request: SnapshotRequest,
    ) -> SdkResult<SnapshotJobId>;

    fn take_snapshot_results(&mut self, owner: &SnapshotOwner) -> Vec<SnapshotResult>;

    fn cancel_snapshot(&mut self, owner: &SnapshotOwner, job: SnapshotJobId) -> SdkResult<bool>;

    fn remove_snapshot_archive(
        &mut self,
        owner: &SnapshotOwner,
        job: SnapshotJobId,
    ) -> SdkResult<bool>;
}

/// Specification for provisioning a new world.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct WorldSpec {
    pub id: WorldId,
    pub environment: Environment,
    pub generator: Option<String>,
    pub seed: Option<i64>,
    pub structures: bool,
}

impl WorldSpec {
    pub fn new(id: WorldId) -> Self {
        Self {
            id,
            environment: Environment::Normal,
            generator: None,
            seed: None,
            structures: true,
        }
    }

    pub fn with_environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_generator(mut self, generator: impl Into<String>) -> Self {
        self.generator = Some(generator.into());
        self
    }

    pub fn with_seed(mut self, seed: i64) -> Self {
        self.seed = Some(seed);
        self
    }

    pub fn with_structures(mut self, structures: bool) -> Self {
        self.structures = structures;
        self
    }
}

/// Plan for resetting an existing world, optionally with a new seed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ResetPlan {
    pub world: WorldId,
    pub seed: Option<i64>,
    pub regenerate: bool,
    pub preserve_settings: bool,
}

impl ResetPlan {
    pub fn new(world: WorldId) -> Self {
        Self {
            world,
            seed: None,
            regenerate: true,
            preserve_settings: true,
        }
    }

    pub fn with_seed(mut self, seed: i64) -> Self {
        self.seed = Some(seed);
        self
    }

    pub fn with_regenerate(mut self, regenerate: bool) -> Self {
        self.regenerate = regenerate;
        self
    }

    pub fn with_preserve_settings(mut self, preserve_settings: bool) -> Self {
        self.preserve_settings = preserve_settings;
        self
    }
}

/// Host surface for provisioning, resetting, and deleting worlds.
pub trait WorldLifecycleHost {
    fn provision(&mut self, spec: WorldSpec) -> SdkResult<WorldId>;

    fn reset(&mut self, plan: ResetPlan) -> SdkResult<()>;

    fn delete(&mut self, world: &WorldId) -> SdkResult<bool>;
}
