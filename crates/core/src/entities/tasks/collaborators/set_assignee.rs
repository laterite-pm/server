// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::{
            query::{col, Delete, Order, Select},
        },
        entities::notifications::{Notification, NotificationPayloadColor, NotificationType},
        entities::tasks::sections::{create_task_section, CreateTaskSectionData},
        entities::tasks::{self, TaskSection},
        entities::users::{ensure_permissions, user_exists},
    },
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SetTaskAssigneeData {
    pub asignee_user_id: Uuid,
}

pub async fn set_task_assignee(
    state: &AppState,
    task_id: &Uuid,
    user_id: &Uuid,
    assignee_id: &Uuid,
) -> Result<(), LateriteError> {
    tasks::task_exists(state, *task_id).await?;

    let resource_ids = tasks::get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

    user_exists(state, assignee_id).await?;

    let old_assignee = Select::new("task_associations", state)
        .column("task_association_associated_id")
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_type").eq("assignee"))
        .limit(1)
        .fetch_all::<(Uuid,)>()
        .await?
        .into_iter()
        .next()
        .map(|(old_assignee,)| old_assignee);

    Delete::new("task_associations", state)
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_type").eq("assignee"))
        .execute()
        .await?;

    let section_id = match Select::new("task_sections", state)
        .columns(["section_id"])
        .filter(col("section_associated_id").eq(*assignee_id))
        .fetch_one::<TaskSection>()
        .await
    {
        Ok(s) => s.section_id,
        Err(e) if e.error == "row-not-found" => {
            Some(create_task_section(
                state,
                &CreateTaskSectionData {
                    section_id: None,
                    section_name: "recently-assigned".to_string(),
                    section_associated_id: *assignee_id,
                    previous_order_key: None,
                    next_order_key: None,
                    section_color: None,
                },
                false,
                user_id,
            )
            .await?)
        }
        Err(e) => return Err(e),
    };

    // The task goes after the last one in the assignee's own list. Order keys
    // only sort correctly byte-wise, hence COLLATE "C"
    let last = Select::new("task_associations", state)
        .column("task_association_order_key")
        .filter(col("task_association_associated_id").eq(*assignee_id))
        .filter(col("task_association_type").eq("assignee"))
        .filter(col("task_association_order_key").is_not_null())
        .order_by(vec!["task_association_order_key".to_string()])
        .order(Order::Desc)
        .collate("C".to_string())
        .fetch_one::<tasks::TaskAssociation>()
        .await;

    let order_key = match last {
        Ok(a) => generate_key_between(a.task_association_order_key.as_deref(), None)?,
        Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
        Err(e) => return Err(e),
    };

    tasks::create_task_association(
        state,
        &tasks::CreateTaskAssociationData {
            task_association_task_id: *task_id,
            task_association_associated_id: *assignee_id,
            task_association_order_key: Some(order_key),
            task_association_section_id: section_id,
            task_association_type: Some("assignee".to_string()),
        },
    )
    .await?;

    tasks::TaskCollaborators::new(*task_id, *user_id, vec![*assignee_id])
        .silent()
        .create(state)
        .await?;

    if assignee_id != user_id {
        Notification::new(NotificationType::TaskAssigneeSet, Actor::user(*user_id)?)
            .recipients(vec![*assignee_id])
            .association(*task_id)
            .task(*task_id)
            .icon("user-check")
            .color(NotificationPayloadColor::Notice)
            .create(state)
            .await?;
    }

    let mut log_meta = json!({"to": assignee_id});

    if let Some(old) = old_assignee {
        if let Some(obj) = log_meta.as_object_mut() {
            obj.insert("from".to_string(), json!(old));
        }
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "set-assignee".to_string(),
        log_entity_id: *task_id,
        log_associated_id: None,
        log_meta: Some(log_meta),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
