use rustatio_core::faker::FakerError;

/// Failure of a server operation. HTTP and MCP turn it into text at their boundary.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("Instance not found")]
    NotFound,
    #[error("Duplicate torrent skipped: already imported as instance {existing_id}")]
    Duplicate { existing_id: String },
    #[error(
        "Cannot delete watch folder instance. Delete the torrent file from the watch folder instead, or use force delete."
    )]
    WatchProtected,
    /// Rejected input, such as invalid proxy settings or a conflicting workflow library.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Persistence(String),
    #[error(transparent)]
    Faker(#[from] FakerError),
}

impl ServiceError {
    /// Message for batch results, where the instance has to be named.
    pub fn message_for(&self, id: &str) -> String {
        match self {
            Self::NotFound => format!("Instance {id} not found"),
            _ => self.to_string(),
        }
    }
}

impl From<ServiceError> for String {
    fn from(error: ServiceError) -> Self {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::ServiceError;

    // The UI and MCP clients receive these messages as is.
    #[test]
    fn messages_are_stable() {
        assert_eq!(ServiceError::NotFound.to_string(), "Instance not found");
        assert_eq!(ServiceError::NotFound.message_for("abc"), "Instance abc not found");

        let duplicate = ServiceError::Duplicate { existing_id: "abc".to_string() };
        let expected = "Duplicate torrent skipped: already imported as instance abc";
        assert_eq!(duplicate.to_string(), expected);
        assert_eq!(duplicate.message_for("other"), expected);
    }
}
