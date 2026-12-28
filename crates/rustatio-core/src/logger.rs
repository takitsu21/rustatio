// Platform-agnostic logger module
// Desktop uses Tauri Emitter, CLI uses standard logging, WASM uses web_sys console

use serde::Serialize;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Display;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum number of recent log records kept in memory for diagnostics.
pub const MAX_LOG_RECORDS: usize = 500;

/// A log message retained for MCP diagnostics.
#[derive(Clone, Debug, Serialize)]
pub struct LogRecord {
    pub timestamp: u64,
    pub level: String,
    pub message: String,
}

static LOG_RECORDS: OnceLock<Mutex<VecDeque<LogRecord>>> = OnceLock::new();

fn log_records() -> &'static Mutex<VecDeque<LogRecord>> {
    LOG_RECORDS.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_RECORDS)))
}

/// Record a log message in the bounded in-memory buffer used by diagnostics.
///
/// Messages are captured before UI/IPC level filtering so agents can inspect
/// debug logs even when the UI is configured to show only info and above.
pub fn record_log(level: &str, message: &str) {
    if message.is_empty() {
        return;
    }

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let record =
        LogRecord { timestamp, level: level.to_string(), message: redact_secrets(message) };

    let mut records = match log_records().lock() {
        Ok(records) => records,
        Err(poisoned) => poisoned.into_inner(),
    };
    if records.len() >= MAX_LOG_RECORDS {
        records.pop_front();
    }
    records.push_back(record);
}

/// Return a snapshot of the recent log records in insertion order.
pub fn recent_logs() -> Vec<LogRecord> {
    let records = match log_records().lock() {
        Ok(records) => records,
        Err(poisoned) => poisoned.into_inner(),
    };
    records.iter().cloned().collect()
}

/// Redact bearer tokens and `token=` query values from a log message.
pub fn redact_secrets(message: &str) -> String {
    let message = redact_after_marker(message, "bearer ", None);
    redact_after_marker(&message, "token=", Some('&'))
}

fn redact_after_marker(message: &str, marker: &str, extra_stop: Option<char>) -> String {
    let lower = message.to_ascii_lowercase();
    let mut result = String::with_capacity(message.len());
    let mut cursor = 0;

    while let Some(relative) = lower[cursor..].find(marker) {
        let value_start = cursor + relative + marker.len();
        result.push_str(&message[cursor..value_start]);
        let value_end = message[value_start..]
            .find(|character: char| {
                character.is_whitespace()
                    || matches!(character, '"' | '\'' | ',' | ';' | ')' | ']' | '}')
                    || Some(character) == extra_stop
            })
            .map_or(message.len(), |offset| value_start + offset);
        if value_end > value_start {
            result.push_str("[REDACTED]");
        }
        cursor = value_end;
    }
    result.push_str(&message[cursor..]);
    result
}

/// Instance that log lines belong to.
#[derive(Debug, PartialEq, Eq)]
pub struct InstanceContext {
    /// Stable id sent with log events. Names are not unique, so only the id tells instances apart.
    id: String,
    /// Text shown in front of the message.
    label: String,
}

impl InstanceContext {
    /// Label the lines with the torrent name, or with the id when the torrent has none.
    pub fn new(id: impl Display, name: &str) -> Self {
        let id = id.to_string();
        let label = if name.is_empty() { id.clone() } else { name.to_string() };
        Self { id, label }
    }
}

thread_local! {
    static INSTANCE_CONTEXT: RefCell<Option<Arc<InstanceContext>>> = const { RefCell::new(None) };
}

/// Set the instance context for the current thread
pub fn set_instance_context(instance_id: Option<u32>) {
    INSTANCE_CONTEXT
        .set(instance_id.map(|instance_id| Arc::new(InstanceContext::new(instance_id, ""))));
}

/// Puts the previous instance context back when dropped, so a panic restores it too.
struct RestoreContext(Option<Arc<InstanceContext>>);

impl Drop for RestoreContext {
    fn drop(&mut self) {
        INSTANCE_CONTEXT.set(self.0.take());
    }
}

/// Run a future with its log lines labelled by instance.
///
/// The context is set on every poll and restored afterwards, so it follows the future when the
/// runtime moves it to another thread and never reaches the lines of another instance.
pub async fn in_instance_context<F: Future>(
    context: &Arc<InstanceContext>,
    future: F,
) -> F::Output {
    let mut future = pin!(future);
    poll_fn(|cx| {
        let _restore = RestoreContext(INSTANCE_CONTEXT.replace(Some(Arc::clone(context))));
        future.as_mut().poll(cx)
    })
    .await
}

/// Id of the instance whose code is running, if any
pub fn current_instance_id() -> Option<String> {
    INSTANCE_CONTEXT.with_borrow(|context| context.as_ref().map(|context| context.id.clone()))
}

