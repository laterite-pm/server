// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::{col, Select, Update},
    entities::tasks::{
        create_task_association, recalculate_task_order_keys, set_task_order,
        CreateTaskAssociationData, SetTaskOrderData,
    },
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use serde_json::{json, Value};
use uuid::Uuid;

async fn task_at(
    app: &TestApp,
    name: &str,
    project_id: Uuid,
    section_id: Uuid,
    order_key: &str,
) -> Uuid {
    let task_id = app.task(name, app.user().await).await;

    app.associate(task_id, project_id, "project", Some(section_id), Some(order_key)).await;

    task_id
}

/// Dates the task's place in its lists to that many minutes ago.
async fn added_ago(app: &TestApp, task_id: Uuid, minutes: u32) {
    Update::new("task_associations", &app.state)
        .set_raw(
            "task_association_created",
            format!("NOW() - INTERVAL '{minutes} minutes'"),
        )
        .filter(col("task_association_task_id").eq(task_id))
        .execute()
        .await
        .unwrap();
}

/// One list the way it is shown, by order key compared byte-wise: the name
/// and the key of every task in it.
async fn list(
    app: &TestApp,
    associated_id: Uuid,
    kind: &'static str,
    section: Option<Uuid>,
) -> Vec<(String, Option<String>)> {
    let rows = Select::new("task_associations", &app.state)
        .columns(["task_association_task_id", "task_association_order_key"])
        .filter(col("task_association_associated_id").eq(associated_id))
        .filter(col("task_association_type").eq(kind))
        .order_by(vec!["task_association_order_key".to_string()])
        .collate("C".to_string());
    let rows = match section {
        Some(section) => rows.filter(col("task_association_section_id").eq(section)),
        None => rows.filter(col("task_association_section_id").is_null()),
    };

    let mut list = Vec::new();
    for (task_id, order_key) in rows.fetch_all::<(Uuid, Option<String>)>().await.unwrap() {
        let (name,) = Select::new("tasks", &app.state)
            .column("task_name")
            .filter(col("task_id").eq(task_id))
            .fetch_one::<(String,)>()
            .await
            .unwrap();

        list.push((name, order_key));
    }

    list
}

/// The names of the tasks in a section of the project, in list order.
async fn names(app: &TestApp, project_id: Uuid, section_id: Uuid) -> Vec<String> {
    list(app, project_id, "project", Some(section_id))
        .await
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// A list in its order, every task as `name key`.
async fn keyed(
    app: &TestApp,
    associated_id: Uuid,
    kind: &'static str,
    section: Option<Uuid>,
) -> Vec<String> {
    list(app, associated_id, kind, section)
        .await
        .into_iter()
        .map(|(name, order_key)| format!("{name} {}", order_key.as_deref().unwrap_or("-")))
        .collect()
}

/// Moves the task the way a request does, with `body` as the request body.
async fn move_task(app: &TestApp, task_id: Uuid, body: Value) -> Result<(), LateriteError> {
    let data: SetTaskOrderData = serde_json::from_value(body).expect("a valid move");
    let user_id = app.user().await;
    app.grant(user_id, "projects:read", None).await;
    app.grant(user_id, "tasks:update", None).await;

    set_task_order(&app.state, &task_id, &user_id, &data).await
}

/// What the activity log holds about the task changing section.
async fn section_moves(app: &TestApp, task_id: Uuid) -> Vec<Value> {
    Select::new("activity_log", &app.state)
        .column("log_meta")
        .filter(col("log_entity_id").eq(task_id))
        .filter(col("log_action").eq("section-move"))
        .fetch_all::<(Value,)>()
        .await
        .unwrap()
        .into_iter()
        .map(|(meta,)| meta)
        .collect()
}

struct Board {
    project: Uuid,
    to_do: Uuid,
    doing: Uuid,
    plan: Uuid,
    ship: Uuid,
}

/// A project with two sections. To do holds Plan, Draft and Ship at `a0`, `a1`
/// and `a2`. Doing holds Review and Test at `a0` and `a5`.
async fn board(app: &TestApp) -> Board {
    let project = app.project().await;
    let to_do = app.section(project, "To do").await;
    let doing = app.section(project, "Doing").await;

    let plan = task_at(app, "Plan", project, to_do, "a0").await;
    task_at(app, "Draft", project, to_do, "a1").await;
    let ship = task_at(app, "Ship", project, to_do, "a2").await;
    task_at(app, "Review", project, doing, "a0").await;
    task_at(app, "Test", project, doing, "a5").await;

    Board {
        project,
        to_do,
        doing,
        plan,
        ship,
    }
}

#[tokio::test]
async fn a_task_moves_between_two_others_to_the_start_and_to_the_end() {
    let app = TestApp::new().await;

    let between = board(&app).await;
    let position = json!({
        "associated_id": between.project,
        "previous_order_key": "a0",
        "next_order_key": "a1",
    });

    move_task(&app, between.ship, position).await.unwrap();

    assert_eq!(
        names(&app, between.project, between.to_do).await,
        ["Plan", "Ship", "Draft"]
    );

    let start = board(&app).await;
    let position = json!({ "associated_id": start.project, "next_order_key": "a0" });

    move_task(&app, start.ship, position).await.unwrap();

    assert_eq!(
        names(&app, start.project, start.to_do).await,
        ["Ship", "Plan", "Draft"]
    );

    let end = board(&app).await;
    let position = json!({ "associated_id": end.project, "previous_order_key": "a2" });

    move_task(&app, end.plan, position).await.unwrap();

    assert_eq!(
        names(&app, end.project, end.to_do).await,
        ["Draft", "Ship", "Plan"]
    );
}

#[tokio::test]
async fn a_task_moves_to_a_position_in_another_section() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let position = json!({
        "associated_id": board.project,
        "section_id": board.doing,
        "previous_order_key": "a0",
        "next_order_key": "a5",
    });

    move_task(&app, board.plan, position).await.unwrap();

    assert_eq!(
        names(&app, board.project, board.doing).await,
        ["Review", "Plan", "Test"]
    );
    assert_eq!(names(&app, board.project, board.to_do).await, ["Draft", "Ship"]);
}

