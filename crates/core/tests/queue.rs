// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The workers are the ones `spawn` starts, polling every 10 ms. A test
//! waits for what it expects of a job, and where it expects nothing to
//! happen it gives the workers time for some thirty polls first.

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use laterite_core::{
    config::{Config, QueueBackend},
    database::{
        query::{col, Insert, Select, Update},
        token::init_auth_keys,
    },
    queue::{enqueue, enqueue_with, spawn, EnqueueOptions, Job},
    AppState,
};
use laterite_testing::TestApp;
use serde_json::{json, Value};
use uuid::Uuid;

const POLL_MS: u64 = 10;

/// The app's state with a change to its configuration.
async fn state_with(app: &TestApp, change: fn(&mut Config)) -> AppState {
    let mut config = app.state.config.clone();
    change(&mut config);

    AppState {
        auth_keys: init_auth_keys(&config.auth.key_file).await.unwrap(),
        db_pool: app.state.db_pool.clone(),
        config,
        notification_events: app.state.notification_events.clone(),
        mailer: None,
        storage: app.state.storage.clone(),
    }
}

async fn start_workers(app: &TestApp) {
    let state = state_with(app, |config| config.queue.poll_interval_ms = POLL_MS).await;

    spawn(Arc::new(state));
}

/// Time for the workers to have picked up anything they were going to.
async fn give_the_workers_time() {
    tokio::time::sleep(Duration::from_millis(POLL_MS * 30)).await;
}

#[derive(sqlx::FromRow, Debug)]
struct Stored {
    job_status: String,
    job_attempts: i32,
    job_max_attempts: i32,
    job_scheduled_for: DateTime<Utc>,
    job_started_at: Option<DateTime<Utc>>,
    job_completed_at: Option<DateTime<Utc>>,
    job_last_error: Option<String>,
}

async fn stored(app: &TestApp, job_id: Uuid) -> Stored {
    Select::new("jobs", &app.state)
        .columns([
            "job_status",
            "job_attempts",
            "job_max_attempts",
            "job_scheduled_for",
            "job_started_at",
            "job_completed_at",
            "job_last_error",
        ])
        .filter(col("job_id").eq(job_id))
        .fetch_one::<Stored>()
        .await
        .unwrap()
}

/// Waits until the job has that status after that many attempts.
async fn reaches(app: &TestApp, job_id: Uuid, status: &str, attempts: i32) -> Stored {
    for _ in 0..500 {
        let job = stored(app, job_id).await;
        if job.job_status == status && job.job_attempts == attempts {
            return job;
        }

        tokio::time::sleep(Duration::from_millis(POLL_MS)).await;
    }

    panic!(
        "the job is not {status} after {attempts} attempts: {:?}",
        stored(app, job_id).await
    );
}

async fn job_count(app: &TestApp) -> usize {
    Select::new("jobs", &app.state)
        .column("job_id")
        .limit(1000)
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .len()
}

async fn noop(app: &TestApp, run_at: Option<DateTime<Utc>>) -> Uuid {
    let options = EnqueueOptions {
        run_at,
        max_attempts: None,
    };

    enqueue(&app.state, Job::Noop, options)
        .await
        .unwrap()
        .expect("a job row")
}

/// A job that fails every time: there is no such delivery to dispatch.
async fn failing(app: &TestApp, max_attempts: i32) -> Uuid {
    let job = Job::DispatchNotification {
        user_id: Uuid::new_v4(),
        delivery_id: Uuid::new_v4(),
    };
    let options = EnqueueOptions {
        run_at: None,
        max_attempts: Some(max_attempts),
    };

    enqueue(&app.state, job, options)
        .await
        .unwrap()
        .expect("a job row")
}

/// A job row as it is given, not as `enqueue` would write it.
async fn row(app: &TestApp, kind: &str, payload: Value, status: &str) -> Uuid {
    Insert::new("jobs", &app.state)
        .set("job_kind", kind.to_string())
        .set("job_payload", payload)
        .set("job_status", status.to_string())
        .returning("job_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a job row")
        .0
}

