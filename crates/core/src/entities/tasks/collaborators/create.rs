// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::notifications::{Notification, NotificationPayloadColor, NotificationType},
    entities::tasks::{get_task_permission_associated_ids, task_exists},
    entities::users::{ensure_permissions, user_exists},
    utils::error::{Get, LateriteError},
    AppState,
};

pub struct TaskCollaborators {
    task_id: Uuid,
    user_id: Uuid,
    user_ids: Vec<Uuid>,
    activity_log: bool,
    notify: bool,
    comment_id: Option<Uuid>,
    ensure_permission: bool,
}

impl TaskCollaborators {
    pub fn new(task_id: Uuid, user_id: Uuid, user_ids: Vec<Uuid>) -> Self {
        Self {
            task_id,
            user_id,
            user_ids,
            activity_log: false,
            notify: true,
            comment_id: None,
            ensure_permission: false,
        }
    }

    /// Makes `create` refuse a user without `tasks:update` on the task. A
    /// collaborator can read the task, so a request to add one needs this.
    pub fn ensure_permission(mut self) -> Self {
        self.ensure_permission = true;
        self
    }

    pub fn activity_log(mut self) -> Self {
        self.activity_log = true;
        self
    }

    pub fn mentioned_in(mut self, comment_id: Uuid) -> Self {
        self.activity_log = true;
        self.comment_id = Some(comment_id);
        self
    }

    pub fn silent(mut self) -> Self {
        self.notify = false;
        self
    }

    pub async fn create(self, state: &AppState) -> Result<(), LateriteError> {
        if self.ensure_permission {
            task_exists(state, self.task_id).await?;

            let resource_ids = get_task_permission_associated_ids(state, self.task_id).await?;
            ensure_permissions(self.user_id, &resource_ids, &["tasks:update"], state).await?;
        }

        for user_id in &self.user_ids {
            user_exists(state, user_id).await?;
        }

        for user_id in &self.user_ids {
            match Insert::new("task_associations", state)
                .set("task_association_associated_id", *user_id)
                .set("task_association_task_id", self.task_id)
                .set("task_association_type", Some(String::from("user")))
                .execute()
                .await
            {
                Ok(_) => (),
                Err(e) => {
                    // If the user is already associated to the task the error can be suppressed
                    // because there should be only one association per type
                    if e.error() != "duplicate-association" {
                        return Err(e);
                    }
                }
            };
        }

        if self.activity_log {
            let mut log_meta = json!({"user_ids": self.user_ids});

            if let Some(comment_id) = self.comment_id {
                if let Some(obj) = log_meta.as_object_mut() {
                    obj.insert("comment_id".to_string(), json!(comment_id));
                }
            }

            CreateActivityLogData {
                log_entity: ActivityLogEntity::Task,
                log_action: "add-collaborator".to_string(),
                log_entity_id: self.task_id,
                log_associated_id: None,
                log_meta: Some(log_meta),
                log_user_id: Actor::user(self.user_id)?,
            }
            .insert(state)
            .await?;
        }

        let recipients: Vec<Uuid> = self
            .user_ids
            .iter()
            .copied()
            .filter(|id| *id != self.user_id)
            .collect();

        if self.notify && !recipients.is_empty() {
            Notification::new(
                NotificationType::TaskCollaboratorAdd,
                Actor::user(self.user_id)?,
            )
            .recipients(recipients)
            .association(self.task_id)
            .task(self.task_id)
            .icon("user-plus")
            .color(NotificationPayloadColor::Notice)
            .create(state)
            .await?;
        }

        Ok(())
    }
}
