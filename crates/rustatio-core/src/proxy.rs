//! Global proxy configuration for tracker traffic.

use serde::{Deserialize, Serialize};

/// Proxy applied to tracker announce and scrape requests.
///
/// Settings are optional and additive: missing fields default to a disabled
/// proxy, so older persisted states and API payloads keep working.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettings {
    pub enabled: bool,
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl ProxySettings {
    /// Whether a usable proxy is configured.
    pub fn is_configured(&self) -> bool {
        self.enabled && !self.url.trim().is_empty()
    }

    /// Whether a usable HTTP proxy, as opposed to a SOCKS one, is configured.
    #[cfg(not(target_arch = "wasm32"))]
    fn is_http(&self) -> bool {
        self.is_configured() && self.url.trim().to_ascii_lowercase().starts_with("http://")
    }

    /// Validate the configured URL. Disabled settings are always valid.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }

        let url = self.url.trim();
        if url.is_empty() {
            return Err("Proxy URL is required when the proxy is enabled".to_string());
        }

        let lower = url.to_ascii_lowercase();
        let supported = ["http://", "socks4://", "socks4a://", "socks5://", "socks5h://"];
        if !supported.iter().any(|scheme| lower.starts_with(scheme)) {
            return Err(
                "Proxy URL must start with http://, socks4://, socks4a://, socks5:// or socks5h://"
                    .to_string(),
            );
        }

        proxy_address(url).map(drop)
    }
}

/// The address to give to the HTTP library.
///
/// The library silently connects directly when it cannot read a proxy address, for example
/// with `ü` in the host. So the host is converted to ASCII, and refused if that is not enough.
fn proxy_address(address: &str) -> Result<url::Url, String> {
    let mut url = url::Url::parse(address).map_err(|e| format!("Invalid proxy URL: {e}"))?;
    // The URL parser only converts the hosts of web addresses
    let web = url::Url::parse(&format!("http://{}", url.host_str().unwrap_or_default()))
        .map_err(|e| format!("Invalid proxy host: {e}"))?;
    let host = web.host_str().unwrap_or_default();
    let is_ip = !matches!(web.host(), Some(url::Host::Domain(_)));
    if !is_ip && !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
        return Err("Proxy host contains invalid characters".to_string());
    }
    url.set_host(Some(host)).map_err(|e| format!("Invalid proxy host: {e}"))?;
    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// HTTP client for tracker traffic.
///
/// Catalog and IP lookups use the default redirect policy. For HTTP proxies, tracker
/// requests share a separate client so each redirect can be sent as a fresh request.
#[derive(Debug, Clone, Default)]
pub struct TrackerHttpClient {
    client: reqwest::Client,
    #[cfg(not(target_arch = "wasm32"))]
    http_proxy: Option<reqwest::Client>,
    /// Whether a proxy from the settings, of any type, is used.
    #[cfg(not(target_arch = "wasm32"))]
    proxied: bool,
}

impl From<reqwest::Client> for TrackerHttpClient {
    fn from(client: reqwest::Client) -> Self {
        Self {
            client,
            #[cfg(not(target_arch = "wasm32"))]
            http_proxy: None,
            #[cfg(not(target_arch = "wasm32"))]
            proxied: false,
        }
    }
}

impl std::ops::Deref for TrackerHttpClient {
    type Target = reqwest::Client;

    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

impl TrackerHttpClient {
    /// Send one tracker GET. With an HTTP proxy, reqwest's automatic redirects lose
    /// proxy auth across origins and report connect errors against the initial URL.
    pub(crate) async fn tracker_get(
        &self,
        url: &str,
        agent: &str,
    ) -> reqwest::Result<reqwest::Response> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(client) = &self.http_proxy {
            return native::proxied_get(client, url, agent).await;
        }

        self.client.get(url).header(reqwest::header::USER_AGENT, agent).send().await
    }