/// Get the current instance context
fn get_instance_prefix() -> String {
    INSTANCE_CONTEXT.with_borrow(|context| {
        context.as_ref().map_or_else(String::new, |context| format!("[{}] ", context.label))
    })
}

#[cfg(all(not(target_arch = "wasm32"), feature = "desktop"))]
pub mod native {
    use serde::Serialize;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::OnceLock;
    use tauri::Emitter;

    // Log event payload
    #[derive(Clone, Serialize)]
    struct LogEvent {
        timestamp: u64,
        level: String,
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        instance: Option<String>,
    }

    // Global app handle storage
    static APP_HANDLE: OnceLock<AppHandleWrapper> = OnceLock::new();

    // Maximum log level to emit via IPC (0=error, 1=warn, 2=info, 3=debug, 4=trace)
    // Defaults to info (2) — matches the frontend default
    static MAX_EMIT_LEVEL: AtomicU8 = AtomicU8::new(2);

    // Wrapper to make AppHandle Send + Sync
    struct AppHandleWrapper {
        handle: tauri::AppHandle,
    }

    // Safety: tauri::AppHandle is internally Arc-based and thread-safe,
    // but doesn't implement Send/Sync due to platform abstractions.
    #[allow(unsafe_code)]
    unsafe impl Send for AppHandleWrapper {}
    #[allow(unsafe_code)]
    unsafe impl Sync for AppHandleWrapper {}

    fn level_to_u8(level: &str) -> u8 {
        match level {
            "error" => 0,
            "warn" => 1,
            "debug" => 3,
            "trace" => 4,
            _ => 2,
        }
    }

    /// Set the maximum log level for IPC emission (called from frontend via Tauri command)
    pub fn set_max_emit_level(level: &str) {
        MAX_EMIT_LEVEL.store(level_to_u8(level), Ordering::Relaxed);
    }

    /// Check if a log level should be emitted via IPC
    pub fn should_emit_level(level: &str) -> bool {
        level_to_u8(level) <= MAX_EMIT_LEVEL.load(Ordering::Relaxed)
    }

    /// Initialize the logger with the app handle
    pub fn init_logger(handle: tauri::AppHandle) {
        let _ = APP_HANDLE.set(AppHandleWrapper { handle });
    }

    fn emit_log(level: &str, message: String) {
        super::record_log(level, &message);
        if !should_emit_level(level) {
            return;
        }
        if let Some(wrapper) = APP_HANDLE.get() {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_else(|_| std::time::Duration::from_secs(0))
                .as_millis() as u64;

            let log_event = LogEvent {
                timestamp,
                level: level.to_string(),
                message,
                instance: super::current_instance_id(),
            };

            let _ = wrapper.handle.emit("log-event", log_event);
        }
    }

    pub fn info(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::info!("{prefixed}");
        emit_log("info", prefixed);
    }

    pub fn warn(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::warn!("{prefixed}");
        emit_log("warn", prefixed);
    }

    pub fn error(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::error!("{prefixed}");
        emit_log("error", prefixed);
    }

    pub fn debug(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::debug!("{prefixed}");
        emit_log("debug", prefixed);
    }

    pub fn trace(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::trace!("{prefixed}");
        emit_log("trace", prefixed);
    }
}

// CLI logger - native without desktop (no Tauri)
#[cfg(all(not(target_arch = "wasm32"), feature = "native", not(feature = "desktop")))]
pub mod native {
    /// No-op for CLI (no app handle needed)
    pub const fn init_logger() {
        // No initialization needed for CLI
    }

    /// Log at info level
    pub fn info(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::info!("{prefixed}");
    }

    /// Log at warn level
    pub fn warn(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::warn!("{prefixed}");
    }

    /// Log at error level
    pub fn error(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::error!("{prefixed}");
    }

    /// Log at debug level
    pub fn debug(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::debug!("{prefixed}");
    }

