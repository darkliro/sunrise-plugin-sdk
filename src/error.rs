use std::fmt;

pub type SdkResult<T> = Result<T, SdkError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdkError {
    InvalidUuid(String),
    InvalidWorldId(String),
    PermissionDenied { node: String },
    ServiceNotFound(String),
    InvalidArgument(String),
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUuid(v) => write!(f, "invalid UUID: {v}"),
            Self::InvalidWorldId(v) => write!(f, "invalid world id: {v}"),
            Self::PermissionDenied { node } => write!(f, "permission denied: {node}"),
            Self::ServiceNotFound(name) => write!(f, "service not found: {name}"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
        }
    }
}

impl std::error::Error for SdkError {}
