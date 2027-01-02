use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Asset,
    Track,
    Clip,
}

impl EntityKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Track => "track",
            Self::Clip => "clip",
        }
    }
}

/// Read-only snapshot of one authoritative entity row in the project database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitySnapshot {
    pub id: EntityId,
    pub kind: EntityKind,
    pub parent_id: Option<EntityId>,
    pub source_asset_id: Option<EntityId>,
    /// Canonical JSON payload. Exposed as text so callers cannot mutate project state.
    pub data_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandOrigin {
    Ui,
    Ai,
    System,
}

impl CommandOrigin {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::Ai => "ai",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EntityDraft {
    pub id: EntityId,
    pub name: String,
}

/// A validated locator for an asset's original media file. Paths are locators, not asset IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaLocation {
    pub kind: MediaLocationKind,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaLocationKind {
    /// Relative to the directory containing the .avs project file.
    ProjectRelative,
    /// Absolute path on the current host platform.
    ExternalAbsolute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAvailability {
    Online,
    Missing,
    Inaccessible,
    Unresolved,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Create a track using the project's transaction-owned monotonic ID allocator.
    CreateTrackAuto {
        name: String,
    },
    /// Create a source asset using the project's transaction-owned monotonic ID allocator.
    CreateAssetAuto {
        name: String,
    },
    /// Create a clip using the project's transaction-owned monotonic ID allocator.
    CreateClipAuto {
        track_id: EntityId,
        asset_id: EntityId,
        start_ticks: i64,
        source_in_ticks: i64,
        source_out_ticks: i64,
    },
    CreateTrack {
        track: EntityDraft,
    },
    RenameTrack {
        track_id: EntityId,
        name: String,
    },
    CreateAsset {
        asset: EntityDraft,
    },
    /// Create a clip with an explicit ID and a validated source asset.
    CreateClipFromAsset {
        id: EntityId,
        track_id: EntityId,
        asset_id: EntityId,
        start_ticks: i64,
        source_in_ticks: i64,
        source_out_ticks: i64,
    },
    /// Legacy clip creation retained for reading older projects and callers.
    CreateClip {
        id: EntityId,
        track_id: EntityId,
        start_ticks: i64,
        source_in_ticks: i64,
        source_out_ticks: i64,
    },
    MoveClip {
        clip_id: EntityId,
        track_id: EntityId,
        start_ticks: i64,
    },
    TrimClip {
        clip_id: EntityId,
        source_in_ticks: i64,
        source_out_ticks: i64,
    },
    /// Split a clip at a timeline position strictly inside its visible duration.
    SplitClip {
        clip_id: EntityId,
        split_at_ticks: i64,
    },
    /// Set or replace an asset's media locator. Filesystem validation is performed by Store.
    SetAssetLocation {
        asset_id: EntityId,
        location: MediaLocation,
    },
    /// Clear an asset's media locator without deleting the asset or its clips.
    ClearAssetLocation {
        asset_id: EntityId,
    },
    DeleteEntity {
        entity_id: EntityId,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandBatch {
    pub transaction_id: String,
    pub expected_revision: i64,
    pub origin: CommandOrigin,
    pub label: String,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectConfig {
    pub fps_num: u32,
    pub fps_den: u32,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    pub project_id: String,
    pub name: String,
    pub revision: i64,
    pub next_id: i64,
    pub clean_shutdown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandReceipt {
    pub transaction_id: String,
    pub revision: i64,
    pub affected_entities: Vec<EntityId>,
    pub replayed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub affected_entities: Vec<EntityId>,
    pub expected_revision: i64,
}
