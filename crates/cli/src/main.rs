// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use clap::{Parser, Subcommand};
use std::sync::OnceLock;

use laterite_core::auth::init_auth_keys;
use laterite_core::config::get::get_config;
use laterite_core::database::connect::connect;
use laterite_core::AppState;

mod auth;
mod db;
mod export;
mod import;
mod projects;
mod tasks;
mod trash;

use auth::AuthCommand;
use db::DbCommand;
use export::ExportCommand;
use import::ImportCommand;
use projects::ProjectCommand;
use tasks::TaskCommand;
use trash::TrashCommand;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// Use the local `config.toml` instead of the system config.
    #[arg(long, global = true)]
    dev: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Verify config and database connectivity.
    Health,

    /// Database maintenance commands.
    Db {
        #[command(subcommand)]
        command: DbCommand,
    },

    /// Authentication commands.
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },

    /// Project management commands.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },

    /// Task maintenance commands.
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },

    /// Trash maintenance commands.
    Trash {
        #[command(subcommand)]
        command: TrashCommand,
    },

    /// Export a project or task to a JSON file.
    Export {
        #[command(subcommand)]
        command: ExportCommand,
    },

    /// Import a project or task from an exported JSON file.
    Import {
        #[command(subcommand)]
        command: ImportCommand,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .format(|buf, record| {
            use std::io::Write;
            writeln!(buf, "{}", record.args())
        })
        .init();

    let cli = Cli::parse();

    let _ = DEV_MODE.set(cli.dev);

    let config = get_config(cli.dev)?;

    match cli.command {
        Command::Health => health(&config).await,
        Command::Db { command } => db::run(command, &config).await,
        Command::Auth { command } => auth::run(command, &config).await,
        Command::Project { command } => projects::run(command, &config).await,
        Command::Task { command } => tasks::run(command, &config).await,
        Command::Trash { command } => trash::run(command, &config).await,
        Command::Export { command } => export::run(command, &config).await,
        Command::Import { command } => import::run(command, &config).await,
    }
}

pub(crate) async fn build_state(
    config: &laterite_core::config::Config,
) -> Result<AppState, Box<dyn std::error::Error>> {
    let db = &config.database;

    let auth_keys = init_auth_keys(&config.auth.key_file).await?;

    // Rewrite host when docker creds are used, this way the cli can run outside Docker
    let (host, port) = if dev_mode() && db.host == "postgres" && db.port == 5432 {
        ("localhost".to_string(), 54)
    } else {
        (db.host.clone(), db.port)
    };

    let db_pool = connect(&host, port, &db.username, &db.password, &db.database).await?;
    let (notification_events, _) = tokio::sync::broadcast::channel(256);
    let mailer = laterite_core::mail::connect(&config.mail).await?;
    let storage = laterite_core::storage::Storage::from_config(&config.storage)?;

    Ok(AppState {
        auth_keys,
        db_pool,
        config: config.clone(),
        notification_events,
        mailer,
        storage,
    })
}

/// Set from `--dev` at startup, so dev-only behavior doesn't need the flag
/// threaded through every command.
static DEV_MODE: OnceLock<bool> = OnceLock::new();

fn dev_mode() -> bool {
    DEV_MODE.get().copied().unwrap_or(false)
}

async fn health(config: &laterite_core::config::Config) -> Result<(), Box<dyn std::error::Error>> {
    build_state(config).await?;

    println!("ok: {}", config.database.database);

    Ok(())
}