    /// Log at trace level
    pub fn trace(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        log::trace!("{prefixed}");
    }
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console, js_name = log)]
        fn console_log(s: &str);
        #[wasm_bindgen(js_namespace = console, js_name = warn)]
        fn console_warn(s: &str);
        #[wasm_bindgen(js_namespace = console, js_name = error)]
        fn console_error(s: &str);
        #[wasm_bindgen(js_namespace = console, js_name = debug)]
        fn console_debug(s: &str);
    }

    // Store log callback - will be set from JavaScript
    thread_local! {
        static LOG_CALLBACK: std::cell::RefCell<Option<js_sys::Function>> = std::cell::RefCell::new(None);
    }

    /// Set the JavaScript callback for log events (called from JS during init)
    #[wasm_bindgen]
    pub fn set_log_callback(callback: js_sys::Function) {
        LOG_CALLBACK.with(|cb| {
            *cb.borrow_mut() = Some(callback);
        });
    }

    /// Internal helper to emit log to both console and callback
    fn emit_log(level: &str, message: &str) {
        // Log to console
        match level {
            "error" => console_error(message),
            "warn" => console_warn(message),
            "debug" | "trace" => console_debug(message),
            _ => console_log(message),
        }

        // Call JavaScript callback if set
        LOG_CALLBACK.with(|cb| {
            if let Some(callback) = cb.borrow().as_ref() {
                let this = JsValue::NULL;
                let level_js = JsValue::from_str(level);
                let message_js = JsValue::from_str(message);
                let instance_js =
                    super::current_instance_id().map_or(JsValue::NULL, |id| JsValue::from_str(&id));
                let _ = callback.call3(&this, &level_js, &message_js, &instance_js);
            }
        });
    }

    /// Log at info level to browser console and UI
    pub fn info(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        emit_log("info", &prefixed);
    }

    /// Log at warn level to browser console and UI
    pub fn warn(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        emit_log("warn", &prefixed);
    }

    /// Log at error level to browser console and UI
    pub fn error(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        emit_log("error", &prefixed);
    }

    /// Log at debug level to browser console and UI
    pub fn debug(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        emit_log("debug", &prefixed);
    }

    /// Log at trace level to browser console and UI
    pub fn trace(message: &str) {
        let prefixed = format!("{}{}", super::get_instance_prefix(), message);
        emit_log("trace", &prefixed);
    }

    /// No-op for WASM (no app handle needed)
    pub fn init_logger() {
        // No initialization needed for WASM
    }
}

// Re-export based on platform
#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
pub use wasm::*;

// Macros work for both platforms
#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::logger::info(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::logger::warn(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::logger::error(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        $crate::logger::debug(&format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_trace {
    ($($arg:tt)*) => {
        $crate::logger::trace(&format!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_instance_context_prefix() {
        set_instance_context(Some(7));
        assert_eq!(get_instance_prefix(), "[7] ");
        set_instance_context(None);
        assert_eq!(get_instance_prefix(), "");
    }

    #[test]
    fn instance_context_only_covers_its_own_polls() {
        use std::task::{Context, Poll, Waker};

        let mut cx = Context::from_waker(Waker::noop());
        let mut yielded = false;
        let context = Arc::new(InstanceContext::new(1, "abc"));
        let mut future = pin!(in_instance_context(&context, async {
            let before = get_instance_prefix();
            poll_fn(|_| {
                if yielded {
                    return Poll::Ready(());
                }
                yielded = true;
                Poll::Pending
            })
            .await;
            (before, get_instance_prefix(), current_instance_id())
        }));

        set_instance_context(None);
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert_eq!(get_instance_prefix(), "");
        set_instance_context(Some(2));
        assert_eq!(
            future.as_mut().poll(&mut cx),
            Poll::Ready(("[abc] ".to_string(), "[abc] ".to_string(), Some("1".to_string())))
        );
        assert_eq!(get_instance_prefix(), "[2] ");
        assert_eq!(current_instance_id().as_deref(), Some("2"));
        set_instance_context(None);
    }

    #[test]
    fn instance_context_is_restored_after_a_panic() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use std::task::{Context, Waker};

        set_instance_context(None);
        let context = Arc::new(InstanceContext::new(1, "abc"));
        let mut future = pin!(in_instance_context(&context, async { panic!("expected") }));
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = future.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        }));

        assert!(result.is_err());
        assert_eq!(current_instance_id(), None);
    }

    #[test]
    fn unnamed_torrents_are_labelled_with_their_id() {
        assert_eq!(InstanceContext::new(7, "").label, "7");
    }

    #[test]
    fn log_records_redact_bearer_and_query_tokens() {
        record_log(
            "error",
            "logger-redaction-marker Authorization: Bearer super-secret token=abc123&x=1",
        );

        let records = recent_logs();
        let record =
            records.iter().find(|record| record.message.contains("logger-redaction-marker"));

        assert!(record.is_some());
        if let Some(record) = record {
            assert!(!record.message.contains("super-secret"));
            assert!(!record.message.contains("abc123"));
            assert!(record.message.contains("[REDACTED]"));
        }
    }

    #[test]
    fn redact_secrets_handles_case_delimiters_and_repeated_markers() {
        let redacted = redact_secrets(
            "Authorization: BEARER token-one, next bearer two)&token=secret&ok=1 token=",
        );

        assert_eq!(
            redacted,
            "Authorization: BEARER [REDACTED], next bearer [REDACTED])&token=[REDACTED]&ok=1 token="
        );
    }

    #[test]
    fn redact_secrets_preserves_text_without_secrets() {
        assert_eq!(redact_secrets("plain message"), "plain message");
    }
}
