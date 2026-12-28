use crate::services::events::LogEvent;
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

pub struct BroadcastLayer {
    sender: Arc<broadcast::Sender<LogEvent>>,
}

impl BroadcastLayer {
    pub fn new(sender: broadcast::Sender<LogEvent>) -> Self {
        Self { sender: Arc::new(sender) }
    }
}

struct MessageVisitor {
    message: String,
}

impl MessageVisitor {
    const fn new() -> Self {
        Self { message: String::new() }
    }
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
            // Remove surrounding quotes if present
            if self.message.starts_with('"') && self.message.ends_with('"') {
                self.message = self.message[1..self.message.len() - 1].to_string();
            }
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        }
    }
}

impl<S: Subscriber> Layer<S> for BroadcastLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        // Everything logged through the log crate has the target "log", dependencies included.
        // The normalized metadata holds the crate that really logged it.
        let normalized = event.normalized_metadata();
        let target = normalized.as_ref().map_or_else(|| event.metadata().target(), |m| m.target());

        // Exclude noisy dependencies such as mio, notify, hyper, and reqwest.
        if !target.starts_with("rustatio_") {
            return;
        }

        // Extract the message
        let mut visitor = MessageVisitor::new();
        event.record(&mut visitor);

        if visitor.message.is_empty() {
            return;
        }

        // Convert level to string
        let level = match *event.metadata().level() {
            Level::ERROR => "error",
            Level::WARN => "warn",
            Level::INFO => "info",
            Level::DEBUG => "debug",
            Level::TRACE => "trace",
        };

        // Send to broadcast channel (ignore errors - no subscribers is fine)
        rustatio_core::logger::record_log(level, &visitor.message);
        // Events are dispatched on the thread that logs them, where the instance is still set
        let instance = rustatio_core::logger::current_instance_id();
        let _ = self.sender.send(LogEvent::new(level, visitor.message, instance));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_log::log::{Level as LogLevel, Record};
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn only_forwards_rustatio_logs() {
        let (sender, mut receiver) = broadcast::channel(8);
        let subscriber = tracing_subscriber::registry().with(BroadcastLayer::new(sender));

        tracing::subscriber::with_default(subscriber, || {
            for (target, message) in [
                ("mio::poll", "registering event source with poller"),
                ("reqwest::retry", "shouldn't retry!"),
                ("rustatio_core::logger::native", "Starting ratio faker"),
            ] {
                let mut record = Record::builder();
                record.target(target).level(LogLevel::Trace);
                let sent =
                    tracing_log::format_trace(&record.args(format_args!("{message}")).build());
                assert!(sent.is_ok());
            }
            tracing::info!(target: "hyper::client", "connected");
            tracing::info!(target: "rustatio_server::app", "listening");
        });

        let messages: Vec<_> =
            std::iter::from_fn(|| receiver.try_recv().ok()).map(|event| event.message).collect();
        assert_eq!(messages, ["Starting ratio faker", "listening"]);
    }
}