    /// Whether the request failed because of the proxy rather than the tracker.
    /// `description` is the error as returned by `describe`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_proxy_failure(&self, error: &reqwest::Error, description: &str) -> bool {
        // HTTPS and SOCKS go through a tunnel, whose errors say which side failed
        let plain_http = error.url().is_some_and(|url| url.scheme() == "http");
        (self.http_proxy.is_some() && plain_http && error.is_connect())
            || is_proxy_error_text(description)
    }

    /// Whether requests go through a proxy from the settings.
    #[cfg(not(target_arch = "wasm32"))]
    pub const fn uses_proxy(&self) -> bool {
        self.proxied
    }

    /// Whether the request timed out behind a proxy, which does not say which side stalled.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_proxied_timeout(&self, error: &reqwest::Error) -> bool {
        self.proxied && error.is_timeout()
    }

    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::unused_self)]
    pub(crate) const fn is_proxied_timeout(&self, _error: &reqwest::Error) -> bool {
        false
    }

    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::unused_self)]
    pub(crate) const fn is_proxy_failure(
        &self,
        _error: &reqwest::Error,
        _description: &str,
    ) -> bool {
        false
    }
}

/// Whether an error message from the HTTP library blames the proxy itself. Its error types are
/// private. Refusals that can also come from the tracker being down are left out.
#[cfg(not(target_arch = "wasm32"))]
fn is_proxy_error_text(text: &str) -> bool {
    [
        "tunnel error: failed to create underlying connection",
        "tunnel error: io error",
        "tunnel error: unexpected end of file",
        "tunnel error: proxy authorization required",
        "tunnel error: proxy response headers too long",
        "SOCKS error: failed to create underlying connection",
        "SOCKS error: io error",
        "SOCKS error: failed parsing server response",
        "SOCKS error: server does not support user/pass authentication",
        "SOCKS error: server implements authentication incorrectly",
        "SOCKS error: credentials not accepted",
        "SOCKS error: connection not allowed",
        "SOCKS error: server ident service",
    ]
    .iter()
    .any(|cause| text.contains(cause))
}

/// Whether a proxy failure is about the username and password.
pub(crate) fn is_login_failure(text: &str) -> bool {
    [
        "407 Proxy Authentication Required",
        "proxy authorization required",
        "server does not support user/pass authentication",
        "server implements authentication incorrectly",
        "credentials not accepted",
    ]
    .iter()
    .any(|cause| text.contains(cause))
}

