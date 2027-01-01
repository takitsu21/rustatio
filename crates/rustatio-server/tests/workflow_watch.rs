use anyhow::{Context, Result, bail};
use reqwest::{Client, Method};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::sleep;

const TOKEN: &str = "workflow-watch-test";
const WAIT: Duration = Duration::from_secs(15);

struct TestServer {
    child: Child,
    base: String,
    watch_dir: PathBuf,
    tracker_port: u16,
    client: Client,
    tracker: JoinHandle<()>,
    _temp: TempDir,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.tracker.abort();
    }
}

impl TestServer {
    async fn start(workflow: Value, auto_start: bool) -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let watch_dir = temp.path().join("watch");
        std::fs::create_dir(&watch_dir)?;
        let data_dir = temp.path().join("data");
        std::fs::create_dir(&data_dir)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let tracker_port = listener.local_addr()?.port();
        let tracker = tokio::spawn(async move { serve_tracker(listener).await });
        let port = free_port().await?;
        let child = Command::new(env!("CARGO_BIN_EXE_rustatio-server"))
            .env("PORT", port.to_string())
            .env("DATA_DIR", data_dir)
            .env("WATCH_DIR", &watch_dir)
            .env("WATCH_ENABLED", "true")
            .env("WATCH_AUTO_START", auto_start.to_string())
            .env("AUTH_TOKEN", TOKEN)
            // No download of the client versions
            .env("CLIENT_VERSIONS_URL", "off")
            .env("MCP_ENABLED", "false")
            .env("SCHEDULER_INTERVAL_MS", "50")
            .env("RUST_LOG", "error")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn rustatio-server")?;
        let server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            watch_dir,
            tracker_port,
            client: Client::builder().timeout(Duration::from_secs(5)).build()?,
            tracker,
            _temp: temp,
        };
        server.wait_health().await?;
        server.configure(workflow).await?;
        Ok(server)
    }

    async fn wait_health(&self) -> Result<()> {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Ok(response) = self.client.get(format!("{}/health", self.base)).send().await
                && response.status().is_success()
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!("server did not become healthy");
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    async fn configure(&self, workflow: Value) -> Result<()> {
        self.api(
            Method::PUT,
            "/config/default",
            Some(json!({
                "uploadRate": 100,
                "downloadRate": 0,
                "completionPercent": 100,
                "randomizeRates": false,
                "postStopAction": "idle"
            })),
        )
        .await?;
        self.api(
            Method::PUT,
            "/workflows",
            Some(json!({
                "items": [],
                "default": workflow,
                "disabled": false,
                "revision": 0
            })),
        )
        .await?;
        Ok(())
    }

    async fn api(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut request = self
            .client
            .request(method.clone(), format!("{}/api{path}", self.base))
            .bearer_auth(TOKEN);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            bail!("{method} {path} failed ({status}): {text}");
        }
        let parsed: Value = serde_json::from_str(&text)?;
        if parsed.get("success").and_then(Value::as_bool) != Some(true) {
            bail!("{method} {path} failed: {text}");
        }
        parsed.get("data").cloned().context("response missing data")
    }

    async fn write_torrent(&self, name: &str, length: u64) -> Result<PathBuf> {
        let path = self.watch_dir.join(format!("{name}.torrent"));
        let data = torrent_bytes(name, length, self.tracker_port);
        tokio::fs::write(&path, data).await?;
        Ok(path)
    }

    async fn import(&self, name: &str, workflow: &str) -> Result<(PathBuf, String)> {
        let file = self.write_torrent(name, 1_000_000).await?;
        let items = self.wait_instances("watch import", |items| items.len() == 1).await?;
        assert_watch_source(&items[0], workflow)?;
        let id = instance_id(&items)?;
        Ok((file, id))
    }

    async fn instances(&self) -> Result<Vec<Value>> {
        let data = self.api(Method::GET, "/instances", None).await?;
        match data.as_array() {
            Some(items) => Ok(items.clone()),
            None => bail!("instances response was not an array"),
        }
    }

    async fn wait_instances(
        &self,
        label: &str,
        matches: impl Fn(&[Value]) -> bool,
    ) -> Result<Vec<Value>> {
        let deadline = Instant::now() + WAIT;
        loop {
            let items = self.instances().await?;
            if matches(&items) {
                return Ok(items);
            }
            if Instant::now() >= deadline {
                bail!("timed out waiting for {label}: {items:?}");
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    // A terminal action can finish between polls. Verify the import before allowing
    // the scheduler to run the workflow, then wait only for its durable outcome.
    async fn terminal(name: &str, workflow: &str, action: &str) -> Result<(Self, PathBuf)> {
        let server = Self::start(completion_flow(workflow, action), false).await?;
        let (file, id) = server.import(name, workflow).await?;
        server.api(Method::POST, "/grid/start", Some(json!({"ids": [id]}))).await?;
        Ok((server, file))
    }

    async fn status(&self) -> Result<Value> {
        self.api(Method::GET, "/watch/status", None).await
    }

    async fn wait_status(&self, label: &str, matches: impl Fn(&Value) -> bool) -> Result<Value> {
        let deadline = Instant::now() + WAIT;
        loop {
            let status = self.status().await?;
            if matches(&status) {
                return Ok(status);
            }
            if Instant::now() >= deadline {
                bail!("timed out waiting for {label}: {status:?}");
            }
            sleep(Duration::from_millis(100)).await;
        }
    }
}

fn instance_id(items: &[Value]) -> Result<String> {
    items
        .first()
        .and_then(|item| item.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .context("instance missing id")
}

fn condition_flow(name: &str, condition: Value, tree: &Value) -> Value {
    let mut blocks = vec![json!({"kind": "update", "next": 1}), condition];
    if let Some(items) = tree.as_array() {
        blocks.extend(items.iter().cloned());
    }
    json!({"name": name, "blocks": blocks})
}

fn completion_flow(name: &str, action: &str) -> Value {
    condition_flow(
        name,
        json!({"kind": "condition", "metric": "completion", "op": ">=", "value": 100, "next": 2, "otherwise": 3}),
        &json!([
            {"kind": action},
            {"kind": "upload", "value": 10, "next": 4},
            {"kind": "upload", "value": 10}
        ]),
    )
}

fn not_met_flow() -> Value {
    condition_flow(
        "Watch keeps file",
        json!({"kind": "condition", "metric": "ratio", "op": ">=", "value": 5, "next": 2, "otherwise": 3}),
        &json!([{"kind": "delete_file"}, {"kind": "upload", "value": 10}]),
    )
}

async fn free_port() -> Result<u16> {
    let probe = TcpListener::bind("127.0.0.1:0").await?;
    let port = probe.local_addr()?.port();
    drop(probe);
    Ok(port)
}

async fn serve_tracker(listener: TcpListener) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(handle_tracker(stream));
    }
}

async fn handle_tracker(mut stream: TcpStream) {
    let mut buffer = [0_u8; 4096];
    let _ = stream.read(&mut buffer).await;
    let body = b"d8:completei10e10:incompletei5e8:intervali1800e5:peers0:e";
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    let _ = stream.write_all(body).await;
}

fn torrent_bytes(name: &str, length: u64, tracker_port: u16) -> Vec<u8> {
    let announce = format!("http://127.0.0.1:{tracker_port}/announce");
    let info = format!(
        "d6:lengthi{length}e4:name{}:{name}12:piece lengthi16384e6:pieces20:{pad}e",
        name.len(),
        pad = "a".repeat(20)
    );
    format!("d8:announce{}:{announce}4:info{info}e", announce.len()).into_bytes()
}

fn state_is(item: &Value, expected: &str) -> bool {
    item["stats"]["state"].as_str().is_some_and(|state| state.eq_ignore_ascii_case(expected))
}

fn assert_watch_source(item: &Value, workflow: &str) -> Result<()> {
    if item["source"] != "watch_folder" {
        bail!("expected watch_folder source: {item}");
    }
    if item["config"]["workflow"]["name"] != workflow {
        bail!("default workflow was not applied: {item}");
    }
    Ok(())
}

#[tokio::test]
async fn watch_stop_workflow_stops_and_keeps_torrent_file() -> Result<()> {
    let (server, file) = TestServer::terminal("stop-demo", "Watch stop", "stop").await?;
    let items = server
        .wait_instances("stop condition met", |items| {
            items.len() == 1
                && items[0]["stats"]["stop_condition_met"] == true
                && items[0]["stats"]["post_stop_action"] == "stop_seeding"
        })
        .await?;
    if !state_is(&items[0], "stopped") {
        bail!("expected stopped state: {}", items[0]);
    }
    if !Path::new(&file).exists() {
        bail!("stop workflow must keep the watch file");
    }
    let status = server.status().await?;
    if status["enabled"] != true || status["loaded_count"] != 1 {
        bail!("unexpected watch status: {status}");
    }
    Ok(())
}

#[tokio::test]
async fn watch_idle_workflow_keeps_connection_and_file() -> Result<()> {
    let server = TestServer::start(completion_flow("Watch idle", "idle"), true).await?;
    let (file, _) = server.import("idle-demo", "Watch idle").await?;
    let items = server
        .wait_instances("idle condition met", |items| {
            items.len() == 1
                && items[0]["stats"]["is_idling"] == true
                && items[0]["stats"]["stop_condition_met"] == true
                && items[0]["stats"]["post_stop_action"] == "idle"
        })
        .await?;
    if !state_is(&items[0], "running")
        || items[0]["stats"]["current_upload_rate"].as_f64() != Some(0.0)
        || items[0]["stats"]["current_download_rate"].as_f64() != Some(0.0)
    {
        bail!("idle workflow must keep running with zero rates: {}", items[0]);
    }
    if !Path::new(&file).exists() {
        bail!("idle workflow must keep the watch file");
    }
    Ok(())
}

#[tokio::test]
async fn watch_delete_file_workflow_removes_file_and_instance() -> Result<()> {
    let (server, file) =
        TestServer::terminal("delete-demo", "Watch cleanup", "delete_file").await?;
    server.wait_instances("instance removal", <[Value]>::is_empty).await?;
    if Path::new(&file).exists() {
        bail!("delete_file workflow must remove the watch file");
    }
    Ok(())
}

#[tokio::test]
async fn grid_delete_removes_the_watch_file_only_when_asked() -> Result<()> {
    let server = TestServer::start(not_met_flow(), false).await?;
    let (removed, id) = server.import("remove-file", "Watch keeps file").await?;
    let body = json!({"ids": [id], "delete_files": true});
    let result = server.api(Method::POST, "/grid/delete", Some(body)).await?;
    if result["succeeded"] != json!([id]) || removed.exists() {
        bail!("the watch file must be deleted with its instance: {result}");
    }
    server.wait_instances("first removal", <[Value]>::is_empty).await?;

    let (kept, id) = server.import("keep-file", "Watch keeps file").await?;
    server.api(Method::POST, "/grid/delete", Some(json!({"ids": [id]}))).await?;
    if !kept.exists() {
        bail!("deleting an instance must keep its file by default");
    }
    Ok(())
}

#[tokio::test]
async fn watch_delete_action_removes_instance_and_keeps_file() -> Result<()> {
    let (server, file) =
        TestServer::terminal("delete-instance-demo", "Watch delete", "delete").await?;
    server.wait_instances("instance removal", <[Value]>::is_empty).await?;
    if !Path::new(&file).exists() {
        bail!("delete action must keep the watch file");
    }
    server.wait_status("watch loaded count cleared", |status| status["loaded_count"] == 0).await?;
    Ok(())
}

#[tokio::test]
async fn watch_unmatched_condition_keeps_running_instance_and_file() -> Result<()> {
    let server = TestServer::start(not_met_flow(), true).await?;
    let (file, id) = server.import("keep-demo", "Watch keeps file").await?;
    server
        .wait_instances("auto-start", |items| items.len() == 1 && state_is(&items[0], "running"))
        .await?;
    let stats = server.api(Method::POST, &format!("/faker/{id}/stats-only"), None).await?;
    if stats["stop_condition_met"] != false
        || stats["delete_torrent_file"] != false
        || stats["state"].as_str().is_none_or(|state| !state.eq_ignore_ascii_case("running"))
    {
        bail!("condition should not match yet: {stats}");
    }
    if !Path::new(&file).exists() {
        bail!("unmatched workflow must keep the watch file");
    }
    let items = server.instances().await?;
    if items.len() != 1 || items[0]["id"] != id.as_str() {
        bail!("instance must remain after unmatched condition: {items:?}");
    }
    Ok(())
}
