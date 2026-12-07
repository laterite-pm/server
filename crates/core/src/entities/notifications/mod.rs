// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod create;
mod delete;
mod email;
mod event;
mod preferences;
mod read;
mod select;
mod update_preferences;

pub use create::{Notification, NotificationPayload, NotificationPayloadColor, NotificationType};
pub use delete::delete_notifications;
pub use event::{dispatch_notification, NotificationEvent};
pub use preferences::{get_user_notification_channels, list_user_notification_preferences, NotificationChannel, StoredNotificationPreference};
pub use read::{get_delivery, mark_delivery_read};
pub use select::{delivery_association_type, delivery_detail_select, unread_delivery_count, user_deliveries_select};
pub use update_preferences::{update_user_notification_preferences, NotificationPreferenceUpdate};
