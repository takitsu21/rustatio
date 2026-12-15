// The OpenApi derive macro generates code that triggers this lint
#![allow(clippy::needless_for_each)]

mod api;
mod app;
mod cli;
mod mcp;
mod services;
mod updates;
mod util;

fn main() {
    match cli::action(std::env::args().skip(1)) {
        cli::Action::Run => run(),
        cli::Action::Version => print_version(),
        cli::Action::Help => print_help(),
    }
}

#[tokio::main]
async fn run() {
    app::run().await;
}

#[allow(clippy::print_stdout)]
fn print_version() {
    println!("rustatio-server {}", env!("CARGO_PKG_VERSION"));
}

#[allow(clippy::print_stdout)]
fn print_help() {
    println!(
        "rustatio-server {}\n\nUsage: rustatio-server [--version] [--help]\n\nConfiguration is read from environment variables: PORT, DATA_DIR, AUTH_TOKEN, RUST_LOG.",
        env!("CARGO_PKG_VERSION")
    );
}
