// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use colored::Colorize;
use inquire::Confirm;
use laterite_backup::restore_db;
use laterite_core::config::Config;

use crate::dev_mode;

pub async fn run(
    config: &Config,
    file: &Path,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut db = config.database.clone();

    if !file.is_file() {
        return Err(format!("dump file not found: {}", file.display()).into());
    }

    if !yes {
        println!(
            "\n{}",
            "This replaces the current contents of the database with the dump. It cannot be undone."
                .yellow()
        );

        if !Confirm::new(&format!(
            "Restore {} from {}?",
            db.database.cyan(),
            file.display()
        ))
        .with_default(false)
        .prompt()?
        {
            return Ok(());
        }
    }

    // Same docker host rewrite as `build_state`, so the cli can run outside Docker
    if dev_mode() && db.host == "postgres" && db.port == 5432 {
        db.host = "localhost".to_string();
        db.port = 54;
    }

    restore_db(&db, file).await?;

    println!(
        "{} {} from {}",
        "Restored".green(),
        db.database.cyan(),
        file.display()
    );

    Ok(())
}
