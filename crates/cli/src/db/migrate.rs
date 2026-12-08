// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use alphadb::prelude::{AlphaDB, AlphaDBError, Get, ToleratedVerificationIssueLevel};
use colored::Colorize;
use laterite_core::config::{Config, ConfigDatabase};

use crate::dev_mode;

/// The version files in `db/`, combined by `build.rs`.
const VERSION_SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/version_source.json"));

pub async fn run(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let mut db = config.database.clone();
    if dev_mode() && db.host == "postgres" && db.port == 5432 {
        db.host = "localhost".to_string();
        db.port = 54;
    }

    let database = db.database.clone();

    // AlphaDB uses a blocking client, which can't run on an async worker thread.
    let (from, to) = tokio::task::spawn_blocking(move || migrate(&db))
        .await?
        .map_err(|e| e.message())?;

    if from == to {
        println!(
            "{} {} {}",
            database.cyan(),
            "is already up to date at version".green(),
            to.cyan()
        );
    } else {
        println!(
            "{} {} {} {} {} {}",
            "Migrated".green(),
            database.cyan(),
            "from version".green(),
            from.cyan(),
            "to".green(),
            to.cyan()
        );
    }

    Ok(())
}

fn migrate(db: &ConfigDatabase) -> Result<(String, String), AlphaDBError> {
    let mut alphadb = AlphaDB::new(alphadb::engine::postgres());

    alphadb.connect(&db.host, &db.username, &db.password, &db.database, db.port)?;
    alphadb.init()?;

    let from = alphadb.status()?.version.unwrap_or_default();

    match alphadb.update(
        VERSION_SOURCE.to_string(),
        None,
        ToleratedVerificationIssueLevel::Low,
    ) {
        Ok(()) => {}
        Err(e) if e.error == "up-to-date" => return Ok((from.clone(), from)),
        Err(e) => return Err(e),
    }

    let to = alphadb.status()?.version.unwrap_or_default();

    Ok((from, to))
}
