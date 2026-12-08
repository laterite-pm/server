// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use inquire::{Confirm, Password, Text};

use laterite_core::actor::{Actor, SystemActor};
use laterite_core::auth::{register, RegisterData};
use laterite_core::config::Config;
use laterite_core::entities::users::{grant_permissions, UserPermission};
use laterite_core::permissions::ALL_PERMISSIONS;

use crate::build_state;

pub async fn run(
    config: &Config,
    superadmin: bool,
    yes: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if superadmin && !yes {
        println!(
            "\n{}",
            "Granting all permissions to a user effectively makes them super admin.".yellow()
        );

        if !Confirm::new(&format!(
            "Register a user with {}?",
            "all permissions".yellow()
        ))
        .with_default(false)
        .prompt()?
        {
            return Ok(());
        }
    }

    let state = build_state(config).await?;

    let email = Text::new("Email:").prompt()?;
    let password = Password::new("Password:").prompt()?;
    let first_name = Text::new("First name:").prompt()?;
    let last_name = Text::new("Last name:").prompt()?;

    let user_id = register(
        &state,
        &RegisterData {
            email,
            password,
            first_name,
            last_name,
        },
    )
    .await?;

    println!("\n\x1b[32mregistered user: {user_id}\x1b[0m");

    if superadmin {
        let permissions: Vec<UserPermission> = ALL_PERMISSIONS
            .iter()
            .map(|p| UserPermission {
                permission: p.clone(),
            })
            .collect();

        match grant_permissions(
            &state,
            &user_id,
            &permissions,
            Actor::System(SystemActor::Cli),
            None,
        )
        .await
        {
            Ok(_) => println!("{}", "Granted all permissions".green()),
            Err(e) => eprintln!(
                "{} {}",
                "The user was registered, but granting permissions failed:".red(),
                e.to_string().red()
            ),
        }
    }

    Ok(())
}
