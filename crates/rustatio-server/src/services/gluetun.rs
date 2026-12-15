use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;
use std::time::Duration;

const GLUETUN_BASE_URL: &str = "http://localhost:8000";
const GLUETUN_API_KEY_ENV: &str = "GLUETUN_CONTROL_SERVER_API_KEY";
const GLUETUN_API_KEY_HEADER: &str = "X-API-Key";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GluetunAuth {
    api_key: Option<String>,
}

impl GluetunAuth {
    pub fn from_env() -> Self {
        let api_key = std::env::var(GLUETUN_API_KEY_ENV)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        Self { api_key }
    }

    fn request(
        &self,
        client: &reqwest::Client,
        base_url: &str,
        path: &str,
    ) -> reqwest::RequestBuilder {
        let url = format!("{base_url}{path}");
        let mut headers = HeaderMap::new();

        if let Some(key) = self.api_key.as_deref() {
            if let Ok(value) = HeaderValue::from_str(key) {
                headers.insert(GLUETUN_API_KEY_HEADER, value);
            }
        }

        client.get(url).headers(headers)
    }
}

pub const fn normalize_port(port: u16) -> Option<u16> {
    if port == 0 {
        None
    } else {
        Some(port)
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GluetunPortForward {
    pub port: u16,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GluetunVpnStatus {
    pub status: String,
}

impl GluetunVpnStatus {
    pub fn is_running(&self) -> bool {
        self.status == "running"
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GluetunPublicIp {
    pub public_ip: String,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub organization: Option<String>,
}

pub fn parse_forwarded_port(body: &str) -> Result<Option<u16>, String> {
    let payload: GluetunPortForward = serde_json::from_str(body)
        .map_err(|e| format!("Failed to parse Gluetun port forward response: {e}"))?;
    Ok(normalize_port(payload.port))
}

#[derive(Debug, Clone)]
pub struct GluetunClient {
    auth: GluetunAuth,
    base_url: String,
    client: reqwest::Client,
}

impl GluetunClient {
    pub fn new(auth: GluetunAuth, base_url: &str, timeout: Duration) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))?;
        Ok(Self { auth, base_url: base_url.to_string(), client })
    }

    pub fn from_env(timeout: Duration) -> Result<Self, String> {
        Self::new(GluetunAuth::from_env(), GLUETUN_BASE_URL, timeout)
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.auth.request(&self.client, &self.base_url, path)
    }

    pub async fn vpn_status(&self) -> Result<GluetunVpnStatus, String> {
        let response = self
            .get("/v1/vpn/status")
            .send()
            .await
            .map_err(|e| format!("Failed to query Gluetun VPN status endpoint: {e}"))?;
        response
            .json::<GluetunVpnStatus>()
            .await
            .map_err(|e| format!("Failed to parse Gluetun VPN status response: {e}"))
    }

    pub async fn public_ip(&self) -> Result<GluetunPublicIp, String> {
        let response = self
            .get("/v1/publicip/ip")
            .send()
            .await
            .map_err(|e| format!("Failed to query Gluetun public IP endpoint: {e}"))?;
        response
            .json::<GluetunPublicIp>()
            .await
            .map_err(|e| format!("Failed to parse Gluetun public IP response: {e}"))
    }

    pub async fn fetch_forwarded_port(&self) -> Result<Option<u16>, String> {
        let response = self
            .get("/v1/portforward")
            .send()
            .await
            .map_err(|e| format!("Failed to query Gluetun port forward endpoint: {e}"))?;

        if !response.status().is_success() {
            return Err(format!(
                "Gluetun port forward endpoint returned HTTP {}",
                response.status()
            ));
        }

        let body = response
            .text()
            .await
            .map_err(|e| format!("Failed to parse Gluetun port forward response: {e}"))?;
        parse_forwarded_port(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn from_env_reads_api_key() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        std::env::set_var(GLUETUN_API_KEY_ENV, "secret-key");
        let auth = GluetunAuth::from_env();
        assert_eq!(auth.api_key.as_deref(), Some("secret-key"));

        std::env::remove_var(GLUETUN_API_KEY_ENV);
    }

    #[test]
    fn from_env_ignores_blank_api_key() {
        let guard = env_lock().lock();
        assert!(guard.is_ok(), "failed to acquire env mutex");

        std::env::set_var(GLUETUN_API_KEY_ENV, "   ");
        let auth = GluetunAuth::from_env();
        assert_eq!(auth.api_key, None);

        std::env::remove_var(GLUETUN_API_KEY_ENV);
    }

    #[test]
    fn get_adds_api_key_header_when_present() {
        let client = reqwest::Client::new();
        let auth = GluetunAuth { api_key: Some("secret-key".to_string()) };

        let request = auth.request(&client, GLUETUN_BASE_URL, "/v1/portforward").build();
        assert!(request.is_ok());

        let request = match request {
            Ok(value) => value,
            Err(e) => panic!("failed to build request: {e}"),
        };

        assert_eq!(request.url().as_str(), "http://localhost:8000/v1/portforward");
        assert_eq!(
            request.headers().get(GLUETUN_API_KEY_HEADER).and_then(|v| v.to_str().ok()),
            Some("secret-key")
        );
    }

    #[test]
    fn get_skips_api_key_header_when_missing() {
        let client = reqwest::Client::new();
        let auth = GluetunAuth::default();

        let request = auth.request(&client, GLUETUN_BASE_URL, "/v1/publicip/ip").build();
        assert!(request.is_ok());

        let request = match request {
            Ok(value) => value,
            Err(e) => panic!("failed to build request: {e}"),
        };

        assert_eq!(request.url().as_str(), "http://localhost:8000/v1/publicip/ip");
        assert!(request.headers().get(GLUETUN_API_KEY_HEADER).is_none());
    }

    #[test]
    fn normalize_port_ignores_zero() {
        assert_eq!(normalize_port(0), None);
        assert_eq!(normalize_port(51413), Some(51413));
    }

    #[test]
    fn client_uses_configured_base_url_and_api_key() -> anyhow::Result<()> {
        let auth = GluetunAuth { api_key: Some("custom-key".to_string()) };
        let client = GluetunClient::new(auth, "http://gluetun:9000", Duration::from_millis(50))
            .map_err(anyhow::Error::msg)?;
        let request = client
            .get("/v1/portforward")
            .build()
            .map_err(|error| anyhow::anyhow!("failed to build request: {error}"))?;
        assert_eq!(request.url().as_str(), "http://gluetun:9000/v1/portforward");
        assert_eq!(
            request.headers().get(GLUETUN_API_KEY_HEADER).and_then(|v| v.to_str().ok()),
            Some("custom-key")
        );
        Ok(())
    }

    #[test]
    fn parse_forwarded_port_handles_valid_zero_and_invalid_payloads() {
        assert_eq!(parse_forwarded_port(r#"{"port":51413}"#), Ok(Some(51413)));
        assert_eq!(parse_forwarded_port(r#"{"port":0}"#), Ok(None));
        assert!(parse_forwarded_port("not json").is_err());
        assert!(parse_forwarded_port(r#"{"port":"bad"}"#).is_err());
    }

    #[test]
    fn parses_gluetun_status_and_public_ip_payloads() -> anyhow::Result<()> {
        let status: GluetunVpnStatus = serde_json::from_str(r#"{"status":"running"}"#)?;
        assert!(status.is_running());
        let stopped: GluetunVpnStatus = serde_json::from_str(r#"{"status":"stopped"}"#)?;
        assert!(!stopped.is_running());

        let ip: GluetunPublicIp = serde_json::from_str(
            r#"{"public_ip":"1.2.3.4","country":"NL","organization":"Provider"}"#,
        )?;
        assert_eq!(ip.public_ip, "1.2.3.4");
        assert_eq!(ip.country.as_deref(), Some("NL"));
        assert_eq!(ip.organization.as_deref(), Some("Provider"));
        Ok(())
    }
}
