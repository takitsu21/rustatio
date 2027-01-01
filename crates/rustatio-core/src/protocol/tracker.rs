use crate::protocol::bencode;
use crate::torrent::ClientConfig;
use crate::{log_debug, log_info, log_trace, log_warn, proxy};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_bencode::value::Value;
use std::fmt::Write;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TrackerError {
    #[error("HTTP error: {0}")]
    HttpError(String),
    #[error("Proxy error: {0}")]
    ProxyError(String),
    #[error("Bencode error: {0}")]
    BencodeError(#[from] crate::protocol::bencode::BencodeError),
    #[error("Tracker returned error: {0}")]
    TrackerFailure(String),
    #[error("Invalid response: {0}")]
    InvalidResponse(String),
    #[error("URL parse error: {0}")]
    UrlError(#[from] url::ParseError),
}

impl From<reqwest::Error> for TrackerError {
    fn from(err: reqwest::Error) -> Self {
        Self::HttpError(proxy::describe(&err))
    }
}

pub type Result<T> = std::result::Result<T, TrackerError>;

pub type HttpResult = Result<HttpResponse>;

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
#[cfg_attr(test, mockall::automock)]
pub trait HttpClient: Send + Sync {
    async fn get(&self, url: String, agent: String) -> HttpResult;
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    status: StatusCode,
    body: Vec<u8>,
}

pub struct ReqwestHttpClient {
    client: proxy::TrackerHttpClient,
}

impl ReqwestHttpClient {
    fn request_error(&self, error: &reqwest::Error) -> TrackerError {
        let message = proxy::describe(error);
        if self.client.is_proxy_failure(error) {
            TrackerError::ProxyError(message)
        } else {
            TrackerError::HttpError(message)
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl HttpClient for ReqwestHttpClient {
    async fn get(&self, url: String, agent: String) -> HttpResult {
        let res =
            self.client.tracker_get(&url, &agent).await.map_err(|err| self.request_error(&err))?;
        let status = res.status();
        let body = res.bytes().await.map_err(|err| self.request_error(&err))?;
        Ok(HttpResponse { status, body: body.to_vec() })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TrackerEvent {
    Started,
    Stopped,
    Completed,
    None,
}

impl TrackerEvent {
    pub const fn as_str(&self) -> Option<&str> {
        match self {
            Self::Started => Some("started"),
            Self::Stopped => Some("stopped"),
            Self::Completed => Some("completed"),
            Self::None => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AnnounceRequest {
    pub info_hash: [u8; 20],
    pub peer_id: String,
    pub port: u16,
    pub uploaded: u64,
    pub downloaded: u64,
    pub left: u64,
    pub compact: bool,
    pub no_peer_id: bool,
    pub event: TrackerEvent,
    pub ip: Option<String>,
    pub numwant: Option<u32>,
    pub key: Option<String>,
    pub tracker_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnounceResponse {
    /// Interval in seconds between announces
    pub interval: i64,

    /// Minimum announce interval
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_interval: Option<i64>,

    /// Tracker ID
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracker_id: Option<String>,

    /// Number of seeders. Older trackers only send it in scrapes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<i64>,

    /// Number of leechers. Older trackers only send it in scrapes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<i64>,

    /// Warning message
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrapeResponse {
    pub complete: i64,
    pub incomplete: i64,
    pub downloaded: i64,
    pub name: Option<String>,
}

pub struct TrackerClient<C: HttpClient = ReqwestHttpClient> {
    http: C,
    client_config: ClientConfig,
}

impl<C: HttpClient> TrackerClient<C> {
    #[cfg(target_arch = "wasm32")]
    fn proxy_url() -> Option<String> {
        let window = web_sys::window()?;
        let storage = window.local_storage().ok()??;
        let proxy = storage.get_item("rustatio-proxy-url").ok()??;
        if proxy.is_empty() { None } else { Some(proxy) }
    }

    /// Send an announce request to the tracker
    pub async fn announce(
        &self,
        tracker_url: &str,
        request: &AnnounceRequest,
    ) -> Result<AnnounceResponse> {
        let announce_url = self.build_announce_url(tracker_url, request);

        // For WASM, check if proxy is configured
        #[cfg(target_arch = "wasm32")]
        let final_url = if let Some(proxy) = Self::proxy_url() {
            let encoded = percent_encoding::utf8_percent_encode(
                &announce_url,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            format!("{}?url={}", proxy.trim_end_matches('/'), encoded)
        } else {
            announce_url.clone()
        };

        #[cfg(not(target_arch = "wasm32"))]
        let final_url = announce_url.clone();

        log_info!("Announcing to tracker: {}", tracker_url);
        log_debug!("Full announce URL: {}", final_url);

        let response = self.http.get(final_url, self.client_config.user_agent.clone()).await?;

        let status = response.status;
        log_trace!("Tracker response status: {}", status);

        if let Err(error) = Self::check_status(status) {
            // The caller logs the error, at the level that fits what it was doing
            log_debug!("Tracker request failed with status: {}", status);
            return Err(error);
        }

        let body = response.body;
        log_debug!("Tracker response: {} bytes", body.len());
        log_trace!("Response body (hex): {:02X?}", &body[..body.len().min(100)]);

        self.parse_announce_response(&body)
    }

    /// Send a scrape request to the tracker
    pub async fn scrape(&self, tracker_url: &str, info_hash: &[u8; 20]) -> Result<ScrapeResponse> {
        let scrape_url = self.build_scrape_url(tracker_url, info_hash);

        log_info!("Scraping tracker: {}", scrape_url);

        let response = self.http.get(scrape_url, self.client_config.user_agent.clone()).await?;

        Self::check_status(response.status)?;

        let body = response.body;
        self.parse_scrape_response(&body, info_hash)
    }

    fn encode_info_hash(info_hash: &[u8; 20]) -> String {
        info_hash.iter().fold(String::new(), |mut acc, b| {
            let _ = write!(acc, "%{b:02X}");
            acc
        })
    }

    fn check_status(status: StatusCode) -> Result<()> {
        if status.is_success() {
            Ok(())
        } else if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
            Err(TrackerError::ProxyError(format!("HTTP status: {status}")))
        } else {
            Err(TrackerError::HttpError(format!("HTTP status: {status}")))
        }
    }

    fn parse_response_dict(
        &self,
        data: &[u8],
        subject: &str,
        invalid_prefix: &str,
        hint: &str,
    ) -> Result<bencode::Dict> {
        let Ok(value) = bencode::parse(data) else {
            let preview = self.format_response_preview(data);
            log_debug!(
                "Failed to parse {subject} response as bencode. Response preview: {}",
                preview
            );
            return Err(TrackerError::InvalidResponse(format!(
                "Tracker returned {invalid_prefix} (not bencode). {preview}{hint}"
            )));
        };
        let Value::Dict(dict) = value else {
            log_debug!("Invalid response: not a dictionary");
            return Err(TrackerError::InvalidResponse("Response is not a dictionary".into()));
        };
        Ok(dict)
    }

    /// Build announce URL with all parameters
    fn build_announce_url(&self, tracker_url: &str, request: &AnnounceRequest) -> String {
        // Build query parameters manually since info_hash needs special encoding
        let info_hash_encoded = Self::encode_info_hash(&request.info_hash);

        let mut params = vec![
            format!("info_hash={}", info_hash_encoded),
            format!("peer_id={}", request.peer_id),
            format!("port={}", request.port),
            format!("uploaded={}", request.uploaded),
            format!("downloaded={}", request.downloaded),
            format!("left={}", request.left),
            format!("compact={}", if request.compact { "1" } else { "0" }),
        ];

        if request.no_peer_id {
            params.push("no_peer_id=1".to_string());
        }

        if let Some(event) = request.event.as_str() {
            params.push(format!("event={event}"));
        }

        if let Some(ref ip) = request.ip {
            params.push(format!("ip={ip}"));
        }

        if let Some(numwant) = request.numwant {
            params.push(format!("numwant={numwant}"));
        }

        if let Some(ref key) = request.key {
            params.push(format!("key={key}"));
        }

        if let Some(ref tracker_id) = request.tracker_id {
            params.push(format!("trackerid={tracker_id}"));
        }

        // Add client-specific parameters
        if self.client_config.supports_crypto {
            params.push("supportcrypto=1".to_string());
        }

        let query_string = params.join("&");
        let separator = if tracker_url.contains('?') { '&' } else { '?' };

        format!("{tracker_url}{separator}{query_string}")
    }

    #[allow(clippy::unused_self)]
    fn build_scrape_url(&self, tracker_url: &str, info_hash: &[u8; 20]) -> String {
        // Convert announce URL to scrape URL. Only the path changes: the host can
        // start with "announce" and the query can hold anything.
        let path_end = tracker_url.find('?').unwrap_or(tracker_url.len());
        let host_start = tracker_url.find("://").map_or(0, |index| index + 3);
        let mut scrape_url = tracker_url.to_string();
        if let Some(index) = tracker_url[..path_end].rfind("/announce")
            && index >= host_start
        {
            scrape_url.replace_range(index..index + "/announce".len(), "/scrape");
        }

        // URL encode info_hash (same format as announce)
        let info_hash_encoded = Self::encode_info_hash(info_hash);

        // Build URL with query parameter
        let separator = if scrape_url.contains('?') { '&' } else { '?' };
        format!("{scrape_url}{separator}info_hash={info_hash_encoded}")
    }

    /// Parse announce response from bencoded data
    fn parse_announce_response(&self, data: &[u8]) -> Result<AnnounceResponse> {
        log_trace!("Parsing announce response ({} bytes)", data.len());

        let dict = self.parse_response_dict(
            data,
            "tracker",
            "invalid response",
            // Must not read like a missing torrent, which would stop the retries
            ". This usually means: invalid passkey, torrent no longer on the tracker, IP blocked, or tracker requires login.",
        )?;

        // Check for failure
        if let Some(Value::Bytes(bytes)) = dict.get(b"failure reason".as_ref()) {
            let reason = String::from_utf8_lossy(bytes).to_string();
            log_debug!("Tracker returned failure: {}", reason);
            return Err(TrackerError::TrackerFailure(reason));
        }

        // Check for warning
        let warning = dict.get(b"warning message".as_ref()).and_then(bencode::as_text);
        if let Some(warning) = warning.as_deref() {
            log_warn!("Tracker warning: {}", warning);
        }

        // Extract required fields
        let interval = bencode::get_int(&dict, "interval")?;
        let complete = dict.get(b"complete".as_ref()).and_then(bencode::as_int);
        let incomplete = dict.get(b"incomplete".as_ref()).and_then(bencode::as_int);

        log_debug!(
            "Parsed response: interval={}s, seeders={:?}, leechers={:?}",
            interval,
            complete,
            incomplete
        );

        // Extract optional fields
        let min_interval = dict.get(b"min interval".as_ref()).and_then(bencode::as_int);
        let tracker_id = dict.get(b"tracker id".as_ref()).and_then(bencode::as_text);

        Ok(AnnounceResponse { interval, min_interval, tracker_id, complete, incomplete, warning })
    }

    /// Parse scrape response from bencoded data
    fn parse_scrape_response(&self, data: &[u8], info_hash: &[u8; 20]) -> Result<ScrapeResponse> {
        let dict = self.parse_response_dict(data, "scrape", "invalid scrape response", "")?;

        // Get the files dictionary
        let files = dict.get(b"files".as_ref()).and_then(bencode::as_dict).ok_or_else(|| {
            TrackerError::InvalidResponse("Missing 'files' in scrape response".into())
        })?;

        // Find our torrent's stats (the key is the raw info_hash bytes)
        let stats = files.get(info_hash.as_ref()).and_then(bencode::as_dict).ok_or_else(|| {
            TrackerError::InvalidResponse("Torrent not found in scrape response".into())
        })?;

        let complete = bencode::get_int(stats, "complete")?;
        let incomplete = bencode::get_int(stats, "incomplete")?;
        let downloaded = bencode::get_int(stats, "downloaded")?;
        let name = stats.get(b"name".as_ref()).and_then(bencode::as_text);

        Ok(ScrapeResponse { complete, incomplete, downloaded, name })
    }

    /// Format a preview of the response data for error messages
    #[allow(clippy::unused_self)]
    fn format_response_preview(&self, data: &[u8]) -> String {
        if data.is_empty() {
            return "Response was empty".to_string();
        }

        // Check for common HTML indicators
        let is_html = data.starts_with(b"<!DOCTYPE")
            || data.starts_with(b"<!doctype")
            || data.starts_with(b"<html")
            || data.starts_with(b"<HTML")
            || data.starts_with(b"<?xml");

        // Check for gzip magic bytes
        let is_gzip = data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b;

        if is_html {
            // Try to extract a meaningful snippet from HTML
            let text = String::from_utf8_lossy(&data[..data.len().min(500)]);
            // Try to find title or error message
            if let Some(start) = text.find("<title>").or_else(|| text.find("<TITLE>"))
                && let Some(end) =
                    text[start..].find("</title>").or_else(|| text[start..].find("</TITLE>"))
            {
                let title = &text[start + 7..start + end];
                return format!("Received HTML page with title: \"{}\"", title.trim());
            }
            return "Received HTML page instead of tracker response".to_string();
        }

        if is_gzip {
            return "Received gzip-compressed response (tracker may require Accept-Encoding header)".to_string();
        }

        // For other binary data, show a preview
        let preview_len = data.len().min(100);
        let text = String::from_utf8_lossy(&data[..preview_len]);

        // If it looks like text, show it
        if text.chars().filter(|c| c.is_ascii_graphic() || c.is_ascii_whitespace()).count()
            > preview_len / 2
        {
            format!(
                "Response starts with: \"{}{}\"",
                text.trim(),
                if data.len() > preview_len { "..." } else { "" }
            )
        } else {
            format!("Received {} bytes of binary data", data.len())
        }
    }
}

impl TrackerClient<ReqwestHttpClient> {
    /// Create a new `TrackerClient`.
    ///
    /// If `shared_client` is provided, it will be reused (saving ~1-5 MB per instance).
    /// User-Agent is set per-request so different instances can emulate different BT clients.
    pub fn new(
        client_config: ClientConfig,
        shared_client: Option<proxy::TrackerHttpClient>,
    ) -> Result<Self> {
        log_debug!("Creating TrackerClient with User-Agent: {}", client_config.user_agent);

        let client = if let Some(c) = shared_client {
            c
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            {
                reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(30))
                    .gzip(true)
                    .build()?
                    .into()
            }

            #[cfg(target_arch = "wasm32")]
            {
                reqwest::Client::builder().build()?.into()
            }
        };

        Ok(Self { http: ReqwestHttpClient { client }, client_config })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torrent::ClientType;
    use std::collections::HashMap;

    fn client() -> Result<TrackerClient<ReqwestHttpClient>> {
        let cfg = ClientConfig::get(ClientType::QBittorrent, None);
        TrackerClient::new(cfg, None)
    }

    fn hash() -> [u8; 20] {
        let mut hash = [0u8; 20];
        for (idx, item) in hash.iter_mut().enumerate() {
            *item = idx as u8;
        }
        hash
    }

    fn encode_hash(hash: [u8; 20]) -> String {
        let mut out = String::new();
        for byte in hash {
            let _ = write!(out, "%{byte:02X}");
        }
        out
    }

    fn req(hash: [u8; 20]) -> AnnounceRequest {
        AnnounceRequest {
            info_hash: hash,
            peer_id: "peerid12345678901234".to_string(),
            port: 6881,
            uploaded: 123,
            downloaded: 456,
            left: 789,
            compact: true,
            no_peer_id: true,
            event: TrackerEvent::Started,
            ip: Some("1.2.3.4".to_string()),
            numwant: Some(50),
            key: Some("abc".to_string()),
            tracker_id: Some("id".to_string()),
        }
    }

    fn client_with_http(http: MockHttpClient) -> TrackerClient<MockHttpClient> {
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        TrackerClient { http, client_config: config }
    }

    fn mock_http(status: StatusCode, body: Vec<u8>) -> MockHttpClient {
        let mut mock = MockHttpClient::new();
        mock.expect_get().returning(move |_, _| {
            let body = body.clone();
            Box::pin(async move { Ok(HttpResponse { status, body }) })
        });
        mock
    }

    #[test]
    fn test_tracker_event_as_str() {
        assert_eq!(TrackerEvent::Started.as_str(), Some("started"));
        assert_eq!(TrackerEvent::Stopped.as_str(), Some("stopped"));
        assert_eq!(TrackerEvent::Completed.as_str(), Some("completed"));
        assert_eq!(TrackerEvent::None.as_str(), None);
    }

    #[test]
    fn test_build_announce_url_params() -> Result<()> {
        let client = client()?;
        let hash = hash();
        let req = req(hash);
        let url = client.build_announce_url("https://tracker.test/announce", &req);
        let expect = encode_hash(hash);

        assert!(url.contains(&format!("info_hash={expect}")));
        assert!(url.contains("peer_id=peerid12345678901234"));
        assert!(url.contains("port=6881"));
        assert!(url.contains("uploaded=123"));
        assert!(url.contains("downloaded=456"));
        assert!(url.contains("left=789"));
        assert!(url.contains("compact=1"));
        assert!(url.contains("no_peer_id=1"));
        assert!(url.contains("event=started"));
        assert!(url.contains("ip=1.2.3.4"));
        assert!(url.contains("numwant=50"));
        assert!(url.contains("key=abc"));
        assert!(url.contains("trackerid=id"));
        assert!(url.contains("supportcrypto=1"));
        Ok(())
    }

    #[test]
    fn test_build_announce_url_query_separator() -> Result<()> {
        let client = client()?;
        let hash = hash();
        let req = req(hash);
        let url = client.build_announce_url("https://tracker.test/announce?foo=1", &req);
        let expect = encode_hash(hash);

        assert!(url.contains(&format!("?foo=1&info_hash={expect}")));
        Ok(())
    }

    #[test]
    fn test_build_scrape_url_query_separator() -> Result<()> {
        let client = client()?;
        let hash = hash();
        let url = client.build_scrape_url("https://tracker.test/announce?pass=1", &hash);
        let expect = encode_hash(hash);

        assert!(url.starts_with("https://tracker.test/scrape?pass=1&info_hash="));
        assert!(url.ends_with(&expect));
        Ok(())
    }

    #[test]
    fn test_build_scrape_url_only_changes_the_path() -> Result<()> {
        let client = client()?;
        for (announce, scrape) in [
            ("https://announce.test/announce.php?pid=1", "https://announce.test/scrape.php?pid=1&"),
            ("https://announce.test/key/announce", "https://announce.test/key/scrape?"),
            ("https://tracker.test/announce/key", "https://tracker.test/scrape/key?"),
            ("https://t.test/announce?ref=/announce", "https://t.test/scrape?ref=/announce&"),
            ("https://announce.test/other", "https://announce.test/other?"),
        ] {
            let url = client.build_scrape_url(announce, &hash());
            assert!(url.starts_with(&format!("{scrape}info_hash=")), "{announce} -> {url}");
        }
        Ok(())
    }

    #[test]
    fn test_parse_announce_response_without_peer_counts() -> Result<()> {
        let client = client()?;
        // Format of TBDev and xbtit trackers.
        let data = b"d8:intervali1800e12:min intervali900e5:peers6:\x01\x02\x03\x04\x1a\xe1e";
        let res = client.parse_announce_response(data)?;

        assert_eq!(res.interval, 1800);
        assert_eq!(res.complete, None);
        assert_eq!(res.incomplete, None);
        Ok(())
    }

    #[test]
    fn test_parse_announce_response_ok() -> Result<()> {
        let client = client()?;
        let data = b"d8:completei5e10:incompletei3e8:intervali1800e12:min intervali900e10:tracker id6:abc12315:warning message7:be caree";
        let res = client.parse_announce_response(data)?;

        assert_eq!(res.interval, 1800);
        assert_eq!(res.min_interval, Some(900));
        assert_eq!(res.tracker_id.as_deref(), Some("abc123"));
        assert_eq!(res.complete, Some(5));
        assert_eq!(res.incomplete, Some(3));
        assert_eq!(res.warning.as_deref(), Some("be care"));
        Ok(())
    }

    #[test]
    fn test_parse_announce_response_failure() -> Result<()> {
        let client = client()?;
        let data = b"d14:failure reason11:bad passkeye";
        let res = client.parse_announce_response(data);

        assert!(matches!(&res, Err(TrackerError::TrackerFailure(_))));
        if let Err(TrackerError::TrackerFailure(reason)) = res {
            assert_eq!(reason, "bad passkey");
        }
        Ok(())
    }

    #[test]
    fn test_parse_announce_response_invalid() -> Result<()> {
        let client = client()?;
        let res = client.parse_announce_response(b"i42e");

        assert!(matches!(res, Err(TrackerError::InvalidResponse(_))));
        Ok(())
    }

    #[test]
    fn test_parse_scrape_response_ok() -> Result<()> {
        let client = client()?;
        let hash = hash();

        let mut stats = HashMap::new();
        stats.insert(b"complete".to_vec(), Value::Int(10));
        stats.insert(b"incomplete".to_vec(), Value::Int(2));
        stats.insert(b"downloaded".to_vec(), Value::Int(7));
        stats.insert(b"name".to_vec(), Value::Bytes(b"test".to_vec()));

        let mut files = HashMap::new();
        files.insert(hash.to_vec(), Value::Dict(stats));

        let mut root = HashMap::new();
        root.insert(b"files".to_vec(), Value::Dict(files));

        let data = bencode::encode(&Value::Dict(root))?;
        let res = client.parse_scrape_response(&data, &hash)?;

        assert_eq!(res.complete, 10);
        assert_eq!(res.incomplete, 2);
        assert_eq!(res.downloaded, 7);
        assert_eq!(res.name.as_deref(), Some("test"));
        Ok(())
    }

    #[test]
    fn test_parse_scrape_response_missing_files() -> Result<()> {
        let client = client()?;
        let hash = hash();

        let data = bencode::encode(&Value::Dict(HashMap::new()))?;
        let res = client.parse_scrape_response(&data, &hash);

        assert!(matches!(res, Err(TrackerError::InvalidResponse(_))));
        Ok(())
    }

    #[test]
    fn test_parse_scrape_response_missing_torrent() -> Result<()> {
        let client = client()?;
        let hash = hash();
        let other = [9u8; 20];

        let mut stats = HashMap::new();
        stats.insert(b"complete".to_vec(), Value::Int(1));
        stats.insert(b"incomplete".to_vec(), Value::Int(1));
        stats.insert(b"downloaded".to_vec(), Value::Int(1));

        let mut files = HashMap::new();
        files.insert(other.to_vec(), Value::Dict(stats));

        let mut root = HashMap::new();
        root.insert(b"files".to_vec(), Value::Dict(files));

        let data = bencode::encode(&Value::Dict(root))?;
        let res = client.parse_scrape_response(&data, &hash);

        assert!(matches!(res, Err(TrackerError::InvalidResponse(_))));
        Ok(())
    }

    #[test]
    fn test_format_response_preview_html() -> Result<()> {
        let client = client()?;
        let data = b"<!DOCTYPE html><title>Denied</title>";
        let msg = client.format_response_preview(data);

        assert_eq!(msg, "Received HTML page with title: \"Denied\"");
        Ok(())
    }

    #[test]
    fn test_format_response_preview_gzip() -> Result<()> {
        let client = client()?;
        let data = [0x1f, 0x8b, 0x08, 0x00];
        let msg = client.format_response_preview(&data);

        assert_eq!(
            msg,
            "Received gzip-compressed response (tracker may require Accept-Encoding header)"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_announce_ok() -> Result<()> {
        let mut dict = HashMap::new();
        dict.insert(b"interval".to_vec(), Value::Int(1800));
        dict.insert(b"complete".to_vec(), Value::Int(5));
        dict.insert(b"incomplete".to_vec(), Value::Int(2));
        let body = bencode::encode(&Value::Dict(dict))?;

        let http = mock_http(StatusCode::OK, body);
        let client = client_with_http(http);
        let res = client.announce("https://tracker.test/announce", &req(hash())).await?;

        assert_eq!(res.interval, 1800);
        assert_eq!(res.complete, Some(5));
        assert_eq!(res.incomplete, Some(2));
        Ok(())
    }

    #[tokio::test]
    async fn test_announce_http_error_status() -> Result<()> {
        let http = mock_http(StatusCode::INTERNAL_SERVER_ERROR, Vec::new());
        let client = client_with_http(http);
        let res = client.announce("https://tracker.test/announce", &req(hash())).await;

        assert!(matches!(&res, Err(TrackerError::HttpError(_))));
        if let Err(TrackerError::HttpError(msg)) = res {
            assert!(msg.contains("500"));
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_announce_invalid_bencode() -> Result<()> {
        let http = mock_http(StatusCode::OK, b"i42e".to_vec());
        let client = client_with_http(http);
        let res = client.announce("https://tracker.test/announce", &req(hash())).await;

        assert!(matches!(res, Err(TrackerError::InvalidResponse(_))));
        Ok(())
    }

    #[tokio::test]
    async fn test_scrape_ok() -> Result<()> {
        let hash = hash();
        let mut stats = HashMap::new();
        stats.insert(b"complete".to_vec(), Value::Int(2));
        stats.insert(b"incomplete".to_vec(), Value::Int(1));
        stats.insert(b"downloaded".to_vec(), Value::Int(3));

        let mut files = HashMap::new();
        files.insert(hash.to_vec(), Value::Dict(stats));

        let mut root = HashMap::new();
        root.insert(b"files".to_vec(), Value::Dict(files));

        let body = bencode::encode(&Value::Dict(root))?;
        let http = mock_http(StatusCode::OK, body);
        let client = client_with_http(http);
        let res = client.scrape("https://tracker.test/announce", &hash).await?;

        assert_eq!(res.complete, 2);
        assert_eq!(res.incomplete, 1);
        assert_eq!(res.downloaded, 3);
        Ok(())
    }

    #[tokio::test]
    async fn test_scrape_http_error_status() -> Result<()> {
        let http = mock_http(StatusCode::FORBIDDEN, Vec::new());
        let client = client_with_http(http);
        let res = client.scrape("https://tracker.test/announce", &hash()).await;

        assert!(matches!(&res, Err(TrackerError::HttpError(_))));
        if let Err(TrackerError::HttpError(msg)) = res {
            assert!(msg.contains("403"));
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_scrape_invalid_bencode() -> Result<()> {
        let http = mock_http(StatusCode::OK, b"i42e".to_vec());
        let client = client_with_http(http);
        let res = client.scrape("https://tracker.test/announce", &hash()).await;

        assert!(matches!(res, Err(TrackerError::InvalidResponse(_))));
        Ok(())
    }

    /// One connection per reply, so a redirect can switch from GET to CONNECT.
    #[cfg(not(target_arch = "wasm32"))]
    async fn http_proxy(
        replies: Vec<&'static str>,
    ) -> std::io::Result<(String, tokio::task::JoinHandle<std::io::Result<Vec<String>>>)> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let requests = tokio::spawn(async move {
            let mut requests = Vec::new();
            for reply in replies {
                let (mut stream, _) =
                    tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                        .await??;
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    if stream.read_buf(&mut request).await? == 0 {
                        break;
                    }
                }
                requests.push(String::from_utf8_lossy(&request).into_owned());
                stream.write_all(reply.as_bytes()).await?;
            }
            Ok(requests)
        });
        Ok((url, requests))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
        request.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn http_proxy_auth_survives_cross_host_and_relative_redirects()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (url, requests) = http_proxy(vec![
            "HTTP/1.1 302 Found\r\nLocation: http://me:key@second.invalid/a\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: /announce\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 18\r\n\r\nd8:intervali1800ee",
        ]).await?;
        let settings = crate::proxy::ProxySettings {
            enabled: true,
            url,
            username: Some("user".to_string()),
            password: Some("pass".to_string()),
        };
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        let agent = config.user_agent.clone();
        let http = crate::proxy::build_client(Some(&settings))?;
        let client = TrackerClient::new(config, Some(http))?;
        // The name cannot resolve, so only the proxy can answer
        let response = client.announce("http://tracker.invalid/announce", &req(hash())).await?;
        assert_eq!(response.interval, 1800);

        let requests = requests.await??;
        assert!(requests[0].starts_with("GET http://tracker.invalid/announce?info_hash="));
        assert!(requests[1].starts_with("GET http://second.invalid/a HTTP/"));
        assert!(requests[2].starts_with("GET http://second.invalid/announce HTTP/"));
        // Credentials in a redirect address are used for that request only
        assert_eq!(header(&requests[0], "Authorization"), None);
        assert_eq!(header(&requests[1], "Authorization"), Some("Basic bWU6a2V5"));
        assert_eq!(header(&requests[2], "Authorization"), None);
        for request in requests {
            assert_eq!(header(&request, "Proxy-Authorization"), Some("Basic dXNlcjpwYXNz"));
            assert_eq!(header(&request, "User-Agent"), Some(agent.as_str()));
            assert_eq!(header(&request, "Referer"), None);
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn https_redirect_classifies_the_connect_failure_at_the_destination()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (url, requests) = http_proxy(vec![
            "HTTP/1.1 301 Moved Permanently\r\nLocation: https://tracker.invalid/a\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n",
        ]).await?;
        let error = announce_error(Some(url), "http://tracker.invalid/a").await?;
        assert!(matches!(error, TrackerError::HttpError(_)), "{error}");
        let requests = requests.await??;
        assert!(requests[1].starts_with("CONNECT tracker.invalid:443 HTTP/"));
        assert_eq!(header(&requests[1], "Proxy-Authorization"), Some("Basic dXNlcjp3cm9uZw=="));
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn http_proxy_stops_after_ten_redirects()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let redirect = "HTTP/1.1 308 Permanent Redirect\r\nLocation: /a\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
        let (url, requests) = http_proxy(vec![redirect; 11]).await?;
        let error = announce_error(Some(url), "http://tracker.invalid/a").await?;
        assert!(matches!(&error, TrackerError::HttpError(msg) if msg.contains("308")), "{error}");
        assert_eq!(requests.await??.len(), 11);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn announce_error(proxy: Option<String>, tracker: &str) -> Result<TrackerError> {
        let settings = proxy.map(|url| crate::proxy::ProxySettings {
            enabled: true,
            url,
            username: Some("user".to_string()),
            password: Some("wrong".to_string()),
        });
        let http = match settings {
            Some(settings) => {
                crate::proxy::build_client(Some(&settings)).map_err(TrackerError::HttpError)?
            }
            None => reqwest::Client::builder().no_proxy().build()?.into(),
        };
        let config = ClientConfig::get(ClientType::QBittorrent, None);
        let client = TrackerClient::new(config, Some(http))?;
        match client.announce(tracker, &req(hash())).await {
            Ok(_) => Err(TrackerError::InvalidResponse("announce should fail".to_string())),
            Err(error) => Ok(error),
        }
    }

    /// Address of a server that sends each reply after reading something, then closes.
    #[cfg(not(target_arch = "wasm32"))]
    async fn scripted(replies: Vec<&'static [u8]>) -> std::io::Result<std::net::SocketAddr> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await?;
            for reply in replies {
                let _ = stream.read(&mut [0; 4096]).await?;
                stream.write_all(reply).await?;
            }
            Ok::<_, std::io::Error>(())
        });
        Ok(address)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn an_unreachable_proxy_is_not_blamed_on_the_tracker()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        // Bound but not accepting would hang, so take a free port and release it
        let closed = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        for scheme in ["http", "socks4a", "socks5h"] {
            for tracker in ["http://tracker.invalid/a", "https://tracker.invalid/a"] {
                let error = announce_error(Some(format!("{scheme}://{closed}")), tracker).await?;
                assert!(
                    matches!(error, TrackerError::ProxyError(_)),
                    "{scheme} {tracker}: {error}"
                );
            }
        }

        let error = announce_error(None, &format!("http://{closed}/announce")).await?;
        assert!(matches!(error, TrackerError::HttpError(_)), "{error}");
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn a_refused_proxy_login_is_recognized()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        const REFUSED: &[u8] =
            b"HTTP/1.1 407 Proxy Authentication Required\r\ncontent-length: 0\r\n\r\n";
        for (scheme, tracker, replies) in [
            ("http", "http://tracker.invalid/a", vec![REFUSED]),
            ("http", "https://tracker.invalid/a", vec![REFUSED]),
            ("socks5h", "http://tracker.invalid/a", vec![b"\x05\x02".as_slice(), b"\x01\x01"]),
        ] {
            let proxy = format!("{scheme}://{}", scripted(replies).await?);
            let error = announce_error(Some(proxy), tracker).await?;
            assert!(
                matches!(&error, TrackerError::ProxyError(text) if crate::proxy::is_login_failure(text)),
                "{scheme} {tracker}: {error}"
            );
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn a_tracker_the_proxy_cannot_reach_is_not_blamed_on_the_proxy()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        const BAD_GATEWAY: &[u8] = b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n";
        // Login accepted, then "host unreachable"
        let unreachable =
            vec![b"\x05\x02".as_slice(), b"\x01\x00", b"\x05\x04\x00\x01\0\0\0\0\0\0"];
        for (scheme, tracker, replies) in [
            ("http", "http://tracker.invalid/a", vec![BAD_GATEWAY]),
            ("http", "https://tracker.invalid/a", vec![BAD_GATEWAY]),
            ("socks5h", "http://tracker.invalid/a", unreachable),
        ] {
            let proxy = format!("{scheme}://{}", scripted(replies).await?);
            let error = announce_error(Some(proxy), tracker).await?;
            assert!(matches!(error, TrackerError::HttpError(_)), "{scheme} {tracker}: {error}");
        }
        Ok(())
    }
}
