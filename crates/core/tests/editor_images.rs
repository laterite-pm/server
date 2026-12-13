// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::{
        query::{col, Insert, Select, Update},
        query_v1::JsonRow,
        token::decode_token,
    },
    storage::media_token_subject,
};
use laterite_testing::TestApp;
use serde_json::{json, Value};
use uuid::Uuid;

/// A media file with one `md` variant, attached to `associated_id` under
/// `association_type`. Returns `(file_id, variant_id)`.
async fn create_image(
    app: &TestApp,
    user_id: Uuid,
    associated_id: Option<Uuid>,
    association_type: &str,
) -> (Uuid, Uuid) {
    let (file_id,) = Insert::new("files", &app.state)
        .entity_column("file_id")
        .set("file_name", "photo.webp")
        .set("file_type", "media")
        .set("file_user_id", user_id)
        .returning("file_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a file row");

    Insert::new("file_associations", &app.state)
        .set("file_association_file_id", file_id)
        .set("file_association_associated_id", associated_id)
        .set("file_association_type", association_type.to_string())
        .execute()
        .await
        .expect("a file association row");

    Insert::new("media", &app.state)
        .set("media_file_id", file_id)
        .set("media_type", "image")
        .set("media_size", 1024i64)
        .execute()
        .await
        .expect("a media row");

    let (variant_id,) = Insert::new("media_variants", &app.state)
        .set("variant_media_id", file_id)
        .set("variant_label", "md")
        .set("variant_hash", Uuid::new_v4().simple().to_string())
        .set("variant_mime_type", "image/webp")
        .set("variant_width", 800i32)
        .set("variant_height", 600i32)
        .set("variant_size", 1024i64)
        .returning("variant_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a media variant row");

    (file_id, variant_id)
}

/// Editor state holding one image node per id, each carrying a stale `urls`
/// entry so tests verify that unsigned nodes lose any saved URLs.
fn editor_doc(file_ids: &[Uuid]) -> Value {
    let children: Vec<Value> = file_ids
        .iter()
        .map(|id| {
            json!({
                "type": "image",
                "fileId": id.to_string(),
                "urls": { "md": "stale" },
            })
        })
        .collect();

    json!({
        "root": {
            "type": "root",
            "children": [{
                "type": "paragraph",
                "children": children,
            }],
        }
    })
}

fn image_nodes(doc: &Value) -> &[Value] {
    doc["root"]["children"][0]["children"]
        .as_array()
        .expect("paragraph children")
}

fn assert_signed(app: &TestApp, node: &Value, file_id: Uuid, variant_id: Uuid) {
    let url = node["urls"]["md"]
        .as_str()
        .unwrap_or_else(|| panic!("expected signed md url on {node}"));
    let prefix = format!("/api/internal/files/variants/{variant_id}?token=");
    let token = url
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("unexpected url '{url}', expected prefix '{prefix}'"));
    let claims = decode_token(token, &app.state.auth_keys.decoding_key, true)
        .expect("a valid media token");

    assert_eq!(claims.sub, media_token_subject(file_id));
}

#[tokio::test]
async fn task_description_signs_only_images_attached_to_that_task() {
    let app = TestApp::new().await;
    let user = app.user().await;
    let project = app.project().await;
    let task_a = app.task_in(project).await;
    let task_b = app.task_in(project).await;

    let (own_file, own_variant) = create_image(&app, user, Some(task_a), "task").await;
    let (other_task_file, _) = create_image(&app, user, Some(task_b), "task").await;
    let (project_file, _) = create_image(&app, user, Some(project), "project").await;
    let (org_file, _) = create_image(&app, user, None, "organisation").await;
    let unknown_file = Uuid::new_v4();

    Update::new("tasks", &app.state)
        .set(
            "task_description",
            editor_doc(&[own_file, other_task_file, project_file, org_file, unknown_file]),
        )
        .filter(col("task_id").eq(task_a))
        .execute()
        .await
        .expect("task description update");

    let row = Select::new("tasks", &app.state)
        .columns(["task_id", "task_description"])
        .filter(col("task_id").eq(task_a))
        .fetch_one::<JsonRow>()
        .await
        .expect("task row");

    let nodes = image_nodes(&row.0["task_description"]);
    assert_signed(&app, &nodes[0], own_file, own_variant);
    assert!(nodes[1].get("urls").is_none(), "other task image signed: {}", nodes[1]);
    assert!(nodes[2].get("urls").is_none(), "project image signed: {}", nodes[2]);
    assert!(nodes[3].get("urls").is_none(), "org image signed: {}", nodes[3]);
    assert!(nodes[4].get("urls").is_none(), "unknown image signed: {}", nodes[4]);
}

