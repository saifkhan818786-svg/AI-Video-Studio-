use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("project file does not exist")]
    ProjectNotFound,
    #[error("project is already open for writing")]
    ProjectInUse,
    #[error("unsupported project schema version: {0}")]
    UnsupportedSchemaVersion(i64),
    #[error("project application ID does not match")]
    WrongApplicationId,
    #[error("SQLite foreign keys could not be enabled")]
    ForeignKeysUnavailable,
    #[error("project schema fingerprint does not match this implementation")]
    SchemaMismatch,
    #[error("invalid request: {0}")]
    InvalidCommand(String),
    #[error("command batch is empty")]
    EmptyBatch,
    #[error("request exceeds a supported size limit")]
    LimitExceeded,
    #[error("entity was not found: {0}")]
    EntityNotFound(String),
    #[error("revision conflict: expected {expected}, found {actual}")]
    RevisionConflict { expected: i64, actual: i64 },
    #[error("transaction ID was reused with different request data")]
    IdempotencyConflict,
    #[error("transaction outcome is unknown for {0}; reopen the project and retry the identical request")]
    TransactionOutcomeUnknown(String),
    #[error("history target is not the next valid undo/redo action")]
    HistoryConflict,
    #[error("there is no edit to undo")]
    NothingToUndo,
    #[error("there is no edit to redo")]
    NothingToRedo,
    #[error("edit has no effective changes")]
    NothingChanged,
    #[error("invalid time value")]
    InvalidTime,
    #[error("project integrity check failed")]
    CorruptProject,
    #[error("SQLite operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON operation failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "file was published at {path}, but directory durability could not be confirmed: {reason}"
    )]
    PublishedButNotDurable { path: PathBuf, reason: String },
    #[error("I/O operation failed: {0}")]
    Io(#[from] std::io::Error),
}
