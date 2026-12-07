// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Daily maintenance tasks, run at midnight UTC.

pub mod files;
pub mod projects;
pub mod risk;
pub mod tasks;
mod utils;

use std::sync::Arc;

use chrono::{Days, NaiveTime, Utc};
use tokio::time::sleep;

use crate::AppState;

pub fn spawn(state: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            let now = Utc::now();
            let next_midnight = (now.date_naive() + Days::new(1))
                .and_time(NaiveTime::MIN)
                .and_utc();
            let wait = next_midnight - now;

            log::info!(
                "System runner: next run at {} (in {}h {}m)",
                next_midnight.format("%Y-%m-%d %H:%M UTC"),
                wait.num_hours(),
                wait.num_minutes() % 60
            );

            sleep(wait.to_std().unwrap_or_default()).await;

            if let Err(e) = projects::process_trash(&state).await {
                log::error!("Processing project trash failed: {}", e);
            }

            if let Err(e) = tasks::process_trash(&state).await {
                log::error!("Processing task trash failed: {}", e);
            }

            if let Err(e) = risk::purge(&state).await {
                log::error!("Purging risk data failed: {}", e);
            }

            if state.config.storage.purge_orphaned_blobs {
                if let Err(e) = files::purge(&state).await {
                    log::error!("Purging orphaned blobs failed: {}", e);
                }
            }
        }
    });
}