/// Flatten an error and its source chain into a single readable message.
///
/// `reqwest::Error`'s top-level display is generic ("error sending request
/// for url ..."); the actionable cause (for example "proxy authorization
/// required" or "credentials not accepted") lives in its source chain.
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current = Some(error);

    while let Some(err) = current {
        let text = err.to_string();
        if !text.is_empty() && !parts.iter().any(|part| part.contains(&text)) {
            parts.push(text);
        }
        current = err.source();
    }

    parts.join(": ")
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{ProxySettings, TrackerHttpClient, describe, proxy_address};

    /// Total timeout applied to tracker requests.
    const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
    /// Maximum time to establish a connection, including proxy and TLS handshakes.
    const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
    /// Public IP services, from most to least detailed.
    pub const IP_LOOKUP_URLS: [&str; 3] =
        ["http://ip-api.com/json", "https://ipinfo.io/json", "https://api.ipify.org?format=json"];

    /// Build an HTTP client builder that routes through the configured proxy.
    ///
    /// When no proxy is configured, system proxy environment variables are
    /// still honored by reqwest. Requests always carry a timeout so a stalled
    /// proxy or tracker cannot leave a faker stuck starting or stopping.
    pub fn builder(settings: Option<&ProxySettings>) -> Result<reqwest::ClientBuilder, String> {
        builder_with(settings, REQUEST_TIMEOUT)
    }

    pub(super) fn builder_with(
        settings: Option<&ProxySettings>,
        timeout: std::time::Duration,
    ) -> Result<reqwest::ClientBuilder, String> {
        let mut builder =
            reqwest::Client::builder().timeout(timeout).connect_timeout(CONNECT_TIMEOUT);

        if let Some(settings) = settings.filter(|settings| settings.is_configured()) {
            settings.validate()?;

            let mut proxy = reqwest::Proxy::all(proxy_address(settings.url.trim())?)
                .map_err(|e| format!("Invalid proxy URL: {e}"))?;

            let username = settings.username.as_deref().map(str::trim).filter(|v| !v.is_empty());
            if let Some(username) = username {
                proxy = proxy.basic_auth(username, settings.password.as_deref().unwrap_or(""));
            }

            builder = builder.proxy(proxy);
        }

        Ok(builder)
    }

    /// Build an HTTP client for tracker traffic.
    ///
    /// Only a proxy from `settings` gets the redirect and error handling for HTTP proxies.
    /// One from the environment is applied inside reqwest, so when it is down, plain HTTP
    /// requests report the tracker as unavailable.
    pub fn build_client(settings: Option<&ProxySettings>) -> Result<TrackerHttpClient, String> {
        let build = |builder: reqwest::ClientBuilder| {
            builder.build().map_err(|e| format!("Failed to build HTTP client: {e}"))
        };
        let client = build(builder(settings)?)?;
        let http_proxy = if settings.is_some_and(ProxySettings::is_http) {
            Some(build(builder(settings)?.redirect(reqwest::redirect::Policy::none()))?)
        } else {
            None
        };
        let proxied = settings.is_some_and(ProxySettings::is_configured);
        Ok(TrackerHttpClient { client, http_proxy, proxied })
    }

    /// Client for the saved default proxy. One that cannot be used blocks the traffic until it
    /// is fixed, like a named one.
    pub fn restore_client(settings: &ProxySettings) -> TrackerHttpClient {
        settings.validate().and_then(|()| build_client(Some(settings))).unwrap_or_else(|err| {
            log::warn!("The saved default proxy cannot be used: {err}");
            // Panics rather than connecting directly if no client can be built at all
            blocked_client().unwrap_or_default()
        })
    }

    /// A client that always fails, for when a direct connection would reveal the real IP.
    /// Nothing can listen on port 0, so every request fails as an unavailable proxy.
    pub fn blocked_client() -> Result<TrackerHttpClient, String> {
        build_client(Some(&ProxySettings {
            enabled: true,
            url: "http://127.0.0.1:0".to_string(),
            ..ProxySettings::default()
        }))
    }

    pub(super) async fn proxied_get(
        client: &reqwest::Client,
        url: &str,
        agent: &str,
    ) -> reqwest::Result<reqwest::Response> {
        use reqwest::header::{LOCATION, USER_AGENT};

        let started = std::time::Instant::now();
        let mut response = client.get(url).header(USER_AGENT, agent).send().await?;
        // Match reqwest's ten-redirect limit. The tracker rejects any remaining 3xx.
        for _ in 0..10 {
            let location = response.headers().get(LOCATION).and_then(|value| value.to_str().ok());
            let Some(next) = redirect_target(response.status(), response.url(), location) else {
                break;
            };
            // Only reuse the user agent. reqwest supplies auth to the proxy on GET
            // or CONNECT and keeps it out of the tunneled HTTPS request. Credentials
            // in the redirect address only go to the host it names.
            drop(response);
            response = client
                .get(next)
                .header(USER_AGENT, agent)
                .timeout(REQUEST_TIMEOUT.saturating_sub(started.elapsed()))
                .send()
                .await?;
        }
        Ok(response)
    }

    /// Address a reply redirects to, if it is a redirect that can be followed.
    pub(super) fn redirect_target(
        status: reqwest::StatusCode,
        from: &url::Url,
        location: Option<&str>,
    ) -> Option<url::Url> {
        if !matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
            return None;
        }
        let next = from.join(location?).ok()?;
        matches!(next.scheme(), "http" | "https").then_some(next)
    }

    /// Fetch the public egress IP, optionally through the configured proxy.
    pub async fn fetch_public_ip(settings: Option<&ProxySettings>) -> Result<String, String> {
        let client = builder(settings)?
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

        let response = client
            .get("https://api.ipify.org")
            .send()
            .await
            .map_err(|e| format!("Proxy request failed: {}", describe(&e)))?;

        let status = response.status();
        let body = response.text().await.map_err(|e| format!("Failed to read response: {e}"))?;
        let ip = body.trim().to_string();

        if !status.is_success() {
            return Err(format!("Proxy test failed with status {status}"));
        }
        if ip.is_empty() || ip.len() > 64 {
            return Err("Proxy test returned an unexpected response".to_string());
        }

        Ok(ip)
    }

    /// Look up the public IP trackers see, using the client that talks to them.
    /// Returns the reply of the first service in `urls` that sends an IP.
    pub async fn lookup_public_ip(
        client: &reqwest::Client,
        urls: &[&str],
    ) -> Result<serde_json::Value, String> {
        for url in urls {
            match fetch_ip_details(client, url).await {
                Ok(details) => return Ok(details),
                Err(error) => log::warn!("IP lookup with {url} failed: {error}"),
            }
        }
        Err("All IP lookup services failed".to_string())
    }

    async fn fetch_ip_details(
        client: &reqwest::Client,
        url: &str,
    ) -> Result<serde_json::Value, String> {
        let response = client
            .get(url)
            .timeout(CONNECT_TIMEOUT)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| describe(&error))?;
        let body = response.bytes().await.map_err(|error| describe(&error))?;
        let details: serde_json::Value =
            serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        if details["query"].is_string() || details["ip"].is_string() {
            Ok(details)
        } else {
            Err("reply has no IP".to_string())
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::blocked_client;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    IP_LOOKUP_URLS, build_client, builder, fetch_public_ip, lookup_public_ip, restore_client,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_proxy_is_not_configured() {
        let settings = ProxySettings::default();
        assert!(!settings.is_configured());
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn enabled_proxy_requires_supported_scheme() {
        let mut settings = ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..Default::default()
        };
        assert!(settings.validate().is_err());

        settings.url = "https://proxy.local:8443".to_string();
        assert!(settings.validate().is_err());

        settings.url = "http://proxy.local:8080".to_string();
        assert!(settings.validate().is_ok());

        settings.url = "socks5h://127.0.0.1:1080".to_string();
        assert!(settings.validate().is_ok());
        assert!(settings.is_configured());

        for url in ["socks5h://", "socks5h://a{b}:1080", "http://a\"b:80", "socks5://a%20b:1080"] {
            settings.url = url.to_string();
            assert!(settings.validate().is_err(), "{url}");
        }
    }

    #[test]
    fn proxy_hosts_are_converted_to_ascii() -> Result<(), String> {
        for (address, expected) in [
            ("socks5h://münchen.example:1080", "socks5h://xn--mnchen-3ya.example:1080"),
            ("socks5h://m%C3%BCnchen.example:80", "socks5h://xn--mnchen-3ya.example:80"),
            ("http://münchen.example:8080", "http://xn--mnchen-3ya.example:8080/"),
            // Full-width digits
            ("socks5h://１２７.0.0.1:1080", "socks5h://127.0.0.1:1080"),
            ("socks4a://my_proxy/päth?a#b", "socks4a://my_proxy"),
            ("socks5://us%40er:p%3Aw@[::1]:1080", "socks5://us%40er:p%3Aw@[::1]:1080"),
        ] {
            assert_eq!(proxy_address(address)?.as_str(), expected);
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn only_web_redirects_are_followed() -> Result<(), Box<dyn std::error::Error>> {
        let from = url::Url::parse("http://tracker.test/old/announce?a=1")?;
        let target = |status: u16, location| {
            let status = reqwest::StatusCode::from_u16(status).ok()?;
            super::native::redirect_target(status, &from, location).map(String::from)
        };
        for (location, expected) in [
            ("https://other.test/a", Some("https://other.test/a")),
            ("/announce", Some("http://tracker.test/announce")),
            ("new", Some("http://tracker.test/old/new")),
            ("ftp://other.test/a", None),
            ("http://", None),
        ] {
            for status in [301, 302, 303, 307, 308] {
                assert_eq!(target(status, Some(location)).as_deref(), expected, "{location}");
            }
        }
        assert_eq!(target(302, None), None);
        assert_eq!(target(200, Some("/announce")), None);
        assert_eq!(target(304, Some("/announce")), None);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn error_texts_say_whether_the_proxy_failed() {
        // (error text, blames the proxy, is about the login)
        for (text, proxy, login) in [
            ("tunnel error: failed to create underlying connection: tcp error", true, false),
            ("tunnel error: proxy authorization required", true, true),
            ("SOCKS error: failed to create underlying connection: tcp error", true, false),
            ("SOCKS error: credentials not accepted", true, true),
            ("SOCKS error: server does not support user/pass authentication", true, true),
            // The proxy works, but the tracker may be down
            ("tunnel error: unsuccessful", false, false),
            ("SOCKS error: host unreachable", false, false),
            ("tcp connect error: Connection refused", false, false),
        ] {
            let text = format!("error sending request: client error (Connect): {text}");
            assert_eq!(is_proxy_error_text(&text), proxy, "{text}");
            assert_eq!(is_login_failure(&text), login, "{text}");
        }
        assert!(is_login_failure("HTTP status: 407 Proxy Authentication Required"));
    }

    #[test]
    fn enabled_proxy_requires_url() {
        let settings =
            ProxySettings { enabled: true, url: "   ".to_string(), ..Default::default() };
        assert!(!settings.is_configured());
        assert!(settings.validate().is_err());
    }

    #[test]
    fn settings_round_trip_through_json() {
        let settings = ProxySettings {
            enabled: true,
            url: "socks5h://proxy.local:1080".to_string(),
            username: Some("user".to_string()),
            password: Some("pass".to_string()),
        };
        let json = serde_json::to_string(&settings).unwrap_or_default();
        let parsed: ProxySettings = serde_json::from_str(&json).unwrap_or_default();
        assert_eq!(parsed, settings);
    }

    #[test]
    fn missing_fields_default_to_disabled() {
        let parsed: ProxySettings = serde_json::from_str("{}").unwrap_or_default();
        assert_eq!(parsed, ProxySettings::default());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn builder_applies_and_rejects_proxy_settings() {
        let settings = ProxySettings {
            enabled: true,
            url: "socks5://127.0.0.1:9".to_string(),
            ..Default::default()
        };
        assert!(builder(Some(&settings)).is_ok());

        let invalid =
            ProxySettings { enabled: true, url: "not-a-url".to_string(), ..Default::default() };
        assert!(builder(Some(&invalid)).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn client_times_out_on_stalled_server() {
        let Ok(listener) = tokio::net::TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    drop(stream);
                });
            }
        });

        let Ok(client) = super::native::builder_with(None, std::time::Duration::from_millis(150))
            .and_then(|builder| builder.build().map_err(|error| error.to_string()))
        else {
            return;
        };

        let result = client.get(format!("http://{addr}")).send().await;
        assert!(result.is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn serve_once(
        status: &'static str,
        body: &'static str,
    ) -> std::io::Result<std::net::SocketAddr> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await?;
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await?;
            let length = body.len();
            let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{body}");
            stream.write_all(reply.as_bytes()).await
        });
        Ok(addr)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn ip_lookup_tries_services_until_one_sends_an_ip()
    -> Result<(), Box<dyn std::error::Error>> {
        let client = reqwest::Client::builder().no_proxy().build()?;
        let limited = format!("http://{}", serve_once("429 Too Many Requests", "{}").await?);
        let empty = format!("http://{}", serve_once("200 OK", r#"{"status":"fail"}"#).await?);
        let good = format!("http://{}", serve_once("200 OK", r#"{"ip":"203.0.113.7"}"#).await?);

        let details = super::lookup_public_ip(&client, &[&limited, &empty, &good]).await?;
        assert_eq!(details["ip"], "203.0.113.7");
        assert!(super::lookup_public_ip(&client, &[]).await.is_err());
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn describe_joins_error_sources() {
        #[derive(Debug)]
        struct Inner;
        impl std::fmt::Display for Inner {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("credentials not accepted")
            }
        }
        impl std::error::Error for Inner {}

        #[derive(Debug)]
        struct Outer(Inner);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("error connecting to socks proxy")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }

        assert_eq!(
            super::describe(&Outer(Inner)),
            "error connecting to socks proxy: credentials not accepted"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn describe_skips_messages_already_present() {
        #[derive(Debug)]
        struct Inner;
        impl std::fmt::Display for Inner {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("proxy authorization required")
            }
        }
        impl std::error::Error for Inner {}

        #[derive(Debug)]
        struct Outer;
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("proxy authorization required")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&Inner)
            }
        }

        assert_eq!(super::describe(&Outer), "proxy authorization required");
    }
}