#[tokio::test]
async fn a_task_moved_to_a_section_without_a_position_goes_to_its_end() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let done = app.section(board.project, "Done").await;
    let to_doing = json!({ "associated_id": board.project, "section_id": board.doing });
    let to_done = json!({ "associated_id": board.project, "section_id": done });

    move_task(&app, board.plan, to_doing).await.unwrap();

    assert_eq!(
        names(&app, board.project, board.doing).await,
        ["Review", "Test", "Plan"]
    );

    // An empty section has no last task to go after.
    move_task(&app, board.ship, to_done).await.unwrap();

    assert_eq!(names(&app, board.project, done).await, ["Ship"]);
}

#[tokio::test]
async fn a_move_changes_only_the_list_it_names() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let other_project = app.project().await;
    let backlog = app.section(other_project, "Backlog").await;
    let to_doing = json!({ "associated_id": board.project, "section_id": board.doing });

    app.associate(board.plan, other_project, "project", Some(backlog), Some("a5")).await;

    move_task(&app, board.plan, to_doing).await.unwrap();

    assert_eq!(
        keyed(&app, other_project, "project", Some(backlog)).await,
        ["Plan a5"]
    );
    assert_eq!(
        keyed(&app, board.project, "project", Some(board.to_do)).await,
        ["Draft a1", "Ship a2"]
    );
    assert_eq!(
        keyed(&app, board.project, "project", Some(board.doing)).await[..2],
        ["Review a0", "Test a5"]
    );
}

#[tokio::test]
async fn a_section_move_is_logged_with_where_the_task_came_from_and_went() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let within = json!({
        "associated_id": board.project,
        "previous_order_key": "a1",
        "next_order_key": "a2",
    });
    let to_doing = json!({ "associated_id": board.project, "section_id": board.doing });

    move_task(&app, board.plan, within).await.unwrap();

    assert!(section_moves(&app, board.plan).await.is_empty());

    move_task(&app, board.plan, to_doing).await.unwrap();

    assert_eq!(
        section_moves(&app, board.plan).await,
        [json!({
            "associated_id": board.project,
            "from": { "section_id": board.to_do, "section_name": "To do" },
            "to": { "section_id": board.doing, "section_name": "Doing" },
        })]
    );
}

