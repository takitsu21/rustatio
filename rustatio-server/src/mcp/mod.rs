//! MCP server exposed at `/mcp`.
//!
//! The MCP surface is optional and additive: it is disabled by default, needs
//! `AUTH_TOKEN`, and never changes the existing `/api` routes.

mod activity;
mod clients;
mod config;
mod ops;
mod router;
mod server;
mod session;

pub use clients::{McpClient, McpClients};
pub use config::{config, McpConfig};
pub use router::router;
