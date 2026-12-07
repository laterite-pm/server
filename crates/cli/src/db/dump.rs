// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::PathBuf;

use colored::Colorize;
use laterite_backup::dump_db;
use laterite_core::config::Config;

use crate::dev_mode;

pub async fn run(
    config: &Config,
    output: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = output.unwrap_or_else(|| config.backup.location.clone());

    // Same docker host rewrite as `build_state`, so the cli can run outside Docker
    let mut db = config.database.clone();
    if dev_mode() && db.host == "postgres" && db.port == 5432 {
        db.host = "localhost".to_string();
        db.port = 54;
    }

    let filepath = dump_db(&db, &directory).await?;

    println!(
        "{} {} to {}",
        "Dumped".green(),
        db.database.cyan(),
        filepath.display()
    );

    Ok(())
}
