//! v3.8.0 foreign-host seam: a host written from scratch registers a command and a service
//! through `CommandHost`, dispatches a command, and tears both registries down.
//!
//! The double lives in `tests/support/foreign_host.rs` and never touches `LiveServerHost` or
//! `MockServer`, so this target proves the public traits are implementable downstream.

#[path = "support/foreign_host.rs"]
mod foreign_host;
