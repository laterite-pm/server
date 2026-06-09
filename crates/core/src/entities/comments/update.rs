// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        entities::comments::Comment,
        database::query::{col, Select, Update},
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize, Debug, Clone)]
pub struct UpdateCommentData {
    pub comment_body: Option<Value>,
    pub comment_trashed: Option<DateTime<Utc>>,
}

pub async fn update_comment(
    state: &AppState,
    comment_id: &Uuid,
    user_id: &Uuid,
    data: &UpdateCommentData,
) -> Result<(), LateriteError> {
    if data.comment_body.is_none() && data.comment_trashed.is_none() {
        return Err(LateriteError {
            message: "The request was made without any data to update".to_string(),
            error: "no-data-to-update".to_string(),
            ..Default::default()
        });
    }

    let exists = Select::new("comments", state)
        .filter(col("comment_id").eq(*comment_id))
        .filter(col("comment_user_id").eq(*user_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Comment with ID '{}' does not exist", comment_id),
            error: "comment-not-found".to_string(),
            ..Default::default()
        });
    }

    let mut columns = Vec::new();

    if data.comment_body.is_some() {
        columns.push("comment_body".to_string());
        columns.push("comment_edited".to_string());
    }

    if data.comment_trashed.is_some() {
        columns.push("comment_trashed".to_string());
    }

    let old_values = Select::new("comments", state)
        .columns(columns)
        .filter(col("comment_id").eq(*comment_id))
        .fetch_one::<Comment>()
        .await?;

    let old_values_json = serde_json::to_value(&old_values).unwrap_or(serde_json::Value::Null);
    let mut changes = serde_json::Map::new();
    let mut update = Update::new("comments", state)
        .filter(col("comment_id").eq(*comment_id))
        .filter(col("comment_user_id").eq(*user_id));

    if let Some(comment_body) = data.comment_body.clone() {
        let edited = Utc::now();

        changes.insert(
            "comment_body".to_string(),
            json!({
                "from": old_values_json.get("comment_body").cloned().unwrap_or(serde_json::Value::Null),
                "to": comment_body
            }),
        );
        changes.insert(
            "comment_edited".to_string(),
            json!({
                "from": old_values_json.get("comment_edited").cloned().unwrap_or(serde_json::Value::Null),
                "to": edited
            }),
        );

        update = update
            .set("comment_body", comment_body)
            .set("comment_edited", edited);
    }

    if let Some(comment_trashed) = data.comment_trashed {
        changes.insert(
            "comment_trashed".to_string(),
            json!({
                "from": old_values_json.get("comment_trashed").cloned().unwrap_or(serde_json::Value::Null),
                "to": comment_trashed
            }),
        );

        update = update.set("comment_trashed", comment_trashed);
    }

    update.execute().await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::Comment,
            log_action: "update".to_string(),
            log_entity_id: *comment_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}
