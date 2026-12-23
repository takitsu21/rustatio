//! Protocol-agnostic contracts shared by the Rustatio MCP hosts.
//!
//! The server and desktop app expose the same tools but use different state
//! backends and transports. This crate keeps the request types, tool metadata,
//! and pure helpers in one place without depending on either host.

pub mod catalog;
pub mod inputs;
pub mod presets;
pub mod view;
