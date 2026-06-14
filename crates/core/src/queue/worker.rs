// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use sqlx::Row;
use tokio::time::sleep;
use uuid::Uuid;

use crate::config::QueueBackend;
use crate::database::query::{col, Update};
use crate::utils::error::LateriteError;
use crate::AppState;

use super::handle::handle_job;
use super::job::{Job, Queue, QUEUES};

fn interval(state: &AppState) -> Duration {
    Duration::from_millis(state.config.queue.poll_interval_ms)
}

pub fn spawn(state: Arc<AppState>) {
    match state.config.queue.backend {
        QueueBackend::Postgres => {
            for (index, queue) in QUEUES.iter().enumerate() {
                let state = state.clone();

                tokio::spawn(async move {
                    log::info!("Starting Postgres queue worker ({})", queue.name());

                    // Stagger the workers so they don't all poll on the same tick.
                    sleep(interval(&state) * index as u32).await;

                    run_loop(state, *queue).await;
                });
            }
        }
        QueueBackend::Redis => {
            log::warn!("Queue backend is set to redis but is not implemented; workers not started");
        }
    }
}

async fn run_loop(state: Arc<AppState>, queue: Queue) {
    let interval = interval(&state);

    loop {
        match claim_next(&state, queue).await {
            Ok(Some(claimed)) => {
                let result = handle_job(&state, claimed.job.clone()).await;
                if let Err(e) = finalize(&state, &claimed, result, queue).await {
                    log::error!("Failed to finalize job {}: {}", claimed.job_id, e);
                }
            }
            Ok(None) => {
                sleep(interval).await;
            }
            Err(e) => {
                log::error!("Queue worker poll error ({}): {}", queue.name(), e);
                sleep(interval).await;
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ClaimedJob {
    job_id: Uuid,
    job: Job,
    attempts: i32,
    max_attempts: i32,
}

async fn claim_next(state: &AppState, queue: Queue) -> Result<Option<ClaimedJob>, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let table = format!("{}_jobs", prefix);

    let mut tx = state.db_pool.begin().await?;

    let sql = format!(
        "SELECT job_id, job_kind, job_payload, job_attempts, job_max_attempts \
         FROM {table} \
         WHERE job_status = 'pending' AND job_scheduled_for <= NOW() AND job_kind = ANY($1) \
         ORDER BY job_scheduled_for \
         LIMIT 1 \
         FOR UPDATE SKIP LOCKED"
    );

    let kinds: Vec<String> = queue.kinds().iter().map(|k| k.to_string()).collect();

    let row = sqlx::query(&sql)
        .bind(&kinds)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(row) = row else {
        tx.commit().await?;
        return Ok(None);
    };

    let job_id: Uuid = row.try_get("job_id")?;
    let kind: String = row.try_get("job_kind")?;
    let payload: Value = row.try_get("job_payload")?;
    let attempts: i32 = row.try_get("job_attempts")?;
    let max_attempts: i32 = row.try_get("job_max_attempts")?;

    Update::new("jobs", state)
        .set("job_status", "running".to_string())
        .set("job_started_at", Utc::now())
        .set_raw("job_attempts", "job_attempts + 1")
        .filter(col("job_id").eq(job_id))
        .execute_with(&mut *tx)
        .await?;

    tx.commit().await?;

    let job = Job::from_kind_and_payload(&kind, payload)?;
    Ok(Some(ClaimedJob {
        job_id,
        job,
        attempts: attempts + 1,
        max_attempts,
    }))
}

async fn finalize(
    state: &AppState,
    claimed: &ClaimedJob,
    result: Result<(), LateriteError>,
    queue: Queue,
) -> Result<(), LateriteError> {
    match result {
        Ok(()) => {
            Update::new("jobs", state)
                .set("job_status", "completed".to_string())
                .set("job_completed_at", Utc::now())
                .set_null::<String>("job_last_error")
                .filter(col("job_id").eq(claimed.job_id))
                .execute()
                .await?;
            Ok(())
        }
        Err(err) => {
            let message = format!("{}: {}", err.error, err.message);
            log::error!(
                "Job {} ({} queue) failed: {}",
                claimed.job_id,
                queue.name(),
                message
            );

            if claimed.attempts >= claimed.max_attempts {
                Update::new("jobs", state)
                    .set("job_status", "failed".to_string())
                    .set("job_completed_at", Utc::now())
                    .set("job_last_error", message)
                    .filter(col("job_id").eq(claimed.job_id))
                    .execute()
                    .await?;
            } else {
                let backoff_secs = 2_i64.saturating_pow(claimed.attempts as u32).min(600);
                let next_run = Utc::now() + chrono::Duration::seconds(backoff_secs);
                Update::new("jobs", state)
                    .set("job_status", "pending".to_string())
                    .set("job_scheduled_for", next_run)
                    .set("job_last_error", message)
                    .filter(col("job_id").eq(claimed.job_id))
                    .execute()
                    .await?;
            }
            Ok(())
        }
    }
}