async fn due_now(app: &TestApp, job_id: Uuid) {
    Update::new("jobs", &app.state)
        .set("job_scheduled_for", Utc::now() - chrono::Duration::seconds(1))
        .filter(col("job_id").eq(job_id))
        .execute()
        .await
        .unwrap();
}

/// How long from now the job is scheduled for, in seconds.
fn seconds_until(job: &Stored) -> i64 {
    (job.job_scheduled_for - Utc::now()).num_seconds()
}

#[tokio::test]
async fn an_enqueued_job_is_run_once_and_marked_completed() {
    let app = TestApp::new().await;
    let job_id = noop(&app, None).await;

    let waiting = stored(&app, job_id).await;
    assert_eq!((waiting.job_status.as_str(), waiting.job_attempts), ("pending", 0));
    assert_eq!(waiting.job_max_attempts, app.state.config.queue.max_attempts);
    assert!(waiting.job_started_at.is_none());

    start_workers(&app).await;
    let done = reaches(&app, job_id, "completed", 1).await;

    assert!(done.job_started_at.is_some());
    assert!(done.job_completed_at >= done.job_started_at);
    assert_eq!(done.job_last_error, None);

    give_the_workers_time().await;
    assert_eq!(stored(&app, job_id).await.job_attempts, 1);
}

#[tokio::test]
async fn a_job_scheduled_for_later_waits_until_then() {
    let app = TestApp::new().await;
    let job_id = noop(&app, Some(Utc::now() + chrono::Duration::hours(1))).await;
    start_workers(&app).await;

    give_the_workers_time().await;
    let waiting = stored(&app, job_id).await;
    assert_eq!((waiting.job_status.as_str(), waiting.job_attempts), ("pending", 0));

    due_now(&app, job_id).await;
    reaches(&app, job_id, "completed", 1).await;
}

#[tokio::test]
async fn jobs_are_run_in_the_order_they_are_scheduled_for() {
    let app = TestApp::new().await;
    let ago = |minutes: i64| Some(Utc::now() - chrono::Duration::minutes(minutes));
    let second = noop(&app, ago(2)).await;
    let third = noop(&app, ago(1)).await;
    let first = noop(&app, ago(3)).await;
    start_workers(&app).await;

    let mut started = Vec::new();
    for job_id in [first, second, third] {
        started.push(reaches(&app, job_id, "completed", 1).await.job_started_at);
    }

    assert!(started[0] < started[1], "{started:?}");
    assert!(started[1] < started[2], "{started:?}");
}

#[tokio::test]
async fn two_sets_of_workers_run_every_job_once() {
    let app = TestApp::new().await;
    let mut job_ids = Vec::new();
    for _ in 0..40 {
        job_ids.push(noop(&app, None).await);
    }

    start_workers(&app).await;
    start_workers(&app).await;

    for job_id in &job_ids {
        reaches(&app, *job_id, "completed", 1).await;
    }
    give_the_workers_time().await;
    for job_id in job_ids {
        assert_eq!(stored(&app, job_id).await.job_attempts, 1);
    }
}

#[tokio::test]
async fn a_failing_job_is_retried_after_a_wait_that_doubles_and_then_fails_for_good() {
    let app = TestApp::new().await;
    let job_id = failing(&app, 3).await;
    start_workers(&app).await;

    let once = reaches(&app, job_id, "pending", 1).await;
    assert!((1..=2).contains(&seconds_until(&once)), "{once:?}");
    assert!(once.job_last_error.is_some_and(|error| error.starts_with("row-not-found: ")));
    assert!(once.job_completed_at.is_none());

    due_now(&app, job_id).await;
    let twice = reaches(&app, job_id, "pending", 2).await;
    assert!((3..=4).contains(&seconds_until(&twice)), "{twice:?}");

    due_now(&app, job_id).await;
    let failed = reaches(&app, job_id, "failed", 3).await;
    assert!(failed.job_completed_at.is_some());
    assert!(failed.job_last_error.is_some());

    due_now(&app, job_id).await;
    give_the_workers_time().await;
    let left = stored(&app, job_id).await;
    assert_eq!((left.job_status.as_str(), left.job_attempts), ("failed", 3));
}

