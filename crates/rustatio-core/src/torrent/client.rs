use rand::RngExt;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub enum ClientType {
    #[serde(rename = "utorrent")]
    UTorrent,
    #[serde(rename = "qbittorrent")]
    QBittorrent,
    #[serde(rename = "transmission")]
    Transmission,
    #[serde(rename = "deluge")]
    Deluge,
    #[serde(rename = "bittorrent")]
    BitTorrent,
    #[serde(rename = "rtorrent")]
    RTorrent,
}

/// Metadata about a torrent client for UI/API display
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientInfo {
    /// Machine-readable ID (e.g., "qbittorrent")
    pub id: String,
    /// Human-readable display name (e.g., "qBittorrent")
    pub name: String,
    /// Default version to use
    pub default_version: String,
    /// Available versions (newest first)
    pub versions: Vec<String>,
    /// Default port
    pub default_port: u16,
}

impl ClientType {
    /// Get all available client types
    pub fn all() -> Vec<Self> {
        vec![
            Self::UTorrent,
            Self::QBittorrent,
            Self::Transmission,
            Self::Deluge,
            Self::BitTorrent,
            Self::RTorrent,
        ]
    }

    /// Stable identifier used by APIs and the catalog.
    pub const fn id(&self) -> &'static str {
        match self {
            Self::UTorrent => "utorrent",
            Self::QBittorrent => "qbittorrent",
            Self::Transmission => "transmission",
            Self::Deluge => "deluge",
            Self::BitTorrent => "bittorrent",
            Self::RTorrent => "rtorrent",
        }
    }

    /// Get all client type IDs as strings
    pub fn all_ids() -> Vec<String> {
        Self::all().iter().map(|c| c.id().to_string()).collect()
    }

    /// Get all client infos
    pub fn all_infos() -> Vec<ClientInfo> {
        Self::all().iter().map(Self::info).collect()
    }

    /// Parse a client type from its string ID
    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|c| c.id() == id)
    }

    /// Get full metadata for this client type
    pub fn info(&self) -> ClientInfo {
        super::catalog::ClientCatalog::bundled().client(self.id()).cloned().unwrap_or_else(|| {
            log::error!("Client '{}' is missing from the bundled catalog", self.id());
            ClientInfo {
                id: self.id().to_string(),
                name: self.id().to_string(),
                default_version: String::new(),
                versions: Vec::new(),
                default_port: 6881,
            }
        })
    }
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub version: String,
    pub peer_id_prefix: String,
    pub user_agent: String,
    pub supports_crypto: bool,
}

#[derive(Clone, Copy)]
enum VersionCode {
    Dots,
    Parts3(&'static str),
    Transmission(&'static str),
}

#[derive(Clone, Copy)]
struct ClientSpec {
    prefix: &'static str,
    name: &'static str,
    version_code: VersionCode,
}

impl ClientConfig {
    /// Get configuration for a specific client
    pub fn get(client_type: ClientType, version: Option<String>) -> Self {
        let spec = Self::spec(client_type);
        let version = version.unwrap_or_else(|| client_type.info().default_version);
        let code = Self::version_code(&version, spec.version_code);
        let padded = code.pad_to_width_with_char(4, '0');

        Self {
            version: version.clone(),
            peer_id_prefix: format!("-{}{padded}-", spec.prefix),
            user_agent: format!("{}/{version}", spec.name),
            supports_crypto: true,
        }
    }

    const fn spec(client_type: ClientType) -> ClientSpec {
        match client_type {
            ClientType::UTorrent => {
                ClientSpec { prefix: "UT", name: "uTorrent", version_code: VersionCode::Dots }
            }
            ClientType::QBittorrent => ClientSpec {
                prefix: "qB",
                name: "qBittorrent",
                version_code: VersionCode::Parts3("514"),
            },
            ClientType::Transmission => ClientSpec {
                prefix: "TR",
                name: "Transmission",
                version_code: VersionCode::Transmission("400"),
            },
            ClientType::Deluge => ClientSpec {
                prefix: "DE",
                name: "Deluge",
                version_code: VersionCode::Parts3("211"),
            },
            ClientType::BitTorrent => ClientSpec {
                prefix: "BT",
                name: "BitTorrent",
                version_code: VersionCode::Parts3("7110"),
            },
            ClientType::RTorrent => ClientSpec {
                prefix: "RT",
                name: "rTorrent",
                version_code: VersionCode::Parts3("0161"),
            },
        }
    }

    fn version_code(version: &str, format: VersionCode) -> String {
        match format {
            VersionCode::Dots => version.replace('.', ""),
            VersionCode::Parts3(fallback) => {
                let mut parts = version.split('.');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some(major), Some(minor), Some(patch)) => {
                        format!("{major}{minor}{patch}")
                    }
                    _ => fallback.to_string(),
                }
            }
            VersionCode::Transmission(fallback) => {
                let mut parts = version.split('.');
                match (parts.next(), parts.next()) {
                    (Some(major), Some(minor)) => {
                        format!("{major}{}", minor.pad_to_width_with_char(2, '0'))
                    }
                    _ => fallback.to_string(),
                }
            }
        }
    }

