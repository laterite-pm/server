// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::utils::error::LateriteError;

/// Each queue is drained by its own worker, so a slow job in one queue
/// (a large image being processed) never delays jobs in another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queue {
    Media,
    Notifications,
    Default,
}

pub const QUEUES: [Queue; 3] = [Queue::Media, Queue::Notifications, Queue::Default];

impl Queue {
    pub fn name(&self) -> &'static str {
        match self {
            Queue::Media => "media",
            Queue::Notifications => "notifications",
            Queue::Default => "default",
        }
    }

    /// The `job_kind` values this queue claims.
    pub fn kinds(&self) -> Vec<&'static str> {
        match self {
            Queue::Media => vec!["process-image", "fetch-provider-picture"],
            Queue::Notifications => vec!["dispatch-notification"],
            Queue::Default => vec!["noop"],
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "kind", content = "payload", rename_all = "kebab-case")]
pub enum Job {
    Noop,
    ProcessImage {
        file_id: Uuid,
        associated_id: Option<Uuid>,
    },
    DispatchNotification {
        user_id: Uuid,
        delivery_id: Uuid,
    },
    FetchProviderPicture {
        user_id: Uuid,
        provider: String,
        url: Option<String>,
    },
}

impl Job {
    pub fn kind(&self) -> &'static str {
        match self {
            Job::Noop => "noop",
            Job::ProcessImage { .. } => "process-image",
            Job::DispatchNotification { .. } => "dispatch-notification",
            Job::FetchProviderPicture { .. } => "fetch-provider-picture",
        }
    }

    pub fn payload(&self) -> Result<Value, LateriteError> {
        let value = serde_json::to_value(self)?;
        Ok(value.get("payload").cloned().unwrap_or(Value::Null))
    }

    pub fn from_kind_and_payload(kind: &str, payload: Value) -> Result<Self, LateriteError> {
        let mut obj = serde_json::Map::new();
        obj.insert("kind".to_string(), Value::String(kind.to_string()));
        if !payload.is_null() {
            obj.insert("payload".to_string(), payload);
        }
        serde_json::from_value(Value::Object(obj)).map_err(LateriteError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_of_each() -> Vec<Job> {
        vec![
            Job::Noop,
            Job::ProcessImage {
                file_id: Uuid::new_v4(),
                associated_id: None,
            },
            Job::ProcessImage {
                file_id: Uuid::new_v4(),
                associated_id: Some(Uuid::new_v4()),
            },
            Job::DispatchNotification {
                user_id: Uuid::new_v4(),
                delivery_id: Uuid::new_v4(),
            },
            Job::FetchProviderPicture {
                user_id: Uuid::new_v4(),
                provider: "google".to_string(),
                url: Some("https://example.test/picture.png".to_string()),
            },
        ]
    }

    #[test]
    fn a_job_reads_back_from_the_kind_and_payload_it_is_stored_as() {
        for job in one_of_each() {
            let stored = Job::from_kind_and_payload(job.kind(), job.payload().unwrap()).unwrap();

            assert_eq!(
                serde_json::to_value(&stored).unwrap(),
                serde_json::to_value(&job).unwrap()
            );
        }
    }

    #[test]
    fn every_kind_of_job_is_claimed_by_exactly_one_queue() {
        for job in one_of_each() {
            let claiming = QUEUES
                .iter()
                .filter(|queue| queue.kinds().contains(&job.kind()))
                .count();

            assert_eq!(claiming, 1, "{}", job.kind());
        }
    }

    #[test]
    fn a_kind_or_a_payload_that_is_not_a_job_does_not_read() {
        let payload = serde_json::json!({ "file_id": Uuid::new_v4() });

        assert!(Job::from_kind_and_payload("unknown", payload).is_err());
        assert!(Job::from_kind_and_payload("process-image", Value::Null).is_err());
        assert!(Job::from_kind_and_payload(
            "process-image",
            serde_json::json!({ "file_id": "not an id" })
        )
        .is_err());
    }
}
