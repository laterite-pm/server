// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use inquire::{Password, Text};

use laterite_core::auth::{register, RegisterData};
use laterite_core::config::Config;

use crate::build_state;

pub async fn run(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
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

    Ok(())
}
