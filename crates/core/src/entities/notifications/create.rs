// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Insert, Select},
    queue::{enqueue_with, EnqueueOptions, Job},
    utils::error::LateriteError,
    AppState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationPayloadColor {
    Primary,
    Danger,
    Success,
    Warning,
    Info,
    Notice,
}

macro_rules! notification_types {
    ($($variant:ident => $value:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type)]
        #[sqlx(type_name = "varchar")]
        pub enum NotificationType {
            $(
                #[sqlx(rename = $value)]
                #[serde(rename = $value)]
                $variant,
            )+
        }

        impl NotificationType {
            pub const ALL: &'static [Self] = &[
                $(Self::$variant),+
            ];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }
        }
    };
}

notification_types! {
    TaskComment => "task.comment",
    TaskCommentMention => "task.comment_mention",
    TaskCollaboratorAdd => "task.collaborator_add",
    TaskAssigneeSet => "task.assignee_set",
    TaskStatusUpdate => "task.status_update",
    TaskPriorityUpdate => "task.priority_update",
    ProjectInvite => "project.invite",
}

impl NotificationType {
    /// Splits the notification key into the scope and unqualified type stored in preferences.
    pub fn split_scope(self) -> (&'static str, &'static str) {
        self.as_str()
            .split_once('.')
            .expect("notification types must contain a scope")
    }
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct NotificationPayload {
    pub message: Option<String>,
    pub icon: Option<String>,
    pub color: Option<NotificationPayloadColor>,
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Copy)]
enum NotificationScope {
    Task(Uuid),
    Project(Uuid),
}

/// Builds a notification and, with `create`, stores it and queues a delivery per recipient.
#[derive(Debug, Clone)]
pub struct Notification {
    actor: Actor,
    association_type: NotificationType,
    association_id: Option<Uuid>,
    scope: Option<NotificationScope>,
    recipients: Vec<Uuid>,
    payload: NotificationPayload,
}

impl Notification {
    pub fn new(association_type: NotificationType, actor: Actor) -> Self {
        Self {
            actor,
            association_type,
            association_id: None,
            scope: None,
            recipients: Vec::new(),
            payload: NotificationPayload::default(),
        }
    }

    pub fn recipients(mut self, recipients: impl IntoIterator<Item = Uuid>) -> Self {
        self.recipients.extend(recipients);
        self
    }

    /// The entity this notification is about, e.g. the comment or task id.
    pub fn association(mut self, id: Uuid) -> Self {
        self.association_id = Some(id);
        self
    }

    /// The task this notification belongs to. Nothing is created while every
    /// project of the task is archived; a task outside any project always notifies.
    pub fn task(mut self, task_id: Uuid) -> Self {
        self.scope = Some(NotificationScope::Task(task_id));
        self
    }

    /// The project this notification belongs to. Nothing is created while it is archived.
    pub fn project(mut self, project_id: Uuid) -> Self {
        self.scope = Some(NotificationScope::Project(project_id));
        self
    }

    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.payload.message = Some(message.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.payload.icon = Some(icon.into());
        self
    }

    pub fn color(mut self, color: NotificationPayloadColor) -> Self {
        self.payload.color = Some(color);
        self
    }

    pub fn meta(mut self, meta: Value) -> Self {
        self.payload.meta = Some(meta);
        self
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct NotificationDelivery {
    pub delivery_notification_id: Uuid,
    pub delivery_user_id: Uuid,
    pub delivery_read_at: Option<DateTime<Utc>>,
}

#[derive(FromRow, Debug)]
struct ReturningNotification {
    notification_id: Uuid,
}

#[derive(FromRow, Debug)]
struct ReturningDelivery {
    delivery_id: Uuid,
}

impl Notification {
    async fn in_archived_projects(&self, state: &AppState) -> Result<bool, LateriteError> {
        let project_ids = match self.scope {
            None => return Ok(false),
            Some(NotificationScope::Project(project_id)) => vec![project_id],
            Some(NotificationScope::Task(task_id)) => Select::new("task_associations", state)
                .column("task_association_associated_id")
                .filter(col("task_association_task_id").eq(task_id))
                .filter(col("task_association_type").eq("project"))
                .fetch_all::<(Uuid,)>()
                .await?
                .into_iter()
                .map(|(project_id,)| project_id)
                .collect(),
        };

        if project_ids.is_empty() {
            return Ok(false);
        }

        let active = Select::new("projects", state)
            .filter(col("project_id").in_values(&project_ids))
            .filter(col("project_archived").is_null())
            .exists()
            .await?;

        Ok(!active)
    }

    /// Fails with `no-recipients` or `duplicate-recipient` before anything is written.
    /// Silently creates nothing when the scope only points at archived projects.
    pub async fn create(self, state: &AppState) -> Result<(), LateriteError> {
        if self.recipients.is_empty() {
            return Err(LateriteError {
                error: "no-recipients".to_string(),
                message: "A notification needs at least one recipient".to_string(),
            });
        }

        let mut unique_recipients = HashSet::with_capacity(self.recipients.len());
        if self
            .recipients
            .iter()
            .any(|user_id| !unique_recipients.insert(*user_id))
        {
            return Err(LateriteError {
                error: "duplicate-recipient".to_string(),
                message: "A notification cannot contain duplicate recipients".to_string(),
            });
        }

        if self.in_archived_projects(state).await? {
            return Ok(());
        }

        let mut tx = state.db_pool.begin().await?;

        let mut notification_insert = Insert::new("notifications", state)
            .set("notification_actor_id", self.actor.as_uuid())
            .set("notification_association_type", self.association_type)
            .set("notification_payload", serde_json::to_value(&self.payload)?);

        if let Some(association_id) = self.association_id {
            notification_insert =
                notification_insert.set("notification_associated_id", association_id);
        }

        let inserted = notification_insert
            .returning("notification_id")
            .fetch_one_with::<_, ReturningNotification>(&mut *tx)
            .await?;

        for user_id in &self.recipients {
            let delivery = NotificationDelivery {
                delivery_notification_id: inserted.notification_id,
                delivery_user_id: *user_id,
                delivery_read_at: None,
            };

            let inserted_delivery = Insert::new("notification_deliveries", state)
                .set(
                    "delivery_notification_id",
                    delivery.delivery_notification_id,
                )
                .set("delivery_user_id", delivery.delivery_user_id)
                .returning("delivery_id")
                .fetch_one_with::<_, ReturningDelivery>(&mut *tx)
                .await?;

            enqueue_with(
                state,
                &mut *tx,
                Job::DispatchNotification {
                    user_id: delivery.delivery_user_id,
                    delivery_id: inserted_delivery.delivery_id,
                },
                EnqueueOptions::default(),
            )
            .await?;
        }

        tx.commit().await?;

        Ok(())
    }
}
