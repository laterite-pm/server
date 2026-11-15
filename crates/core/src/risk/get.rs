// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Order, Select},
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow, Serialize, Debug)]
pub struct RiskEventRow {
    pub risk_event_id: i64,
    pub risk_event_type: String,
    pub risk_event_ip: Option<String>,
    pub risk_event_resource_id: Option<Uuid>,
    pub risk_event_meta: Option<Value>,
    pub risk_event_date: DateTime<Utc>,
}

pub async fn get_recent_user_events(
    state: &AppState,
    user_id: Uuid,
    limit: u32,
) -> Result<Vec<RiskEventRow>, LateriteError> {
    Select::new("risk_events", state)
        .columns([
            "risk_event_id",
            "risk_event_type",
            "risk_event_ip",
            "risk_event_resource_id",
            "risk_event_meta",
            "risk_event_date",
        ])
        .filter(col("risk_event_user_id").eq(user_id))
        .order_by(vec!["risk_event_date".to_string()])
        .order(Order::Desc)
        .limit(limit)
        .fetch_all::<RiskEventRow>()
        .await
}
