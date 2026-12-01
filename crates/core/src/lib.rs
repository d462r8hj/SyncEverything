//! Core logic of Sync Everything. No GUI toolkit dependency.
//!
//! Everything in this crate is read-only: the only way to talk to Syncthing is
//! [`syncthing::Client`], which can only send `GET` requests to a loopback
//! address, and the file system is only listed, file contents are never opened
//! (the single exception is Syncthing's own `config.xml`).

pub mod conflicts;
pub mod health;
pub mod platform;
pub mod redundancy;
pub mod snapshot;
pub mod syncthing;

pub use health::{Health, Issue, IssueCode};
pub use snapshot::{Collector, LocalDetails, Snapshot};
