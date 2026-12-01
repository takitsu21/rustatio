//! MCP client identity and activity tracking.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use utoipa::ToSchema;

/// One MCP client that has connected since the server started.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct McpClient {
    pub key: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub user_agent: Option<String>,
    /// Unix milliseconds.
    pub first_seen: u64,
    /// Unix milliseconds.
    pub last_seen: u64,
}

/// MCP clients seen since the server started.
///
/// Sessions can be short-lived: some clients open one HTTP session, make a
/// request, and close it immediately. Keep the client record after the session
/// ends so the status display matches the desktop app instead of flickering
/// back to zero.
#[derive(Default)]
struct Registry {
    clients: HashMap<String, McpClient>,
    sessions: HashMap<String, String>,
}

/// MCP clients seen since the server started.
///
/// Activity is tracked per session so the UI can distinguish a client that is
/// currently active from one that connected earlier but has since gone idle.
#[derive(Default)]
pub struct McpClients {
    registry: Mutex<Registry>,
}

impl McpClients {
    /// Record a client from its initialize request, merging repeat connections.
    pub fn observe(&self, name: &str, version: &str, user_agent: Option<String>) -> Option<String> {
        self.observe_at(name, version, user_agent, now_ms())
    }

    fn observe_at(
        &self,
        name: &str,
        version: &str,
        user_agent: Option<String>,
        now: u64,
    ) -> Option<String> {
        let name = name.trim().to_string();
        let version = version.trim().to_string();
        let user_agent =
            user_agent.map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        let key = identity_key(&name, user_agent.as_deref())?;
        let Ok(mut registry) = self.registry.lock() else {
            return None;
        };

        if let Some(client) = registry.clients.get_mut(&key) {
            if !name.is_empty() {
                client.name = Some(name);
            }
            if !version.is_empty() {
                client.version = Some(version);
            }
            if user_agent.is_some() {
                client.user_agent = user_agent;
            }
            client.last_seen = now;
        } else {
            registry.clients.insert(
                key.clone(),
                McpClient {
                    key: key.clone(),
                    name: (!name.is_empty()).then_some(name),
                    version: (!version.is_empty()).then_some(version),
                    user_agent,
                    first_seen: now,
                    last_seen: now,
                },
            );
        }

        Some(key)
    }

    /// Associate a transport session with the client that created it.
    pub fn bind_session(&self, session: &str, key: String) {
        let Ok(mut registry) = self.registry.lock() else {
            return;
        };
        if registry.clients.contains_key(&key) {
            registry.sessions.insert(session.to_string(), key);
        }
    }

    /// Mark the client behind a session as active.
    pub fn touch_session(&self, session: &str) {
        self.touch_session_at(session, now_ms());
    }

    fn touch_session_at(&self, session: &str, now: u64) {
        let Ok(mut registry) = self.registry.lock() else {
            return;
        };
        let Some(key) = registry.sessions.get(session).cloned() else {
            return;
        };
        if let Some(client) = registry.clients.get_mut(&key) {
            client.last_seen = now;
        }
    }

    /// Stop tracking activity for a session while keeping the known client.
    pub fn unbind_session(&self, session: &str) {
        let Ok(mut registry) = self.registry.lock() else {
            return;
        };
        registry.sessions.remove(session);
    }

    /// List known clients, sorted by first connection.
    pub fn list(&self) -> Vec<McpClient> {
        let Ok(registry) = self.registry.lock() else {
            return Vec::new();
        };
        let mut clients: Vec<McpClient> = registry.clients.values().cloned().collect();
        clients.sort_by(|left, right| {
            left.first_seen.cmp(&right.first_seen).then_with(|| left.key.cmp(&right.key))
        });
        clients
    }
}

fn identity_key(name: &str, user_agent: Option<&str>) -> Option<String> {
    let name = name.trim();
    if !name.is_empty() {
        return Some(format!("name:{name}"));
    }

    let user_agent = user_agent.map(str::trim).filter(|value| !value.is_empty())?;
    Some(format!("ua:{user_agent}"))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_clients_seen_across_short_lived_sessions() {
        let clients = McpClients::default();
        clients.observe("Claude Code", "1.2.3", Some("agent".to_string()));

        let listed = clients.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name.as_deref(), Some("Claude Code"));
        assert_eq!(listed[0].version.as_deref(), Some("1.2.3"));
        assert_eq!(listed[0].user_agent.as_deref(), Some("agent"));
        assert!(listed[0].last_seen >= listed[0].first_seen);

        clients.observe("Claude Code", "1.2.4", Some("agent".to_string()));
        let listed = clients.list();
        assert_eq!(listed.len(), 1, "repeat connections must reuse the client record");
        assert_eq!(listed[0].version.as_deref(), Some("1.2.4"));
    }

    #[test]
    fn session_activity_updates_last_seen_without_forgetting_the_client() {
        let clients = McpClients::default();
        assert_eq!(
            clients.observe_at("Agent", "1.0.0", Some("agent/1.0".to_string()), 1_000),
            Some("name:Agent".to_string())
        );
        clients.bind_session("session-1", "name:Agent".to_string());
        clients.touch_session_at("session-1", 5_000);

        assert_eq!(clients.list().first().map(|client| client.last_seen), Some(5_000));

        clients.unbind_session("session-1");
        clients.touch_session_at("session-1", 9_000);

        let listed = clients.list();
        assert_eq!(listed.len(), 1, "closing a session must keep the known client");
        assert_eq!(listed.first().map(|client| client.last_seen), Some(5_000));
    }

    #[test]
    fn falls_back_to_user_agent_when_the_client_name_is_empty() {
        let clients = McpClients::default();
        clients.observe("", "1.0.0", Some("agent/1.0".to_string()));

        let listed = clients.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "ua:agent/1.0");
        assert_eq!(listed[0].user_agent.as_deref(), Some("agent/1.0"));
    }
}
