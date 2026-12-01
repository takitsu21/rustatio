use rand::Rng;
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
#[derive(Debug, Clone, Serialize, Deserialize)]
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

    /// Get all client type IDs as strings
    pub fn all_ids() -> Vec<String> {
        Self::all().iter().map(|c| c.info().id).collect()
    }

    /// Get all client infos
    pub fn all_infos() -> Vec<ClientInfo> {
        Self::all().iter().map(Self::info).collect()
    }

    /// Parse a client type from its string ID
    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|c| c.info().id == id)
    }

    /// Get full metadata for this client type
    pub fn info(&self) -> ClientInfo {
        match self {
            Self::UTorrent => ClientInfo {
                id: "utorrent".to_string(),
                name: "µTorrent".to_string(),
                default_version: "3.6.0".to_string(),
                versions: vec![
                    "3.6.0".to_string(),
                    "3.5.5".to_string(),
                    "3.5.4".to_string(),
                    "3.5.3".to_string(),
                    "3.4.9".to_string(),
                    "3.4.8".to_string(),
                    "2.2.1".to_string(),
                ],
                default_port: 6881,
            },
            Self::QBittorrent => ClientInfo {
                id: "qbittorrent".to_string(),
                name: "qBittorrent".to_string(),
                default_version: "5.3.1".to_string(),
                versions: vec![
                    "5.3.1".to_string(),
                    "5.3.0".to_string(),
                    "5.2.4".to_string(),
                    "5.2.3".to_string(),
                    "5.2.2".to_string(),
                    "5.2.1".to_string(),
                    "5.2.0".to_string(),
                    "5.1.4".to_string(),
                    "5.1.3".to_string(),
                    "5.0.2".to_string(),
                    "4.6.7".to_string(),
                    "4.5.5".to_string(),
                    "4.4.5".to_string(),
                ],
                default_port: 6881,
            },
            Self::Transmission => ClientInfo {
                id: "transmission".to_string(),
                name: "Transmission".to_string(),
                default_version: "4.1.4".to_string(),
                versions: vec![
                    "4.1.4".to_string(),
                    "4.1.3".to_string(),
                    "4.1.2".to_string(),
                    "4.1.1".to_string(),
                    "4.1.0".to_string(),
                    "4.0.6".to_string(),
                    "4.0.5".to_string(),
                    "4.0.4".to_string(),
                    "4.0.3".to_string(),
                    "3.00".to_string(),
                    "2.94".to_string(),
                    "2.93".to_string(),
                ],
                default_port: 51413,
            },
            Self::Deluge => ClientInfo {
                id: "deluge".to_string(),
                name: "Deluge".to_string(),
                default_version: "2.2.0".to_string(),
                versions: vec![
                    "2.2.0".to_string(),
                    "2.1.1".to_string(),
                    "2.0.5".to_string(),
                    "2.0.3".to_string(),
                    "1.3.15".to_string(),
                ],
                default_port: 6881,
            },
            Self::BitTorrent => ClientInfo {
                id: "bittorrent".to_string(),
                name: "BitTorrent".to_string(),
                default_version: "7.11.0".to_string(),
                versions: vec![
                    "7.11.0".to_string(),
                    "7.10.5".to_string(),
                    "7.10.4".to_string(),
                    "7.10.3".to_string(),
                    "7.10.0".to_string(),
                    "7.9.9".to_string(),
                    "7.9.8".to_string(),
                    "7.9.7".to_string(),
                ],
                default_port: 6881,
            },
            Self::RTorrent => ClientInfo {
                id: "rtorrent".to_string(),
                name: "rTorrent".to_string(),
                default_version: "0.16.28".to_string(),
                versions: vec![
                    "0.16.28".to_string(),
                    "0.16.27".to_string(),
                    "0.16.26".to_string(),
                    "0.16.25".to_string(),
                    "0.16.24".to_string(),
                    "0.16.23".to_string(),
                    "0.16.22".to_string(),
                    "0.16.21".to_string(),
                    "0.16.20".to_string(),
                    "0.16.19".to_string(),
                    "0.16.18".to_string(),
                    "0.16.17".to_string(),
                    "0.16.16".to_string(),
                    "0.16.15".to_string(),
                    "0.16.14".to_string(),
                    "0.16.13".to_string(),
                    "0.16.12".to_string(),
                    "0.16.11".to_string(),
                    "0.16.10".to_string(),
                    "0.16.9".to_string(),
                    "0.16.8".to_string(),
                    "0.16.7".to_string(),
                    "0.16.6".to_string(),
                    "0.16.5".to_string(),
                    "0.16.4".to_string(),
                    "0.16.2".to_string(),
                    "0.16.1".to_string(),
                    "0.16.0".to_string(),
                    "0.15.7".to_string(),
                    "0.15.6".to_string(),
                    "0.15.5".to_string(),
                    "0.15.4".to_string(),
                    "0.15.3".to_string(),
                    "0.15.2".to_string(),
                    "0.15.1".to_string(),
                    "0.15.0".to_string(),
                    "0.10.0".to_string(),
                    "0.9.8".to_string(),
                    "0.9.7".to_string(),
                    "0.9.6".to_string(),
                ],
                default_port: 6881,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub client_type: ClientType,
    pub version: String,
    pub peer_id_prefix: String,
    pub user_agent: String,
    pub http_version: HttpVersion,
    pub num_want: u32,
    pub supports_compact: bool,
    pub supports_crypto: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpVersion {
    Http10,
    Http11,
}

impl ClientConfig {
    /// Get configuration for a specific client
    pub fn get(client_type: ClientType, version: Option<String>) -> Self {
        match client_type {
            ClientType::UTorrent => Self::utorrent(version),
            ClientType::QBittorrent => Self::qbittorrent(version),
            ClientType::Transmission => Self::transmission(version),
            ClientType::Deluge => Self::deluge(version),
            ClientType::BitTorrent => Self::bittorrent(version),
            ClientType::RTorrent => Self::rtorrent(version),
        }
    }

    /// uTorrent client configuration
    fn utorrent(version: Option<String>) -> Self {
        let info = ClientType::UTorrent.info();
        let version = version.unwrap_or(info.default_version);
        let version_code = version.replace('.', "");

        // Pad to exactly 4 characters
        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::UTorrent,
            version: version.clone(),
            peer_id_prefix: format!("-UT{padded_version}-"),
            user_agent: format!("uTorrent/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 200,
            supports_compact: true,
            supports_crypto: true,
        }
    }

    /// qBittorrent client configuration
    fn qbittorrent(version: Option<String>) -> Self {
        let info = ClientType::QBittorrent.info();
        let version = version.unwrap_or(info.default_version);
        let parts: Vec<&str> = version.split('.').collect();
        let version_code = if parts.len() >= 3 {
            format!("{}{}{}", parts[0], parts[1], parts[2])
        } else {
            "514".to_string()
        };

        // Pad to exactly 4 characters
        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::QBittorrent,
            version: version.clone(),
            peer_id_prefix: format!("-qB{padded_version}-"),
            user_agent: format!("qBittorrent/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 200,
            supports_compact: true,
            supports_crypto: true,
        }
    }

    /// Transmission client configuration
    fn transmission(version: Option<String>) -> Self {
        let info = ClientType::Transmission.info();
        let version = version.unwrap_or(info.default_version);
        let parts: Vec<&str> = version.split('.').collect();
        let version_code = if parts.len() >= 2 {
            format!("{}{}", parts[0], parts[1].pad_to_width_with_char(2, '0'))
        } else {
            "400".to_string()
        };

        // Pad to exactly 4 characters
        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::Transmission,
            version: version.clone(),
            peer_id_prefix: format!("-TR{padded_version}-"),
            user_agent: format!("Transmission/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 80,
            supports_compact: true,
            supports_crypto: true,
        }
    }

    /// Deluge client configuration
    fn deluge(version: Option<String>) -> Self {
        let info = ClientType::Deluge.info();
        let version = version.unwrap_or(info.default_version);
        let parts: Vec<&str> = version.split('.').collect();
        let version_code = if parts.len() >= 3 {
            format!("{}{}{}", parts[0], parts[1], parts[2])
        } else {
            "211".to_string()
        };

        // Pad to exactly 4 characters
        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::Deluge,
            version: version.clone(),
            peer_id_prefix: format!("-DE{padded_version}-"),
            user_agent: format!("Deluge/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 200,
            supports_compact: true,
            supports_crypto: true,
        }
    }

    /// `BitTorrent` client configuration
    fn bittorrent(version: Option<String>) -> Self {
        let info = ClientType::BitTorrent.info();
        let version = version.unwrap_or(info.default_version);
        let parts: Vec<&str> = version.split('.').collect();
        let version_code = if parts.len() >= 3 {
            format!("{}{}{}", parts[0], parts[1], parts[2])
        } else {
            "7110".to_string()
        };

        // Pad to exactly 4 characters
        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::BitTorrent,
            version: version.clone(),
            peer_id_prefix: format!("-BT{padded_version}-"),
            user_agent: format!("BitTorrent/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 200,
            supports_compact: true,
            supports_crypto: true,
        }
    }

    /// rTorrent client configuration
    fn rtorrent(version: Option<String>) -> Self {
        let info = ClientType::RTorrent.info();
        let version = version.unwrap_or(info.default_version);
        let parts: Vec<&str> = version.split('.').collect();
        let version_code = if parts.len() >= 3 {
            format!("{}{}{}", parts[0], parts[1], parts[2])
        } else {
            "0161".to_string()
        };

        let padded_version = version_code.pad_to_width_with_char(4, '0');

        Self {
            client_type: ClientType::RTorrent,
            version: version.clone(),
            peer_id_prefix: format!("-RT{padded_version}-"),
            user_agent: format!("rTorrent/{version}"),
            http_version: HttpVersion::Http11,
            num_want: 50,
            supports_compact: true,
            supports_crypto: true,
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
        assert_eq!(config.client_type, ClientType::QBittorrent);
        assert!(config.user_agent.contains("qBittorrent"));
        assert_eq!(config.http_version, HttpVersion::Http11);
        assert!(config.supports_compact);
        assert!(config.supports_crypto);
    }

    #[test]
    fn test_client_config_utorrent() {
        let config = ClientConfig::get(ClientType::UTorrent, None);
        assert_eq!(config.client_type, ClientType::UTorrent);
        assert!(config.user_agent.contains("uTorrent") || config.user_agent.contains("µTorrent"));
        assert_eq!(config.http_version, HttpVersion::Http11);
    }

    #[test]
    fn test_client_config_transmission() {
        let config = ClientConfig::get(ClientType::Transmission, None);
        assert_eq!(config.client_type, ClientType::Transmission);
        assert!(config.user_agent.contains("Transmission"));
    }

    #[test]
    fn test_client_config_deluge() {
        let config = ClientConfig::get(ClientType::Deluge, None);
        assert_eq!(config.client_type, ClientType::Deluge);
        assert!(config.user_agent.contains("Deluge"));
    }

    #[test]
    fn test_client_config_bittorrent() {
        let config = ClientConfig::get(ClientType::BitTorrent, None);
        assert_eq!(config.client_type, ClientType::BitTorrent);
        assert!(config.user_agent.contains("BitTorrent"));
        assert_eq!(config.http_version, HttpVersion::Http11);
        assert!(config.supports_compact);
        assert!(config.supports_crypto);
    }

    #[test]
    fn test_client_config_rtorrent() {
        let config = ClientConfig::get(ClientType::RTorrent, None);
        assert_eq!(config.client_type, ClientType::RTorrent);
        assert!(config.user_agent.contains("rTorrent"));
        assert_eq!(config.http_version, HttpVersion::Http11);
        assert!(config.supports_compact);
        assert!(config.supports_crypto);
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
