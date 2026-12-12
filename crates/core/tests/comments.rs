// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::{col, Join, Select},
    entities::{
        comments::{create_comment, CommentAssociationType, CreateCommentData},
        tasks::{delete_task_collaborators, ensure_task_access, is_task_collaborator},
        users::has_permissions,
    },
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use serde_json::{json, Value};
use uuid::Uuid;

/// A collaborator of the project holding `permissions` in it through a role.
async fn member(app: &TestApp, project_id: Uuid, permissions: &[&str]) -> Uuid {
    let role_id = app
        .role(&Uuid::new_v4().to_string(), Some("project"), None, permissions)
        .await;

    app.member(project_id, role_id).await
}

fn comment_body(mentions: &[Uuid]) -> Value {
    let children: Vec<Value> = if mentions.is_empty() {
        vec![json!({ "type": "text", "text": "Hello" })]
    } else {
        mentions
            .iter()
            .map(|id| {
                json!({
                    "type": "mention",
                    "userId": id.to_string(),
                    "displayName": "User",
                })
            })
            .collect()
    };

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

async fn post_comment(
    app: &TestApp,
    task_id: Uuid,
    user_id: Uuid,
    mentions: &[Uuid],
) -> Result<Uuid, LateriteError> {
    create_comment(
        &app.state,
        &CreateCommentData {
            comment_association_type: CommentAssociationType::Task,
            comment_associated_id: task_id,
            comment_parent_id: None,
            comment_body: comment_body(mentions),
        },
        user_id,
    )
    .await
}

async fn comment_count(app: &TestApp, task_id: Uuid) -> usize {
    Select::new("comments", &app.state)
        .column("comment_id")
        .filter(col("comment_associated_id").eq(task_id))
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .len()
}

async fn was_notified(app: &TestApp, user_id: Uuid, comment_id: Uuid) -> bool {
    Select::new("notification_deliveries", &app.state)
        .join(Some(Join::inner(
            "notifications",
            "delivery_notification_id",
            "notification_id",
        )))
        .filter(col("delivery_user_id").eq(user_id))
        .filter(
            col("notification_associated_id")
                .table("notifications")
                .eq(comment_id),
        )
        .exists()
        .await
        .unwrap()
}

#[tokio::test]
async fn commenting_on_a_task_takes_task_access_and_the_comment_permission() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = app.task_in(project).await;
    let outsider = app.user().await;
    let reader = member(&app, project, &["tasks:read"]).await;
    let collaborator_without_permission = app.user().await;
    let global_commenter_without_access = app.user().await;
    let commenter = member(&app, project, &["tasks:read", "tasks:comment"]).await;

    app.associate(task, collaborator_without_permission, "user", None, None)
        .await;
    app.grant(global_commenter_without_access, "tasks:comment", None)
        .await;

    for user_id in [
        outsider,
        reader,
        collaborator_without_permission,
        global_commenter_without_access,
    ] {
        let refused = post_comment(&app, task, user_id, &[]).await;
        assert_eq!(error_code(refused), "insufficient-permissions", "{user_id}");
    }

    assert_eq!(comment_count(&app, task).await, 0);

    post_comment(&app, task, commenter, &[]).await.unwrap();
    assert_eq!(comment_count(&app, task).await, 1);

    let unknown = post_comment(&app, Uuid::new_v4(), commenter, &[]).await;
    assert_eq!(error_code(unknown), "task-not-found");
}

