// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod project;
mod task;

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use clap::Subcommand;
use colored::Colorize;
use serde_json::Value;
use sqlx::types::chrono::Local;

use laterite_core::config::Config;
use sqlx::types::Uuid;

#[derive(Subcommand, Debug)]
pub enum ExportCommand {
    /// Export a project with its tasks to a JSON file
    Project {
        /// Project ID to export
        project: Uuid,

        /// File to write the export to, or `-` for stdout. Defaults to a dated
        /// file named after the project in the current directory
        #[arg(long, value_name = "file")]
        output: Option<PathBuf>,

        /// Overwrite the output file when it already exists
        #[arg(long)]
        force: bool,
    },

    /// Export a task with its subtasks to a JSON file
    Task {
        /// Task ID to export
        task: Uuid,

        /// ID of the project or parent task the task is exported from
        #[arg(long)]
        associated: Uuid,

        /// File to write the export to, or `-` for stdout. Defaults to a dated
        /// file named after the task in the current directory
        #[arg(long, value_name = "file")]
        output: Option<PathBuf>,

        /// Overwrite the output file when it already exists
        #[arg(long)]
        force: bool,
    },
}

pub async fn run(
    command: ExportCommand,
    config: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ExportCommand::Project {
            project,
            output,
            force,
        } => project::run(config, project, output, force).await,
        ExportCommand::Task {
            task,
            associated,
            output,
            force,
        } => task::run(config, task, associated, output, force).await,
    }
}

/// Writes the export to `output`, or without one to `<kind>-<name>-<date>.json`
/// in the current directory. An existing file is only replaced with `force`.
fn write_export(
    kind: &str,
    name: &str,
    export: &Value,
    output: Option<PathBuf>,
    force: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let json = serde_json::to_string_pretty(export)?;

    if output.as_deref() == Some(Path::new("-")) {
        println!("{json}");

        return Ok(());
    }

    let path = output.unwrap_or_else(|| {
        let slug = name
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let date = Local::now().format("%Y-%m-%d");

        PathBuf::from(match slug.is_empty() {
            true => format!("{kind}-{date}.json"),
            false => format!("{kind}-{slug}-{date}.json"),
        })
    });

    // `create_new` fails on an existing file without a separate check to race against.
    let file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .create(force)
        .create_new(!force)
        .open(&path);

    let mut file = match file {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            eprintln!(
                "{} {}",
                path.display().to_string().cyan(),
                "already exists, pass --force to overwrite it".red()
            );

            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };

    file.write_all(json.as_bytes())?;

    println!(
        "{} {} {} {}",
        format!("Exported {kind}").green(),
        name.cyan(),
        "to".green(),
        path.display()
    );

    Ok(())
}