#[tokio::test]
async fn the_wait_before_a_retry_is_ten_minutes_at_most() {
    let app = TestApp::new().await;
    let job_id = failing(&app, 20).await;
    Update::new("jobs", &app.state)
        .set("job_attempts", 11)
        .filter(col("job_id").eq(job_id))
        .execute()
        .await
        .unwrap();
    start_workers(&app).await;

    let waiting = reaches(&app, job_id, "pending", 12).await;

    assert!((598..=600).contains(&seconds_until(&waiting)), "{waiting:?}");
}

#[tokio::test]
async fn a_job_gets_the_attempts_it_is_enqueued_with() {
    let app = TestApp::new().await;
    let job_id = failing(&app, 1).await;
    assert_eq!(stored(&app, job_id).await.job_max_attempts, 1);
    start_workers(&app).await;

    reaches(&app, job_id, "failed", 1).await;
}

#[tokio::test]
async fn a_failing_job_does_not_hold_up_the_ones_behind_it() {
    let app = TestApp::new().await;
    let failing = failing(&app, 3).await;
    let behind = Job::DispatchNotification {
        user_id: Uuid::new_v4(),
        delivery_id: Uuid::new_v4(),
    };
    let behind = enqueue(&app.state, behind, EnqueueOptions::default())
        .await
        .unwrap()
        .unwrap();
    start_workers(&app).await;

    reaches(&app, failing, "pending", 1).await;
    reaches(&app, behind, "pending", 1).await;
}

#[tokio::test]
async fn a_job_enqueued_in_a_transaction_is_only_there_once_that_commits() {
    let app = TestApp::new().await;
    start_workers(&app).await;

    let mut tx = app.state.db_pool.begin().await.unwrap();
    enqueue_with(&app.state, &mut *tx, Job::Noop, EnqueueOptions::default())
        .await
        .unwrap();
    give_the_workers_time().await;
    tx.rollback().await.unwrap();
    assert_eq!(job_count(&app).await, 0);

    let mut tx = app.state.db_pool.begin().await.unwrap();
    let job_id = enqueue_with(&app.state, &mut *tx, Job::Noop, EnqueueOptions::default())
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    reaches(&app, job_id, "completed", 1).await;
}

#[tokio::test]
async fn a_job_of_a_kind_no_queue_takes_stays_pending() {
    let app = TestApp::new().await;
    let job_id = row(&app, "mystery", json!({}), "pending").await;
    start_workers(&app).await;

    give_the_workers_time().await;

    let left = stored(&app, job_id).await;
    assert_eq!((left.job_status.as_str(), left.job_attempts), ("pending", 0));
}

#[tokio::test]
async fn the_redis_backend_keeps_no_job_and_runs_none() {
    let app = TestApp::new().await;
    let pending = noop(&app, None).await;
    let redis = state_with(&app, |config| {
        config.queue.backend = QueueBackend::Redis;
        config.queue.poll_interval_ms = POLL_MS;
    })
    .await;

    let enqueued = enqueue(&redis, Job::Noop, EnqueueOptions::default()).await;
    assert_eq!(enqueued.unwrap(), None);
    assert_eq!(job_count(&app).await, 1);

    spawn(Arc::new(redis));
    give_the_workers_time().await;
    assert_eq!(stored(&app, pending).await.job_status, "pending");
}

#[tokio::test]
async fn a_job_with_a_payload_that_does_not_read_is_failed_without_being_run() {
    let app = TestApp::new().await;
    let job_id = row(&app, "process-image", json!({ "file_id": "not an id" }), "pending").await;
    let behind = noop(&app, None).await;
    start_workers(&app).await;

    let failed = reaches(&app, job_id, "failed", 0).await;
    assert!(failed.job_last_error.is_some());
    assert!(failed.job_completed_at.is_some());
    assert!(failed.job_started_at.is_none());

    reaches(&app, behind, "completed", 1).await;
    give_the_workers_time().await;
    let left = stored(&app, job_id).await;
    assert_eq!((left.job_status.as_str(), left.job_attempts), ("failed", 0));
}

