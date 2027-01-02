//! SQLite-authoritative project storage and command execution for AI Video Studio.

mod error;
mod json;
pub mod media_path;
mod model;
pub mod safe_fs;
mod store;
pub mod time;

pub use error::{CoreError, Result};
pub use json::{canonical_json, parse_strict_json};
pub use model::{
    Command, CommandBatch, CommandOrigin, CommandReceipt, EntityDraft, EntityId, EntityKind,
    EntitySnapshot, MediaAvailability, MediaLocation, MediaLocationKind, Preview, ProjectConfig,
    ProjectInfo,
};
pub use safe_fs::SafeProjectMediaRoot;
pub use store::{BackupReceipt, Store};
