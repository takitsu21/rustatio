//! Protocol-agnostic contracts shared by the Rustatio MCP hosts.
//!
//! The server and desktop app expose the same tools but use different state
//! backends and transports. This crate keeps the request types, tool metadata,
//! and pure helpers in one place without depending on either host.

mod catalog;
mod inputs;
mod presets;
mod view;

pub use catalog::{input_schema, tool, tool_description, tool_schema, InputKind, ToolSpec, TOOLS};
pub use inputs::{
    normalize_ids, normalize_tags, parse_ids, AddTorrentInput, BatchInput, BrowsePathsInput,
    DeleteInstancesInput, DeletePresetInput, DeleteWatchFileInput, GetInstanceInput, GetLogsInput,
    ListInstancesInput, PresetInput, SetDefaultPresetInput, UpdateDefaultConfigInput,
    UpdateInstancesInput, WatchConfigInput, WatchFileInput, WorkflowsInput, MAX_BATCH_SIZE,
};
pub use presets::{
    build_preset, clear_default_preset, default_from_preset, delete_preset, get_default_preset,
    guidelines_value, new_preset_id, now_iso8601, save_preset, set_default_preset, validate_preset,
    validate_settings, DefaultRecord, PresetRecord, PresetStore, PRESET_GUIDELINES,
};
pub use rustatio_core::{InstancePatch, PatchError};
pub use view::{
    browse_paths, decode_torrent_base64, list_value, log_value, sanitize_stats, BatchAction,
    DEFAULT_LIST_LIMIT, DEFAULT_LOG_LIMIT, MAX_LIST_LIMIT, MAX_LOG_LIMIT, MAX_TORRENT_BYTES,
};