/// The download waits for an answer that never comes: the listener takes the
/// connection and says nothing.
#[tokio::test]
async fn a_job_that_runs_past_the_timeout_is_stopped_and_counts_as_a_failed_attempt() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    Insert::new("user_providers", &app.state)
        .set("user_provider_user_id", user_id)
        .set("user_provider_name", "google".to_string())
        .set("user_provider_subject", "subject".to_string())
        .execute()
        .await
        .unwrap();
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let job = Job::FetchProviderPicture {
        user_id,
        provider: "google".to_string(),
        url: Some(format!("http://{}/picture", silent.local_addr().unwrap())),
    };
    let options = EnqueueOptions {
        run_at: None,
        max_attempts: Some(2),
    };
    let job_id = enqueue(&app.state, job, options).await.unwrap().unwrap();
    let state = state_with(&app, |config| {
        config.queue.poll_interval_ms = POLL_MS;
        config.queue.job_timeout_secs = 1;
    })
    .await;
    spawn(Arc::new(state));

    let stopped = reaches(&app, job_id, "pending", 1).await;
    assert!(stopped.job_last_error.is_some_and(|error| error.starts_with("job-timeout: ")));

    due_now(&app, job_id).await;
    let failed = reaches(&app, job_id, "failed", 2).await;
    assert!(failed.job_last_error.is_some_and(|error| error.starts_with("job-timeout: ")));
}

/// A job as its worker leaves it when that stops halfway, on a restart of the
/// server for one: running, since that long ago, on that attempt.
async fn left_running(app: &TestApp, kind: &str, minutes_ago: i64, attempt: i32) -> Uuid {
    let job_id = row(app, kind, Value::Null, "running").await;

    Update::new("jobs", &app.state)
        .set("job_started_at", Utc::now() - chrono::Duration::minutes(minutes_ago))
        .set("job_attempts", attempt)
        .filter(col("job_id").eq(job_id))
        .execute()
        .await
        .unwrap();

    job_id
}

#[tokio::test]
async fn a_job_left_running_by_a_worker_that_stopped_is_run_again() {
    let app = TestApp::new().await;
    // The job timeout is 10 minutes, and a job is abandoned 5 minutes after it.
    let abandoned = left_running(&app, "noop", 16, 1).await;
    let still_running = left_running(&app, "noop", 14, 1).await;
    start_workers(&app).await;

    let done = reaches(&app, abandoned, "completed", 2).await;
    assert_eq!(done.job_last_error, None);

    give_the_workers_time().await;
    let left = stored(&app, still_running).await;
    assert_eq!((left.job_status.as_str(), left.job_attempts), ("running", 1));
}

#[tokio::test]
async fn a_job_left_running_on_its_last_attempt_is_failed() {
    let app = TestApp::new().await;
    let max_attempts = app.state.config.queue.max_attempts;
    let job_id = left_running(&app, "noop", 16, max_attempts).await;
    start_workers(&app).await;

    let failed = reaches(&app, job_id, "failed", max_attempts).await;

    assert!(failed.job_last_error.is_some_and(|error| error.starts_with("abandoned: ")));
    assert!(failed.job_completed_at.is_some());
    give_the_workers_time().await;
    assert_eq!(stored(&app, job_id).await.job_status, "failed");
}

#[tokio::test]
async fn a_job_left_running_is_only_released_by_the_queue_of_its_kind() {
    let app = TestApp::new().await;
    let job_id = left_running(&app, "mystery", 16, 1).await;
    start_workers(&app).await;

    give_the_workers_time().await;

    let left = stored(&app, job_id).await;
    assert_eq!((left.job_status.as_str(), left.job_attempts), ("running", 1));
}