    /// Generate a random peer ID based on this client config
    pub fn generate_peer_id(&self) -> String {
        let mut rng = rand::rng();
        let random_suffix: String = (0..12)
            .map(|_| {
                let chars = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
                chars[rng.random_range(0..chars.len())] as char
            })
            .collect();

        format!("{}{}", self.peer_id_prefix, random_suffix)
    }

    /// Generate a random key (8 hex characters)
    pub fn generate_key() -> String {
        let mut rng = rand::rng();
        (0..8).fold(String::new(), |mut acc, _| {
            let _ = write!(acc, "{:X}", rng.random_range(0..16));
            acc
        })
    }
}

trait PadString {
    fn pad_to_width_with_char(&self, width: usize, ch: char) -> String;
}

impl PadString for str {
    fn pad_to_width_with_char(&self, width: usize, ch: char) -> String {
        if self.len() >= width {
            self[..width].to_string()
        } else {
            format!("{}{}", self, ch.to_string().repeat(width - self.len()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_peer_id_generation_qbittorrent() {
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20, "Peer ID must be exactly 20 characters");
        assert!(peer_id.starts_with("-qB"), "qBittorrent peer ID should start with -qB");

        // Test with specific version
        let config = ClientConfig::get(ClientType::QBittorrent, Some("5.2.0".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-qB5200-"), "Peer ID should include version 5.2.0");

        let config = ClientConfig::get(ClientType::QBittorrent, Some("5.3.0".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-qB5300-"), "Peer ID should include version 5.3.0");

        let config = ClientConfig::get(ClientType::QBittorrent, Some("5.3.1".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-qB5310-"), "Peer ID should include version 5.3.1");
    }

    #[test]
    fn test_qbittorrent_info() {
        let info = ClientType::QBittorrent.info();
        assert_eq!(info.id, "qbittorrent");
        assert_eq!(info.default_version, "5.3.1");
        assert_eq!(info.versions.first(), Some(&info.default_version));
        assert!(info.versions.contains(&"5.3.0".to_string()));
        assert!(info.versions.contains(&"5.2.4".to_string()));
    }

    #[test]
    fn test_peer_id_generation_utorrent() {
        let config = ClientConfig::get(ClientType::UTorrent, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20);
        assert!(peer_id.starts_with("-UT"), "µTorrent peer ID should start with -UT");

        // Test with specific version
        let config = ClientConfig::get(ClientType::UTorrent, Some("3.5.5".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-UT355"), "Peer ID should include version 3.5.5");

        let config = ClientConfig::get(ClientType::UTorrent, Some("3.6.0".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-UT3600-"), "Peer ID should include version 3.6.0");
    }

    #[test]
    fn test_utorrent_info() {
        let info = ClientType::UTorrent.info();
        assert_eq!(info.id, "utorrent");
        assert_eq!(info.default_version, "3.6.0");
        assert_eq!(info.versions.first(), Some(&info.default_version));
        assert!(info.versions.contains(&"3.5.5".to_string()));
    }

    #[test]
    fn test_peer_id_generation_transmission() {
        let config = ClientConfig::get(ClientType::Transmission, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20);
        assert!(peer_id.starts_with("-TR"), "Transmission peer ID should start with -TR");

        let config = ClientConfig::get(ClientType::Transmission, Some("4.1.3".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-TR4100-"), "Peer ID should include version 4.1.3");
    }

    #[test]
    fn test_transmission_info() {
        let info = ClientType::Transmission.info();
        assert_eq!(info.id, "transmission");
        assert_eq!(info.default_version, "4.1.4");
        assert_eq!(info.versions.first(), Some(&info.default_version));
        assert!(info.versions.contains(&"4.1.3".to_string()));
    }

    #[test]
    fn test_deluge_info() {
        let info = ClientType::Deluge.info();
        assert_eq!(info.id, "deluge");
        assert_eq!(info.default_version, "2.2.0");
        assert_eq!(info.versions.first(), Some(&info.default_version));
    }

    #[test]
    fn test_peer_id_generation_deluge() {
        let config = ClientConfig::get(ClientType::Deluge, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20);
        assert!(peer_id.starts_with("-DE"), "Deluge peer ID should start with -DE");
    }

    #[test]
    fn test_peer_id_generation_bittorrent() {
        let config = ClientConfig::get(ClientType::BitTorrent, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20);
        assert!(peer_id.starts_with("-BT"), "BitTorrent peer ID should start with -BT");

        // Test with specific version
        let config = ClientConfig::get(ClientType::BitTorrent, Some("7.11.0".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-BT7110-"), "Peer ID should include version 7.11.0");
    }

    #[test]
    fn test_peer_id_generation_rtorrent() {
        let config = ClientConfig::get(ClientType::RTorrent, None);
        let peer_id = config.generate_peer_id();
        assert_eq!(peer_id.len(), 20);
        assert!(peer_id.starts_with("-RT"), "rTorrent peer ID should start with -RT");

        let config = ClientConfig::get(ClientType::RTorrent, Some("0.16.12".to_string()));
        let peer_id = config.generate_peer_id();
        assert!(peer_id.starts_with("-RT0161-"), "Peer ID should include version 0.16.12");
    }

    #[test]
    fn test_peer_id_uniqueness() {
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        let peer_id1 = config.generate_peer_id();
        let peer_id2 = config.generate_peer_id();

        // Peer IDs should be different (random suffixes)
        assert_ne!(peer_id1, peer_id2, "Generated peer IDs should be unique");
    }

    #[test]
    fn test_peer_id_valid_characters() {
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        let peer_id = config.generate_peer_id();

        // All characters should be valid (alphanumeric or -)
        assert!(peer_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }

    #[test]
    fn test_key_generation() {
        let key = ClientConfig::generate_key();
        assert_eq!(key.len(), 8, "Key must be exactly 8 characters");
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()), "Key must be hexadecimal");
    }

    #[test]
    fn test_key_uniqueness() {
        let key1 = ClientConfig::generate_key();
        let key2 = ClientConfig::generate_key();

        // Keys should be different (random)
        assert_ne!(key1, key2, "Generated keys should be unique");
    }

    #[test]
    fn test_key_uppercase() {
        let key = ClientConfig::generate_key();
        // All hex digits should be uppercase
        assert!(key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    }

    #[test]
    fn test_client_config_qbittorrent() {
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        assert_eq!(config.peer_id_prefix, "-qB5310-");
        assert!(config.user_agent.contains("qBittorrent"));
        assert!(config.supports_crypto);
    }

    #[test]
    fn test_client_config_utorrent() {
        let config = ClientConfig::get(ClientType::UTorrent, None);
        assert_eq!(config.peer_id_prefix, "-UT3600-");
        assert!(config.user_agent.contains("uTorrent") || config.user_agent.contains("µTorrent"));
    }

    #[test]
    fn test_client_config_transmission() {
        let config = ClientConfig::get(ClientType::Transmission, None);
        assert_eq!(config.peer_id_prefix, "-TR4100-");
        assert!(config.user_agent.contains("Transmission"));
    }

    #[test]
    fn test_client_config_deluge() {
        let config = ClientConfig::get(ClientType::Deluge, None);
        assert_eq!(config.peer_id_prefix, "-DE2200-");
        assert!(config.user_agent.contains("Deluge"));
    }

    #[test]
    fn test_client_config_bittorrent() {
        let config = ClientConfig::get(ClientType::BitTorrent, None);
        assert_eq!(config.peer_id_prefix, "-BT7110-");
        assert!(config.user_agent.contains("BitTorrent"));
        assert!(config.supports_crypto);
    }

    #[test]
    fn test_client_config_rtorrent() {
        let config = ClientConfig::get(ClientType::RTorrent, None);
        assert_eq!(config.peer_id_prefix, "-RT0162-");
        assert!(config.user_agent.contains("rTorrent"));
        assert!(config.supports_crypto);
    }

    #[test]
    fn version_codes_preserve_client_fallbacks() {
        let qb = ClientConfig::get(ClientType::QBittorrent, Some("4.5".to_string()));
        assert_eq!(qb.peer_id_prefix, "-qB5140-");
        let deluge = ClientConfig::get(ClientType::Deluge, Some("2.1".to_string()));
        assert_eq!(deluge.peer_id_prefix, "-DE2110-");
        let bit = ClientConfig::get(ClientType::BitTorrent, Some("bad".to_string()));
        assert_eq!(bit.peer_id_prefix, "-BT7110-");
        let rt = ClientConfig::get(ClientType::RTorrent, Some("1".to_string()));
        assert_eq!(rt.peer_id_prefix, "-RT0161-");
        let tr = ClientConfig::get(ClientType::Transmission, Some("4".to_string()));
        assert_eq!(tr.peer_id_prefix, "-TR4000-");
        let tr_full = ClientConfig::get(ClientType::Transmission, Some("4.1.4".to_string()));
        assert_eq!(tr_full.peer_id_prefix, "-TR4100-");
    }

    #[test]
    fn test_client_config_with_version() {
        let config = ClientConfig::get(ClientType::QBittorrent, Some("4.5.0".to_string()));
        assert_eq!(config.version, "4.5.0");
        assert!(config.user_agent.contains("4.5.0"));
    }

    #[test]
    fn test_pad_string_trait() {
        assert_eq!("12".pad_to_width_with_char(4, '0'), "1200");
        assert_eq!("1234".pad_to_width_with_char(4, '0'), "1234");
        assert_eq!("12345".pad_to_width_with_char(4, '0'), "1234");
        assert_eq!("1".pad_to_width_with_char(3, 'x'), "1xx");
    }

    #[test]
    fn test_rtorrent_info() {
        let info = ClientType::RTorrent.info();
        assert_eq!(info.id, "rtorrent");
        assert_eq!(info.name, "rTorrent");
        assert_eq!(info.default_version, "0.16.28");
        assert_eq!(info.versions.first(), Some(&info.default_version));
        assert!(info.versions.contains(&"0.16.27".to_string()));
        assert_eq!(info.default_port, 6881);
    }

    #[test]
    fn test_rtorrent_in_all_and_from_id() {
        let all = ClientType::all();
        assert!(all.contains(&ClientType::RTorrent));
        assert_eq!(ClientType::from_id("rtorrent"), Some(ClientType::RTorrent));
    }
}
