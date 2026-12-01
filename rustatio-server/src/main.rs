// The OpenApi derive macro generates code that triggers this lint
#![allow(clippy::needless_for_each)]

mod api;
mod app;
mod mcp;
mod services;
mod util;

#[tokio::main]
async fn main() {
    app::run().await;
}