#[tokio::test]
async fn comment_body_signs_only_images_attached_to_the_comments_task() {
    let app = TestApp::new().await;
    let user = app.user().await;
    let project = app.project().await;
    let task_a = app.task_in(project).await;
    let task_b = app.task_in(project).await;

    let (own_file, own_variant) = create_image(&app, user, Some(task_a), "task").await;
    let (other_file, _) = create_image(&app, user, Some(task_b), "task").await;

    let (comment_id,) = Insert::new("comments", &app.state)
        .entity_column("comment_id")
        .set("comment_association_type", "task")
        .set("comment_associated_id", task_a)
        .set("comment_user_id", user)
        .set("comment_body", editor_doc(&[own_file, other_file]))
        .returning("comment_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a comment row");

    let row = Select::new("comments", &app.state)
        .columns(["comment_associated_id", "comment_body"])
        .filter(col("comment_id").eq(comment_id))
        .fetch_one::<JsonRow>()
        .await
        .expect("comment row");

    let nodes = image_nodes(&row.0["comment_body"]);
    assert_signed(&app, &nodes[0], own_file, own_variant);
    assert!(nodes[1].get("urls").is_none(), "other task image signed: {}", nodes[1]);
}

#[tokio::test]
async fn multi_row_query_only_signs_an_image_on_the_row_that_owns_it() {
    let app = TestApp::new().await;
    let user = app.user().await;
    let project = app.project().await;
    let task_a = app.task_in(project).await;
    let task_b = app.task_in(project).await;

    let (file_b, variant_b) = create_image(&app, user, Some(task_b), "task").await;

    for task_id in [task_a, task_b] {
        Update::new("tasks", &app.state)
            .set("task_description", editor_doc(&[file_b]))
            .filter(col("task_id").eq(task_id))
            .execute()
            .await
            .expect("task description update");
    }

    let rows = Select::new("tasks", &app.state)
        .columns(["task_id", "task_description"])
        .filter(col("task_id").in_values(&[task_a, task_b]))
        .fetch_all::<JsonRow>()
        .await
        .expect("task rows");

    let row_a = rows
        .iter()
        .find(|r| r.0["task_id"] == task_a.to_string())
        .expect("task A row");
    let row_b = rows
        .iter()
        .find(|r| r.0["task_id"] == task_b.to_string())
        .expect("task B row");

    assert!(image_nodes(&row_a.0["task_description"])[0].get("urls").is_none());
    assert_signed(&app, &image_nodes(&row_b.0["task_description"])[0], file_b, variant_b);
}

#[tokio::test]
async fn omitting_the_owner_column_leaves_every_image_unsigned() {
    let app = TestApp::new().await;
    let user = app.user().await;
    let project = app.project().await;
    let task = app.task_in(project).await;

    let (own_file, _) = create_image(&app, user, Some(task), "task").await;

    Update::new("tasks", &app.state)
        .set("task_description", editor_doc(&[own_file]))
        .filter(col("task_id").eq(task))
        .execute()
        .await
        .expect("task description update");

    let row = Select::new("tasks", &app.state)
        .columns(["task_description"])
        .filter(col("task_id").eq(task))
        .fetch_one::<JsonRow>()
        .await
        .expect("task row");

    assert!(image_nodes(&row.0["task_description"])[0].get("urls").is_none());
}
