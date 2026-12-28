use rustatio_core::faker::FakerError;

/// Failure of a desktop operation. Tauri commands and MCP turn it into text at their boundary.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Instance {0} not found")]
    NotFound(u32),
    #[error(
        "Cannot delete watch folder instance. Delete the torrent file from the watch folder instead."
    )]
    WatchProtected,
    #[error("Cannot update config while faker is running")]
    Running,
    #[error("Failed to create faker: {0}")]
    Create(FakerError),
    #[error("Failed to update faker config: {0}")]
    UpdateConfig(FakerError),
    /// Rejected input, such as invalid proxy settings or a conflicting workflow library.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Persistence(String),
}

impl From<AppError> for String {
    fn from(error: AppError) -> Self {
        error.to_string()
    }
}
