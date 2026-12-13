// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{actor::Actor, database::query::Insert, utils::error::LateriteError, AppState};

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "kebab-case")]
pub enum ActivityLogEntity {
    Comment,
    Directory,
    EmailInvitation,
    File,
    PlannerEvent,
    Project,
    Task,
    TaskSection,
    User,
}

impl ActivityLogEntity {
    /// The string stored in `log_entity`. Matches the `kebab-case` serde renaming.
    pub fn as_str(&self) -> &'static str {
        match self {
            ActivityLogEntity::Comment => "comment",
            ActivityLogEntity::Directory => "directory",
            ActivityLogEntity::EmailInvitation => "email-invitation",
            ActivityLogEntity::File => "file",
            ActivityLogEntity::PlannerEvent => "planner-event",
            ActivityLogEntity::Project => "project",
            ActivityLogEntity::Task => "task",
            ActivityLogEntity::TaskSection => "task-section",
            ActivityLogEntity::User => "user",
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateActivityLogData {
    pub log_entity: ActivityLogEntity,
    pub log_action: String,
    pub log_entity_id: Uuid,
    pub log_associated_id: Option<Uuid>,
    pub log_meta: Option<Value>,
    pub log_user_id: Actor,
}

#[derive(FromRow, Debug)]
struct ReturningLog {
    log_id: i64,
}

impl CreateActivityLogData {
    pub async fn insert(&self, state: &AppState) -> Result<i64, LateriteError> {
        self.insert_with(&state.db_pool, state).await
    }

    pub async fn insert_with<'e, E>(
        &self,
        executor: E,
        state: &AppState,
    ) -> Result<i64, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let mut insert = Insert::new("activity_log", state)
            .set("log_entity", self.log_entity.as_str().to_string())
            .set("log_action", self.log_action.clone())
            .set("log_entity_id", self.log_entity_id)
            .set("log_user_id", self.log_user_id.as_uuid());

        if let Some(associated_id) = self.log_associated_id {
            insert = insert.set("log_associated_id", associated_id);
        }

        if let Some(meta) = &self.log_meta {
            insert = insert.set("log_meta", meta.clone());
        }

        let log: ReturningLog = insert.returning("log_id").fetch_one_with(executor).await?;

        Ok(log.log_id)
    }
}
