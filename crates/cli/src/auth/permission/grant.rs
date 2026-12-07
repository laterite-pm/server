// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use inquire::Confirm;
use laterite_core::{
    actor::Actor,
    config::Config,
    database::query::{col, Select},
    permissions::ALL_PERMISSIONS,
    entities::users::{grant_permissions, UserPermission},
    utils::Get,
};
use sqlx::{prelude::FromRow, types::Uuid};

use crate::build_state;

#[derive(FromRow)]
struct UserResult {
    first_name: String,
    last_name: String,
}

pub async fn run(
    config: &Config,
    user: &Uuid,
    mut permissions: &[String],
    all: bool,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;
    let user_display_name = match Select::new("users", &state)
        .columns(["first_name", "last_name"])
        .filter(col("user_id").eq(*user))
        .fetch_one::<UserResult>()
        .await
    {
        Ok(u) => format!("{} {}", u.first_name, u.last_name),
        Err(e) => {
            if e.error() == "row-not-found" {
                eprintln!(
                    "{} {} {}",
                    "User with ID".red(),
                    user.to_string().cyan(),
                    "does not exist".red()
                );

                return Ok(());
            }

            eprintln!(
                "{}",
                "An unexpected error occurred while fetching the user data.".red()
            );

            return Ok(());
        }
    };

    if all {
        if !yes {
            println!(
                "\n{}",
                "Granting all permissions to a user effectively makes them super admin.".yellow()
            );

            if !Confirm::new(&format!(
                "Grant {} to {}?",
                "all permissions".yellow(),
                user_display_name.cyan()
            ))
            .with_default(false)
            .prompt()?
            {
                return Ok(());
            }
        }

        permissions = &ALL_PERMISSIONS;
    } else {
        let nonexisting_permissions: Vec<String> = permissions
            .iter()
            .filter(|p| !ALL_PERMISSIONS.contains(p))
            .cloned()
            .collect();

        if !nonexisting_permissions.is_empty() {
            if nonexisting_permissions.len() > 1 {
                println!(
                    "{} {} {}",
                    "Permissions".red(),
                    nonexisting_permissions.join(", ").yellow(),
                    "are not valid.".red()
                );

                return Ok(());
            }

            println!(
                "{} {} {}",
                "Permission".red(),
                nonexisting_permissions[0].yellow(),
                "is not valid.".red()
            );

            return Ok(());
        }
    }

    let structured_permissions: Vec<UserPermission> = permissions
        .iter()
        .map(|p| UserPermission {
            permission: p.clone(),
        })
        .collect();

    match grant_permissions(
        &state,
        user,
        &structured_permissions,
        Actor::System(laterite_core::actor::SystemActor::Cli),
        None,
    )
    .await
    {
        Ok(_) => {
            println!(
                "{} {}",
                "Successfully granted permissions to".green(),
                user_display_name.cyan()
            );

            Ok(())
        }
        Err(e) => {
            eprintln!(
                "{} {}",
                "Failed to grant permissions:".red(),
                e.to_string().red()
            );

            Ok(())
        }
    }
}