#[tokio::test]
async fn a_move_without_a_position_or_a_section_changes_nothing() {
    let app = TestApp::new().await;
    let board = board(&app).await;

    move_task(&app, board.ship, json!({ "associated_id": board.project }))
        .await
        .unwrap();

    assert_eq!(
        keyed(&app, board.project, "project", Some(board.to_do)).await,
        ["Plan a0", "Draft a1", "Ship a2"]
    );
}

#[tokio::test]
async fn a_move_between_invalid_or_equal_keys_is_refused_and_changes_nothing() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let trailing_zero = json!({ "associated_id": board.project, "previous_order_key": "a00" });
    let equal = json!({
        "associated_id": board.project,
        "previous_order_key": "a1",
        "next_order_key": "a1",
    });

    for position in [trailing_zero, equal] {
        let refused = move_task(&app, board.ship, position).await;

        assert_eq!(error_code(refused), "invalid-order");
    }

    assert_eq!(
        keyed(&app, board.project, "project", Some(board.to_do)).await,
        ["Plan a0", "Draft a1", "Ship a2"]
    );
}

#[tokio::test]
async fn a_task_that_does_not_exist_cannot_be_moved() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let position = json!({ "associated_id": project, "next_order_key": "a0" });

    let refused = move_task(&app, Uuid::new_v4(), position).await;

    assert_eq!(error_code(refused), "task-not-found");
}

#[tokio::test]
async fn a_move_in_a_list_the_task_is_not_in_is_refused_and_changes_nothing() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let other_project = app.project().await;
    let backlog = app.section(other_project, "Backlog").await;
    let to_backlog = json!({ "associated_id": other_project, "section_id": backlog });
    let nowhere = json!({ "associated_id": other_project });

    for position in [to_backlog, nowhere] {
        let refused = move_task(&app, board.plan, position).await;

        assert_eq!(error_code(refused), "task-association-not-found");
    }

    assert_eq!(
        keyed(&app, board.project, "project", Some(board.to_do)).await,
        ["Plan a0", "Draft a1", "Ship a2"]
    );
    assert!(keyed(&app, other_project, "project", Some(backlog))
        .await
        .is_empty());
    assert!(section_moves(&app, board.plan).await.is_empty());
}

#[tokio::test]
async fn recalculating_renumbers_a_list_in_the_order_it_was_in() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let to_do = app.section(project, "To do").await;

    // `Zz` comes before `a0V` byte-wise, and after it in most locales.
    for (name, order_key) in [
        ("third", "a1"),
        ("first", "Zz"),
        ("fourth", "b125"),
        ("second", "a0V"),
    ] {
        task_at(&app, name, project, to_do, order_key).await;
    }

    assert_eq!(
        names(&app, project, to_do).await,
        ["first", "second", "third", "fourth"]
    );

    recalculate_task_order_keys(&app.state).await.unwrap();

    assert_eq!(
        keyed(&app, project, "project", Some(to_do)).await,
        ["first a0", "second a1", "third a2", "fourth a3"]
    );
}

#[tokio::test]
async fn tasks_sharing_a_key_or_without_one_are_placed_by_age_the_keyless_last() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let to_do = app.section(project, "To do").await;

    // The name, the key and the minutes since the task was put in the list.
    for (name, order_key, minutes) in [
        ("first", Some("a0"), 1),
        ("third", Some("a1"), 10),
        ("second", Some("a1"), 20),
        ("fifth", None, 30),
        ("fourth", None, 40),
    ] {
        let task_id = app.task(name, app.user().await).await;

        app.associate(task_id, project, "project", Some(to_do), order_key).await;
        added_ago(&app, task_id, minutes).await;
    }

    recalculate_task_order_keys(&app.state).await.unwrap();

    assert_eq!(
        keyed(&app, project, "project", Some(to_do)).await,
        ["first a0", "second a1", "third a2", "fourth a3", "fifth a4"]
    );
}

