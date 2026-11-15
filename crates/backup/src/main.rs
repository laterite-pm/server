// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Daily database backups, run at the configured UTC times.

use std::time::{Duration, SystemTime};

use chrono::{Days, NaiveTime, Utc};
use clap::Parser;
use tokio::{process::Command, time::sleep};

use laterite_backup::dump_db;
use laterite_core::{config::get_config, logger::FileLogger, utils::LateriteError};

/// Runs database backups on the schedule in the `[backup]` config section and keeps running.
/// For a single dump, use `laterite db dump`.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Use the local `config.toml` instead of the system config.
    #[arg(long)]
    dev: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    let config = get_config(args.dev)?;

    if log::set_logger(Box::leak(Box::new(FileLogger::new(&config.log)))).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }

    if config.backup.times.is_empty() {
        return Err("no backup times configured".into());
    }

    let times = config
        .backup
        .times
        .iter()
        .map(|time| {
            NaiveTime::parse_from_str(time, "%H:%M").map_err(|e| LateriteError {
                message: format!("Invalid backup time \"{time}\", expected HH:MM: {e}"),
                error: "backup-config-error".to_string(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let pg_dump = Command::new("pg_dump")
        .arg("--version")
        .output()
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to run pg_dump: {e}"),
            error: "backup-dump-error".to_string(),
        })?;

    log::info!(
        target: "backup",
        "Using {}",
        String::from_utf8_lossy(&pg_dump.stdout).trim()
    );

    loop {
        let now = Utc::now();
        // unwrap is safe because `times` was checked to be non-empty above
        let next_run = times
            .iter()
            .map(|time| {
                let today = now.date_naive().and_time(*time).and_utc();
                if today <= now {
                    today + Days::new(1)
                } else {
                    today
                }
            })
            .min()
            .unwrap();
        let wait = next_run - now;

        log::info!(
            target: "backup",
            "Next run at {} (in {}h {}m)",
            next_run.format("%Y-%m-%d %H:%M UTC"),
            wait.num_hours(),
            wait.num_minutes() % 60
        );

        sleep(wait.to_std().unwrap_or_default()).await;

        let db = &config.database;

        let filepath = match dump_db(db, &config.backup.location).await {
            Ok(filepath) => filepath,
            Err(e) => {
                log::error!(target: "backup", "Backup of {} failed: {}", db.database, e);
                continue;
            }
        };

        log::info!(target: "backup", "Dumped {} to {}", db.database, filepath.display());

        if config.backup.retention_days == 0 {
            continue;
        }

        // Pruning only runs after a successful dump, so a failing database keeps its last good backups.
        let cutoff = SystemTime::now()
            - Duration::from_secs(u64::from(config.backup.retention_days) * 24 * 60 * 60);

        let directory = config.backup.location.join(&db.database);
        let mut entries = match tokio::fs::read_dir(&directory).await {
            Ok(entries) => entries,
            Err(e) => {
                log::error!(target: "backup", "Pruning backups of {} failed: {}", db.database, e);
                continue;
            }
        };

        let mut pruned = 0;

        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();

            if path.extension().is_none_or(|extension| extension != "dump") {
                continue;
            }

            let expired = entry
                .metadata()
                .await
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified < cutoff);

            if !expired {
                continue;
            }

            match tokio::fs::remove_file(&path).await {
                Ok(()) => pruned += 1,
                Err(e) => log::error!(target: "backup", "Failed to remove {}: {}", path.display(), e),
            }
        }

        if pruned > 0 {
            log::info!(target: "backup", "Pruned {} old dump(s) of {}", pruned, db.database);
        }
    }
}