#[tokio::test]
async fn mentioning_a_non_collaborator_takes_the_update_permission() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = app.task_in(project).await;
    let commenter = member(&app, project, &["tasks:read", "tasks:comment"]).await;
    let editor = member(&app, project, &["tasks:read", "tasks:comment", "tasks:update"]).await;
    let collaborator = app.user().await;
    let reader = member(&app, project, &["tasks:read"]).await;
    let outsider = app.user().await;

    app.associate(task, collaborator, "user", None, None).await;

    for target in [outsider, reader] {
        let refused = post_comment(&app, task, commenter, &[target]).await;
        assert_eq!(error_code(refused), "insufficient-permissions", "{target}");
        assert!(!is_task_collaborator(&app.state, task, target).await.unwrap());
    }

    assert_eq!(comment_count(&app, task).await, 0);
    assert_eq!(
        error_code(ensure_task_access(&app.state, Some(task), outsider).await),
        "insufficient-permissions"
    );

    let collaborator_comment_id = post_comment(&app, task, commenter, &[collaborator])
        .await
        .unwrap();
    assert_eq!(comment_count(&app, task).await, 1);
    assert!(was_notified(&app, collaborator, collaborator_comment_id).await);

    let editor_comment_id = post_comment(&app, task, editor, &[outsider]).await.unwrap();

    assert!(is_task_collaborator(&app.state, task, outsider).await.unwrap());
    ensure_task_access(&app.state, Some(task), outsider)
        .await
        .unwrap();
    assert!(was_notified(&app, outsider, editor_comment_id).await);

    // Being added through a comment mention grants `tasks:comment` on that task
    // only, so they can reply without gaining access to other tasks or `tasks:update`.
    post_comment(&app, task, outsider, &[]).await.unwrap();
    assert!(!has_permissions(outsider, &[task], &["tasks:update"], &app.state)
        .await
        .unwrap());

    let sibling_task = app.task_in(project).await;
    assert_eq!(
        error_code(post_comment(&app, sibling_task, outsider, &[]).await),
        "insufficient-permissions"
    );

    // Removing them as a collaborator also cleans up the task-scoped comment grant.
    delete_task_collaborators(&app.state, &task, &editor, &vec![outsider])
        .await
        .unwrap();
    assert!(!has_permissions(outsider, &[task], &["tasks:comment"], &app.state)
        .await
        .unwrap());
}

#[tokio::test]
async fn subtasks_inherit_parent_collaborators_for_commenting_and_mentions() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let parent = app.task_in(project).await;
    let subtask = app.task("Subtask", app.user().await).await;
    app.associate(subtask, parent, "task", None, None).await;

    let parent_collaborator = app.user().await;
    let subtask_collaborator = app.user().await;
    let readonly_collaborator = app.user().await;
    app.associate(parent, parent_collaborator, "user", None, None)
        .await;
    app.associate(subtask, subtask_collaborator, "user", None, None)
        .await;
    app.associate(parent, readonly_collaborator, "user", None, None)
        .await;
    app.grant(parent_collaborator, "tasks:comment", None).await;
    app.grant(subtask_collaborator, "tasks:comment", None).await;

    // Without `tasks:comment`, even a collaborator cannot comment on the parent or subtask.
    assert_eq!(
        error_code(post_comment(&app, parent, readonly_collaborator, &[]).await),
        "insufficient-permissions"
    );
    assert_eq!(
        error_code(post_comment(&app, subtask, readonly_collaborator, &[]).await),
        "insufficient-permissions"
    );

    // With `tasks:comment`, a parent collaborator can comment on both the parent and the
    // subtask, and mention a subtask collaborator on the subtask without `tasks:update`.
    post_comment(&app, parent, parent_collaborator, &[])
        .await
        .unwrap();
    let comment_id = post_comment(&app, subtask, parent_collaborator, &[subtask_collaborator])
        .await
        .unwrap();
    assert!(was_notified(&app, subtask_collaborator, comment_id).await);

    // A subtask collaborator with `tasks:comment` can comment on the subtask and mention an
    // inherited parent collaborator, but stays locked out of the parent task.
    let reply_id = post_comment(&app, subtask, subtask_collaborator, &[parent_collaborator])
        .await
        .unwrap();
    assert!(was_notified(&app, parent_collaborator, reply_id).await);

    assert_eq!(
        error_code(ensure_task_access(&app.state, Some(parent), subtask_collaborator).await),
        "insufficient-permissions"
    );
    assert_eq!(
        error_code(post_comment(&app, parent, subtask_collaborator, &[]).await),
        "insufficient-permissions"
    );

    // Mentioning a subtask-only collaborator on the parent still takes `tasks:update`.
    assert_eq!(
        error_code(post_comment(&app, parent, parent_collaborator, &[subtask_collaborator]).await),
        "insufficient-permissions"
    );
}
