// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{database::query::Insert, utils::error::LateriteError, AppState};

#[derive(Serialize, Deserialize)]
pub struct CreatePlannerEventAssociationData {
    pub event_association_associated_id: Uuid,
    pub event_association_event_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_association_type: Option<String>,
}

pub async fn create_planner_event_association(
    state: &AppState,
    data: &CreatePlannerEventAssociationData,
) -> Result<(), LateriteError> {
    Insert::new("event_associations", state)
        .set(
            "event_association_associated_id",
            data.event_association_associated_id,
        )
        .set(
            "event_association_event_id",
            data.event_association_event_id,
        )
        .set(
            "event_association_type",
            data.event_association_type.clone(),
        )
        .execute()
        .await?;

    Ok(())
}
