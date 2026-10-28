// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use inquire::Confirm;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    database::query::{col, Select},
    entities::projects::{delete_project, trash_project, TrashProjectOptions},
};
use sqlx::{prelude::FromRow, types::Uuid};

use crate::build_state;

#[derive(FromRow)]
struct ProjectResult {
    project_name: String,
}

pub async fn run(
    config: &Config,
    project: &Uuid,
    permanent: bool,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;
    let project_name = match Select::new("projects", &state)
        .columns(["project_name"])
        .filter(col("project_id").eq(*project))
        .fetch_one::<ProjectResult>()
        .await
    {
        Ok(p) => p.project_name,
        Err(e) => {
            if e.error == "row-not-found" {
                eprintln!(
                    "{} {} {}",
                    "Project with ID".red(),
                    project.to_string().cyan(),
                    "does not exist".red()
                );

                return Ok(());
            }

            eprintln!(
                "{}",
                "An unexpected error occurred while fetching the project data.".red()
            );

            return Ok(());
        }
    };

    if !permanent {
        match trash_project(
            &state,
            project,
            Actor::System(SystemActor::Cli),
            TrashProjectOptions::Trash,
        )
        .await
        {
            Ok(_) => println!(
                "{} {} {}",
                "Moved".green(),
                project_name.cyan(),
                "to the trash".green()
            ),
            Err(e) => eprintln!(
                "{} {}",
                "Failed to trash project:".red(),
                e.to_string().red()
            ),
        }

        return Ok(());
    }

    if !yes {
        println!(
            "\n{}",
            "This deletes the project with its tasks, files and comments. It cannot be undone."
                .yellow()
        );

        if !Confirm::new(&format!("Permanently delete {}?", project_name.cyan()))
            .with_default(false)
            .prompt()?
        {
            return Ok(());
        }
    }

    match delete_project(&state, *project).await {
        Ok(_) => println!(
            "{} {}",
            "Permanently deleted".green(),
            project_name.cyan()
        ),
        Err(e) => eprintln!(
            "{} {}",
            "Failed to delete project:".red(),
            e.to_string().red()
        ),
    }

    Ok(())
}
