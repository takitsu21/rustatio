use super::McpServer;
use crate::api::ServerState;
use crate::mcp::{McpClients, McpConfig};
use crate::services::{AppState, WatchConfig, WatchService};
use rustatio_mcp::{input_schema, TOOLS};
use serde_json::Value;
use std::error::Error;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;

fn normalize_schema(mut schema: Value) -> Value {
    if let Value::Object(map) = &mut schema {
        for key in ["$schema", "title", "description"] {
            map.remove(key);
        }
    }
    schema
}

#[test]
fn exposes_the_expected_tools() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let data_dir = temp.path().to_string_lossy().into_owned();
    let app = AppState::new(&data_dir);
    let watch = WatchService::new(
        WatchConfig {
            watch_dir: temp.path().join("watch"),
            auto_start: false,
            enabled: false,
            max_depth: 1,
        },
        app.clone(),
    );
    let clients = Arc::new(McpClients::default());
    let state =
        ServerState { app, watch: Arc::new(RwLock::new(watch)), mcp: Some(Arc::clone(&clients)) };
    let server =
        McpServer::new(state, McpConfig { read_only: false, started_at: Instant::now() }, clients);

    let tools = server.tool_router.list_all();

    assert_eq!(tools.len(), TOOLS.len());
    for spec in TOOLS {
        let tool = tools
            .iter()
            .find(|tool| tool.name == spec.name)
            .ok_or_else(|| std::io::Error::other(format!("missing tool {}", spec.name)))?;
        assert_eq!(tool.description.as_deref(), Some(spec.description));
        let read_only =
            tool.annotations.as_ref().and_then(|annotations| annotations.read_only_hint);
        assert_eq!(read_only.unwrap_or(false), spec.read_only);
        let actual = Value::Object(tool.input_schema.as_ref().clone());
        assert_eq!(
            normalize_schema(actual),
            normalize_schema(input_schema(spec.input)),
            "input schema mismatch for {}",
            spec.name
        );
    }
    Ok(())
}
