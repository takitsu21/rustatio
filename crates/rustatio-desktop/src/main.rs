#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod app;
mod commands;
mod error;
mod grid_import;
mod instance;
mod logging;
mod mcp;
mod peer_port;
mod persistence;
mod portable;
mod restore;
mod scheduler;
mod settings;
mod state;
mod tray;
mod watch;
#[cfg(test)]
mod watch_tests;

fn main() {
    app::run();
}