#[tokio::test]
async fn every_list_is_numbered_on_its_own() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let to_do = app.section(project, "To do").await;
    let doing = app.section(project, "Doing").await;
    let other_project = app.project().await;
    let user_id = app.user().await;

    let plan = task_at(&app, "Plan", project, to_do, "a5").await;
    let draft = task_at(&app, "Draft", project, to_do, "a7").await;
    task_at(&app, "Review", project, doing, "a5").await;
    app.associate(plan, other_project, "project", None, Some("a9")).await;

    // The user's own list, and the rows that make the user a collaborator.
    for (task_id, order_key) in [(plan, "a5"), (draft, "a7")] {
        app.associate(task_id, user_id, "assignee", None, Some(order_key)).await;
        app.associate(task_id, user_id, "user", None, None).await;
    }
    added_ago(&app, plan, 10).await;

    recalculate_task_order_keys(&app.state).await.unwrap();

    assert_eq!(
        keyed(&app, project, "project", Some(to_do)).await,
        ["Plan a0", "Draft a1"]
    );
    assert_eq!(
        keyed(&app, project, "project", Some(doing)).await,
        ["Review a0"]
    );
    assert_eq!(
        keyed(&app, other_project, "project", None).await,
        ["Plan a0"]
    );
    assert_eq!(
        keyed(&app, user_id, "assignee", None).await,
        ["Plan a0", "Draft a1"]
    );
    assert_eq!(
        keyed(&app, user_id, "user", None).await,
        ["Plan a0", "Draft a1"]
    );
}

#[tokio::test]
async fn recalculating_writes_only_the_keys_that_change() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let to_do = app.section(project, "To do").await;

    for (name, order_key) in [("first", "a0"), ("second", "a1"), ("third", "a5")] {
        task_at(&app, name, project, to_do, order_key).await;
    }

    let run = recalculate_task_order_keys(&app.state).await.unwrap();

    assert_eq!((run.scanned, run.updated), (3, 1));

    let again = recalculate_task_order_keys(&app.state).await.unwrap();

    assert_eq!((again.scanned, again.updated), (3, 0));
}

#[tokio::test]
async fn an_association_with_an_invalid_order_key_is_refused() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task_id = app.task("Plan", app.user().await).await;
    let association = |order_key: &str| CreateTaskAssociationData {
        task_association_associated_id: project,
        task_association_task_id: task_id,
        task_association_order_key: Some(order_key.to_string()),
        task_association_section_id: None,
        task_association_type: Some("project".to_string()),
    };
    let too_long = "a".repeat(51);

    // A trailing zero, a character outside the alphabet, an empty key and one
    // longer than the column.
    for order_key in ["a00", "a-1", "", too_long.as_str()] {
        let refused = create_task_association(&app.state, &association(order_key)).await;

        assert_eq!(error_code(refused), "invalid-order", "{order_key:?}");
    }

    assert!(keyed(&app, project, "project", None).await.is_empty());

    create_task_association(&app.state, &association("a0V"))
        .await
        .unwrap();

    assert_eq!(keyed(&app, project, "project", None).await, ["Plan a0V"]);
}

#[tokio::test]
async fn moving_a_task_checks_permissions_and_only_updates_the_list_row() {
    let app = TestApp::new().await;
    let board = board(&app).await;
    let outsider = app.user().await;
    let assignee = app.user().await;
    let inbox = app.section(assignee, "Inbox").await;
    let today = app.section(assignee, "Today").await;

    app.associate(board.plan, assignee, "assignee", Some(inbox), Some("a0"))
        .await;
    app.associate(board.plan, assignee, "user", None, None)
        .await;

    let project_move: SetTaskOrderData = serde_json::from_value(json!({
        "associated_id": board.project,
        "next_order_key": "a0",
    }))
    .unwrap();
    assert_eq!(
        error_code(set_task_order(&app.state, &board.ship, &outsider, &project_move).await),
        "insufficient-permissions"
    );

    let foreign_assignee_move: SetTaskOrderData = serde_json::from_value(json!({
        "associated_id": assignee,
        "section_id": today,
    }))
    .unwrap();
    assert_eq!(
        error_code(set_task_order(&app.state, &board.plan, &outsider, &foreign_assignee_move).await),
        "insufficient-permissions"
    );

    // Moving a task in one's own assignee list needs no `tasks:update`, and
    // leaves the collaborator ("user") association untouched.
    set_task_order(&app.state, &board.plan, &assignee, &foreign_assignee_move)
        .await
        .unwrap();
    assert_eq!(keyed(&app, assignee, "assignee", Some(today)).await, ["Plan a0"]);
    assert_eq!(keyed(&app, assignee, "user", None).await, ["Plan -"]);
}
