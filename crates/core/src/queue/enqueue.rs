// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::config::QueueBackend;
use crate::database::query::Insert;
use crate::utils::error::LateriteError;
use crate::AppState;

use super::job::Job;

#[derive(Debug, Default, Clone, Deserialize)]
pub struct EnqueueOptions {
    pub run_at: Option<DateTime<Utc>>,
    pub max_attempts: Option<i32>,
}

#[derive(FromRow, Debug)]
struct ReturningJob {
    job_id: Uuid,
}

pub async fn enqueue(
    state: &AppState,
    job: Job,
    opts: EnqueueOptions,
) -> Result<Option<Uuid>, LateriteError> {
    enqueue_with(state, &state.db_pool, job, opts).await
}

/// Variant of [`enqueue`] that runs on a caller-provided executor so the
/// enqueue can join an outer transaction.
pub async fn enqueue_with<'e, E>(
    state: &AppState,
    executor: E,
    job: Job,
    opts: EnqueueOptions,
) -> Result<Option<Uuid>, LateriteError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    match state.config.queue.backend {
        QueueBackend::Postgres => {
            let kind = job.kind().to_string();
            let payload = job.payload()?;
            let max_attempts = opts.max_attempts.unwrap_or(state.config.queue.max_attempts);

            let mut insert = Insert::new("jobs", state)
                .set("job_kind", kind)
                .set("job_payload", payload)
                .set("job_max_attempts", max_attempts);

            if let Some(run_at) = opts.run_at {
                insert = insert.set("job_scheduled_for", run_at);
            }

            let row = insert
                .returning("job_id")
                .fetch_one_with::<_, ReturningJob>(executor)
                .await?;

            Ok(Some(row.job_id))
        }
        QueueBackend::Redis => {
            log::warn!(
                "Queue backend is set to redis but is not implemented; dropping job '{}'",
                job.kind()
            );
            Ok(None)
        }
    }
}
