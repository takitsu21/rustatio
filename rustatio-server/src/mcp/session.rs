//! Session tracking for the streamable HTTP MCP transport.
//!
//! `LocalSessionManager` knows which sessions exist but not who owns them.
//! This wrapper records the client from its initialize request and refreshes
//! its activity time whenever the session is used.

use crate::mcp::McpClients;
use futures::Stream;
use rmcp::model::{ClientJsonRpcMessage, ClientRequest, ServerJsonRpcMessage};
use rmcp::transport::streamable_http_server::session::local::{
    LocalSessionManager, LocalSessionManagerError,
};
use rmcp::transport::streamable_http_server::session::{
    EventStore, RestoreOutcome, ServerSseMessage, SessionId, SessionManager,
};
use std::sync::Arc;

/// Delegates to `LocalSessionManager` while tracking per-session activity.
pub struct TrackingSessionManager {
    inner: Arc<LocalSessionManager>,
    clients: Arc<McpClients>,
}

impl TrackingSessionManager {
    pub fn new(clients: Arc<McpClients>) -> Self {
        Self { inner: Arc::new(LocalSessionManager::default()), clients }
    }

    fn touch(&self, id: &SessionId) {
        self.clients.touch_session(id.as_ref());
    }
}

impl SessionManager for TrackingSessionManager {
    type Error = LocalSessionManagerError;
    type Transport = <LocalSessionManager as SessionManager>::Transport;

    async fn create_session(&self) -> Result<(SessionId, Self::Transport), Self::Error> {
        self.inner.create_session().await
    }

    async fn initialize_session(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<ServerJsonRpcMessage, Self::Error> {
        let details = initialize_details(&message);
        let response = self.inner.initialize_session(id, message).await?;

        if let Some((name, version, user_agent)) = details {
            if let Some(key) = self.clients.observe(&name, &version, user_agent) {
                self.clients.bind_session(id.as_ref(), key);
            }
        }

        Ok(response)
    }

    async fn has_session(&self, id: &SessionId) -> Result<bool, Self::Error> {
        self.inner.has_session(id).await
    }

    async fn close_session(&self, id: &SessionId) -> Result<(), Self::Error> {
        let result = self.inner.close_session(id).await;
        self.clients.unbind_session(id.as_ref());
        result
    }

    async fn create_stream(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        self.touch(id);
        self.inner.create_stream(id, message).await
    }

    async fn accept_message(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<(), Self::Error> {
        self.touch(id);
        self.inner.accept_message(id, message).await
    }

    async fn create_standalone_stream(
        &self,
        id: &SessionId,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        self.touch(id);
        self.inner.create_standalone_stream(id).await
    }

    async fn resume(
        &self,
        id: &SessionId,
        last_event_id: String,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        self.touch(id);
        self.inner.resume(id, last_event_id).await
    }

    async fn restore_session(
        &self,
        id: SessionId,
    ) -> Result<RestoreOutcome<Self::Transport>, Self::Error> {
        self.inner.restore_session(id).await
    }

    fn event_store(&self) -> Option<Arc<dyn EventStore>> {
        self.inner.event_store()
    }
}

fn initialize_details(message: &ClientJsonRpcMessage) -> Option<(String, String, Option<String>)> {
    let ClientJsonRpcMessage::Request(request) = message else {
        return None;
    };
    let ClientRequest::InitializeRequest(initialize) = &request.request else {
        return None;
    };

    let user_agent = initialize
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.headers.get(axum::http::header::USER_AGENT))
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);

    Some((
        initialize.params.client_info.name.clone(),
        initialize.params.client_info.version.clone(),
        user_agent,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::{
        ClientCapabilities, Implementation, InitializeRequest, InitializeRequestParams,
        JsonRpcRequest, RequestId, RequestNoParam,
    };

    #[test]
    fn extracts_client_details_from_initialize() {
        let params = InitializeRequestParams::new(
            ClientCapabilities::default(),
            Implementation::new("Test Client", "2.0.0"),
        );
        let request = ClientJsonRpcMessage::Request(JsonRpcRequest::new(
            RequestId::Number(1),
            ClientRequest::InitializeRequest(InitializeRequest::new(params)),
        ));

        let details = initialize_details(&request);
        assert_eq!(details, Some(("Test Client".to_string(), "2.0.0".to_string(), None)));
    }

    #[test]
    fn ignores_non_initialize_requests() {
        let request = ClientJsonRpcMessage::Request(JsonRpcRequest::new(
            RequestId::Number(1),
            ClientRequest::PingRequest(RequestNoParam::default()),
        ));

        assert_eq!(initialize_details(&request), None);
    }
}
