// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Pool, Postgres};
use tokio::sync::broadcast;

use crate::config::Config;
use crate::database::token::AuthKeys;
use crate::mail::Mailer;
use crate::storage::Storage;
use crate::entities::notifications::NotificationEvent;

pub struct AppState {
    pub auth_keys: AuthKeys,
    pub db_pool: Pool<Postgres>,
    pub config: Config,
    pub notification_events: broadcast::Sender<NotificationEvent>,
    pub mailer: Option<Mailer>,
    pub storage: Storage,
}
