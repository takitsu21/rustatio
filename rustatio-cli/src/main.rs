#![allow(clippy::print_stdout, clippy::print_stderr)]

mod cli;
mod commands;
mod json;
mod runner;
mod session;
mod tui;

use anyhow::Result;
use clap::Parser;

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let cli = cli::Cli::parse();
    commands::run(cli).await
}
