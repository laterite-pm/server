// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;
use uuid::Uuid;

use crate::{database::query::Insert, AppState};

use super::RiskEventType;

#[derive(Debug, Clone)]
pub struct RiskEvent {
    pub event_type: RiskEventType,
    pub user_id: Option<Uuid>,
    pub ip: Option<String>,
    pub resource_id: Option<Uuid>,
    pub meta: Option<Value>,
}

impl RiskEvent {
    /// Failures are logged, never returned, so recording can't break the
    /// request it observes.
    pub async fn record(&self, state: &AppState) {
        if !state.config.risk.enabled {
            return;
        }

        let mut insert = Insert::new("risk_events", state)
            .set("risk_event_type", self.event_type.as_str().to_string());

        if let Some(user_id) = self.user_id {
            insert = insert.set("risk_event_user_id", user_id);
        }

        if let Some(ip) = &self.ip {
            insert = insert.set("risk_event_ip", ip.clone());
        }

        if let Some(resource_id) = self.resource_id {
            insert = insert.set("risk_event_resource_id", resource_id);
        }

        if let Some(meta) = &self.meta {
            insert = insert.set("risk_event_meta", meta.clone());
        }

        if let Err(e) = insert.execute().await {
            log::error!(
                "Failed to record risk event '{}': {}",
                self.event_type.as_str(),
                e
            );

            return;
        }

        log::info!(
            target: "risk",
            "Recorded {} user={} ip={} resource={}",
            self.event_type.as_str(),
            self.user_id.map(|id| id.to_string()).unwrap_or_default(),
            self.ip.as_deref().unwrap_or_default(),
            self.resource_id.map(|id| id.to_string()).unwrap_or_default()
        );
    }
}
