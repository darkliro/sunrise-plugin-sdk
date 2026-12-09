use std::fmt;

pub type SdkResult<T> = Result<T, SdkError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdkError {
    InvalidUuid(String),
    InvalidWorldId(String),
    PermissionDenied { node: String },
    ServiceNotFound(String),
    InvalidArgument(String),
    InvalidNamespacedKey(String),
    InvalidProgress(String),
    TaskNotFound(u64),
    SlotOutOfBounds { slot: usize, size: usize },
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUuid(v) => write!(f, "invalid UUID: {v}"),
            Self::InvalidWorldId(v) => write!(f, "invalid world id: {v}"),
            Self::PermissionDenied { node } => write!(f, "permission denied: {node}"),
            Self::ServiceNotFound(name) => write!(f, "service not found: {name}"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
            Self::InvalidNamespacedKey(k) => write!(f, "invalid namespaced key: {k}"),
            Self::InvalidProgress(v) => write!(f, "invalid progress (must be 0.0..=1.0): {v}"),
            Self::TaskNotFound(id) => write!(f, "scheduled task not found: {id}"),
            Self::SlotOutOfBounds { slot, size } => {
                write!(f, "inventory slot {slot} out of bounds for size {size}")
            }
        }
    }
}

impl std::error::Error for SdkError {}
