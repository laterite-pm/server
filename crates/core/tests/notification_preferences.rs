// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::Insert,
    entities::notifications::{
        list_user_notification_preferences, update_user_notification_preferences,
        NotificationPreferenceUpdate,
    },
};
use laterite_testing::TestApp;
use serde_json::{json, Value};
use uuid::Uuid;

type Row = (Option<String>, Option<Uuid>, Option<String>, String, bool);

/// An id in `lt_resources`, which is all a preference is tied to.
async fn resource(app: &TestApp, resource_type: &'static str) -> Uuid {
    let (resource_id,) = Insert::new("resources", &app.state)
        .set("resource_type", resource_type)
        .returning("resource_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a resource row");

    resource_id
}

fn update(body: Value) -> NotificationPreferenceUpdate {
    serde_json::from_value(body).expect("a valid preference update")
}

fn every_type(channel: &str, resource_id: Uuid, enabled: bool) -> NotificationPreferenceUpdate {
    update(json!({
        "scope": "task",
        "associated_id": resource_id,
        "channel": channel,
        "enabled": enabled,
    }))
}

fn single_type(
    channel: &str,
    resource_id: Uuid,
    notification_type: &str,
    enabled: bool,
) -> NotificationPreferenceUpdate {
    update(json!({
        "notification_type": notification_type,
        "associated_id": resource_id,
        "channel": channel,
        "enabled": enabled,
    }))
}

async fn set(app: &TestApp, user_id: Uuid, updates: &[NotificationPreferenceUpdate]) {
    update_user_notification_preferences(&app.state, &user_id, updates)
        .await
        .expect("the preferences to be saved");
}

fn stored(channel: &str, resource_id: Uuid, notification_type: Option<&str>, enabled: bool) -> Row {
    (
        Some("task".to_string()),
        Some(resource_id),
        notification_type.map(str::to_string),
        channel.to_string(),
        enabled,
    )
}

/// The user's stored preferences as `(scope, resource, type, channel, enabled)`,
/// sorted, since the database gives them in no particular order.
async fn rows(app: &TestApp, user_id: Uuid) -> Vec<Row> {
    let mut rows: Vec<Row> = list_user_notification_preferences(&app.state, &user_id)
        .await
        .expect("the stored preferences")
        .into_iter()
        .map(|row| {
            (
                row.scope,
                row.associated_id,
                row.notification_type,
                row.channel,
                row.enabled,
            )
        })
        .collect();

    rows.sort();
    rows
}

#[tokio::test]
async fn a_setting_for_every_type_replaces_the_settings_for_single_types_at_that_level() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let project_id = resource(&app, "project").await;

    for enabled in [false, true] {
        set(
            &app,
            user_id,
            &[
                single_type("inapp", project_id, "task.comment", !enabled),
                single_type("inapp", project_id, "task.status_update", !enabled),
            ],
        )
        .await;

        set(&app, user_id, &[every_type("inapp", project_id, enabled)]).await;

        assert_eq!(rows(&app, user_id).await, [stored("inapp", project_id, None, enabled)]);
    }
}

#[tokio::test]
async fn settings_for_other_resources_and_channels_are_left_alone() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let project_id = resource(&app, "project").await;
    let task_id = resource(&app, "task").await;

    set(
        &app,
        user_id,
        &[
            single_type("inapp", project_id, "task.comment", false),
            single_type("email", project_id, "task.comment", false),
            single_type("inapp", task_id, "task.comment", false),
        ],
    )
    .await;

    set(&app, user_id, &[every_type("inapp", project_id, true)]).await;

    // Resource ids are random, so the order of these two isn't fixed.
    let mut expected = vec![
        stored("inapp", project_id, None, true),
        stored("email", project_id, Some("task.comment"), false),
        stored("inapp", task_id, Some("task.comment"), false),
    ];
    expected.sort();

    assert_eq!(rows(&app, user_id).await, expected);
}

#[tokio::test]
async fn a_setting_for_a_single_type_sent_after_the_one_for_every_type_is_kept() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let project_id = resource(&app, "project").await;

    set(
        &app,
        user_id,
        &[
            every_type("inapp", project_id, false),
            single_type("inapp", project_id, "task.comment", true),
        ],
    )
    .await;

    assert_eq!(
        rows(&app, user_id).await,
        [
            stored("inapp", project_id, None, false),
            stored("inapp", project_id, Some("task.comment"), true),
        ]
    );
}
