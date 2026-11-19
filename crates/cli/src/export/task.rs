// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::PathBuf;

use colored::Colorize;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    export::export_task,
};
use sqlx::types::Uuid;

use super::write_export;
use crate::build_state;

pub async fn run(
    config: &Config,
    task: Uuid,
    associated: Uuid,
    output: Option<PathBuf>,
    force: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;

    let export = match export_task(&state, task, associated, Actor::System(SystemActor::Cli)).await {
        Ok(export) => export,
        Err(e) => {
            eprintln!(
                "{} {}",
                "Failed to export task:".red(),
                e.to_string().red()
            );

            return Ok(());
        }
    };

    let export = serde_json::to_value(&export)?;
    let name = export["task"]["name"].as_str().unwrap_or_default();

    write_export("task", name, &export, output, force)
}
