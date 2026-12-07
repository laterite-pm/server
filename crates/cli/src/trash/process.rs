// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use clap::ValueEnum;
use colored::Colorize;
use inquire::Confirm;
use laterite_core::{
    config::Config,
    entities::resources::DeleteSummary,
    runner::{projects, tasks},
};

use super::TrashEntity;
use crate::build_state;

pub async fn run(
    config: &Config,
    entities: Vec<TrashEntity>,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let entities = if entities.is_empty() {
        TrashEntity::value_variants().to_vec()
    } else {
        entities
    };

    if !yes {
        println!(
            "\n{}",
            "This permanently deletes trashed items past their retention period. It cannot be undone."
                .yellow()
        );

        if !Confirm::new(&format!(
            "Process trash for {}?",
            entities
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
                .cyan()
        ))
        .with_default(false)
        .prompt()?
        {
            return Ok(());
        }
    }

    let state = build_state(config).await?;

    let mut summary = DeleteSummary::default();

    for entity in entities {
        summary += match entity {
            TrashEntity::Projects => projects::process_trash(&state).await?,
            TrashEntity::Tasks => tasks::process_trash(&state).await?,
        };
    }

    let counts = [
        (summary.projects, "project", "projects"),
        (summary.tasks, "task", "tasks"),
        (summary.files, "file", "files"),
        (summary.comments, "comment", "comments"),
        (summary.sections, "section", "sections"),
        (summary.directories, "directory", "directories"),
        (summary.events, "planner event", "planner events"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, singular, plural)| {
        let label = if count == 1 { singular } else { plural };
        format!("{} {}", count.to_string().cyan(), label.green())
    })
    .collect::<Vec<_>>();

    if counts.is_empty() {
        println!("{}", "Nothing to delete".green());
    } else {
        println!("{} {}", "Deleted".green(), counts.join(", "));
    }

    Ok(())
}
