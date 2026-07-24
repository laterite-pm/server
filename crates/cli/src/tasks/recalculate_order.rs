// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use laterite_core::{config::Config, entities::tasks::recalculate_task_order_keys};

use crate::build_state;

pub async fn run(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;

    let result = recalculate_task_order_keys(&state).await?;

    println!(
        "{} {} {} {} {}",
        "Scanned".green(),
        result.scanned.to_string().cyan(),
        "task association(s), updated".green(),
        result.updated.to_string().cyan(),
        "order key(s)".green(),
    );

    Ok(())
}
