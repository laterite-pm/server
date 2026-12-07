// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

pub mod preferences;
pub mod query;
pub mod read;
pub mod stream;
pub mod types;

use actix_web::{web, Scope};

// Static routes must be registered before the `{user_id}` routes, or they would be
// matched as user ids and rejected with a 404.
pub fn notifications_router() -> Scope {
    web::scope("/notifications")
        .service(stream::notifications_websocket)
        .service(types::get_notification_types)
        .service(query::get_notifications)
        .service(query::get_unread_count)
        .service(query::get_notification_delivery)
        .service(read::mark_notification_read)
        .service(preferences::get_preferences)
        .service(preferences::update_preferences)
}
