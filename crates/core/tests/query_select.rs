// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! What a select with joins, subqueries or a union returns. The SQL itself is
//! not compared: the rows only come out right when the tables, the aliases and
//! the placeholders in it do.

use laterite_core::{
    database::{
        query::{col, or, Insert, Join, Order, OrderBy, Select, Subquery, Update},
        query_v1::JsonRow,
    },
    utils::error::LateriteError,
    AppState,
};
use laterite_testing::TestApp;
use serde_json::{json, Value};
use uuid::Uuid;

async fn project(app: &TestApp, name: &str) -> Uuid {
    Insert::new("projects", &app.state)
        .set("project_name", name.to_string())
        .entity_column("project_id")
        .returning("project_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a project row")
        .0
}

async fn task(app: &TestApp, name: &str, creator: Uuid) -> Uuid {
    Insert::new("tasks", &app.state)
        .set("task_name", name.to_string())
        .set("task_creator_id", creator)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a task row")
        .0
}

/// Links the task to a project or a user, as a row of that `kind`.
async fn put(
    app: &TestApp,
    task_id: Uuid,
    associated_id: Uuid,
    kind: &'static str,
    order_key: Option<&str>,
) {
    Insert::new("task_associations", &app.state)
        .set("task_association_task_id", task_id)
        .set("task_association_associated_id", associated_id)
        .set("task_association_type", kind)
        .set("task_association_order_key", order_key.map(str::to_string))
        .execute()
        .await
        .expect("a task association row");
}

fn by_name(state: &AppState) -> Select<'_> {
    Select::new("tasks", state)
        .column("task_name")
        .order_by(vec!["task_name".to_string()])
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn refused<T>(result: Result<T, LateriteError>, message: &str, what: &str) {
    match result {
        Ok(_) => panic!("{what}: ran"),
        Err(e) => assert_eq!(
            (e.error.as_str(), e.message.as_str()),
            ("invalid-union", message),
            "{what}"
        ),
    }
}

#[tokio::test]
async fn a_join_matches_its_column_on_the_base_table_to_its_own_on_the_joined_table() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let write = task(&app, "Write", ann).await;
    task(&app, "Loose", ann).await;
    put(&app, write, alpha, "project", None).await;

    let linked = |join: Join| {
        let state = &app.state;
        async move {
            by_name(state)
                .join(Some(join.columns(["task_association_associated_id"])))
                .fetch_all::<(String, Option<Uuid>)>()
                .await
                .unwrap()
        }
    };
    let on = ("task_associations", "task_id", "task_association_task_id");

    assert_eq!(
        linked(Join::left(on.0, on.1, on.2)).await,
        [("Loose".to_string(), None), ("Write".to_string(), Some(alpha))]
    );
    assert_eq!(
        linked(Join::inner(on.0, on.1, on.2)).await,
        [("Write".to_string(), Some(alpha))]
    );
}

#[tokio::test]
async fn from_table_and_to_table_put_a_side_of_the_join_on_another_table() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let beta = project(&app, "Beta").await;
    let write = task(&app, "Write", ann).await;
    let review = task(&app, "Review", ann).await;
    put(&app, write, alpha, "project", None).await;
    put(&app, review, beta, "project", None).await;

    let in_projects = |projects: Join| {
        let state = &app.state;
        async move {
            by_name(state)
                .join(Some(Join::inner("task_associations", "task_id", "task_association_task_id")))
                .join(Some(projects.columns(["project_name"])))
                .fetch_all::<(String, String)>()
                .await
                .unwrap()
        }
    };
    let each_in_its_own = [
        ("Review".to_string(), "Beta".to_string()),
        ("Write".to_string(), "Alpha".to_string()),
    ];

    let from_the_earlier_join =
        Join::inner("projects", "task_association_associated_id", "project_id")
            .from_table("task_associations");
    assert_eq!(in_projects(from_the_earlier_join).await, each_in_its_own);

    let the_other_way_around =
        Join::inner("projects", "project_id", "task_association_associated_id")
            .from_table("projects")
            .to_table("task_associations");
    assert_eq!(in_projects(the_other_way_around).await, each_in_its_own);
}

#[tokio::test]
async fn an_alias_lets_a_table_be_joined_twice_each_with_its_own_filter_and_columns() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let write = task(&app, "Write", ann).await;
    put(&app, write, alpha, "project", None).await;
    put(&app, write, ann, "user", None).await;

    let links = |alias: &str, kind: &'static str| {
        Join::left("task_associations", "task_id", "task_association_task_id")
            .alias(alias)
            .filter(col("task_association_type").table(alias).eq(kind))
            .columns(["task_association_associated_id"])
    };

    let rows = by_name(&app.state)
        .join(Some(links("to_user", "user")))
        .join(Some(links("to_project", "project")))
        .fetch_all::<(String, Option<Uuid>, Option<Uuid>)>()
        .await
        .unwrap();

    assert_eq!(rows, [("Write".to_string(), Some(ann), Some(alpha))]);
}

#[tokio::test]
async fn a_lateral_join_gives_every_row_its_first_match_in_the_order_asked() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let beta = project(&app, "Beta").await;
    let write = task(&app, "Write", ann).await;
    task(&app, "Loose", ann).await;
    put(&app, write, alpha, "project", Some("a1")).await;
    put(&app, write, beta, "project", Some("a0")).await;
    // Without a key this one would come first going down, if the filter let it in.
    put(&app, write, ann, "user", None).await;

    let first_project = |order: Option<Order>| {
        let state = &app.state;
        let join = Join::left_lateral("task_associations", "task_id", "task_association_task_id")
            .alias("first_link")
            .filter(col("task_association_type").eq("project"))
            .order_by("task_association_order_key")
            .collate("C")
            .limit(1)
            .columns(["task_association_associated_id"]);
        let join = match order {
            Some(order) => join.order(order),
            None => join,
        };

        async move {
            by_name(state)
                .join(Some(join))
                .fetch_all::<(String, Option<Uuid>)>()
                .await
                .unwrap()
        }
    };
    let with = |project: Uuid| [("Loose".to_string(), None), ("Write".to_string(), Some(project))];

    assert_eq!(first_project(None).await, with(beta));
    assert_eq!(first_project(Some(Order::Asc)).await, with(beta));
    assert_eq!(first_project(Some(Order::Desc)).await, with(alpha));
}

/// Every part of the select binds a value, and no two parts bind the same
/// one, so a value that reaches another part's placeholder changes the rows
/// or is of the wrong type.
fn with_values_everywhere(state: &AppState, ann: Uuid) -> Select<'_> {
    let links_to = |project: &str| {
        Subquery::count("task_associations", "task_id", "task_association_task_id")
            .alias("counted")
            .join(
                Join::inner("projects", "task_association_associated_id", "project_id")
                    .alias("counted_project")
                    .filter(col("project_name").table("counted_project").eq(project.to_string())),
            )
            .filter(col("task_association_type").table("counted").eq("project"))
    };

    Select::new("tasks", state)
        .column("task_name")
        .subquery(links_to("Alpha"), "in_alpha")
        .subquery(links_to("Beta"), "in_beta")
        .join(Some(
            Join::inner("task_associations", "task_id", "task_association_task_id")
                .filter(col("task_association_type").eq("user")),
        ))
        .join(Some(
            Join::inner("users", "task_association_associated_id", "user_id")
                .from_table("task_associations")
                .filter(col("first_name").in_values(&["Test", "Nobody"]))
                .columns(["last_name"]),
        ))
        .filter(col("task_name").in_values(&["Write", "Review", "Plan"]))
        .filter(col("task_creator_id").eq(ann))
        .filter_group(or(&[
            col("task_name").eq("Write"),
            col("task_name").like("Rev%"),
        ]))
        .order_by(vec!["task_name".to_string()])
}

#[tokio::test]
async fn every_value_reaches_its_own_placeholder_across_subqueries_joins_and_filters() {
    let app = TestApp::new().await;
    let state = &app.state;
    let ann = app.user().await;
    let bob = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let beta = project(&app, "Beta").await;
    Update::new("users", state)
        .set("first_name", "Bob".to_string())
        .filter(col("user_id").eq(bob))
        .execute()
        .await
        .unwrap();

    // Write and Review pass every filter. Each of the others fails one.
    for (name, creator, collaborator, projects) in [
        ("Write", ann, ann, vec![alpha, beta]),
        ("Review", ann, ann, vec![beta]),
        ("Plan", ann, ann, vec![alpha]),
        ("Write", bob, ann, vec![alpha]),
        ("Review", ann, bob, vec![alpha]),
        ("Draft", ann, ann, vec![alpha]),
    ] {
        let task_id = task(&app, name, creator).await;
        put(&app, task_id, collaborator, "user", None).await;
        for project_id in projects {
            put(&app, task_id, project_id, "project", None).await;
        }
    }

    let rows = with_values_everywhere(state, ann)
        .fetch_all::<(String, String, i64, i64)>()
        .await
        .unwrap();
    assert_eq!(
        rows,
        [
            ("Review".to_string(), "User".to_string(), 0, 1),
            ("Write".to_string(), "User".to_string(), 1, 1),
        ]
    );

    let one = with_values_everywhere(state, ann)
        .filter(col("task_name").ne("Review"))
        .fetch_one::<(String, String, i64, i64)>()
        .await
        .unwrap();
    assert_eq!(one, ("Write".to_string(), "User".to_string(), 1, 1));

    let exists = |name: &'static str| async move {
        with_values_everywhere(state, ann)
            .filter(col("task_name").eq(name))
            .exists()
            .await
            .unwrap()
    };
    assert!(exists("Review").await);
    assert!(!exists("Plan").await);
}

#[tokio::test]
async fn an_update_through_a_join_binds_what_it_sets_before_what_it_filters_on() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let alpha = project(&app, "Alpha").await;
    let beta = project(&app, "Beta").await;
    for (name, project_id) in [("Write", alpha), ("Review", beta), ("Plan", alpha)] {
        let task_id = task(&app, name, ann).await;
        put(&app, task_id, project_id, "project", None).await;
    }

    Update::new("tasks", &app.state)
        .set("task_name", "Renamed".to_string())
        .join(
            Join::inner("task_associations", "task_id", "task_association_task_id")
                .filter(col("task_association_associated_id").eq(alpha)),
        )
        .filter(col("task_name").eq("Write"))
        .execute()
        .await
        .unwrap();

    let names = by_name(&app.state).fetch_all::<(String,)>().await.unwrap();
    let names: Vec<String> = names.into_iter().map(|(name,)| name).collect();
    assert_eq!(names, named(&["Plan", "Renamed", "Review"]));
}

/// What `exists` says, and whether the select returns a row.
async fn answers(select: Select<'_>) -> (bool, bool) {
    let rows = select.fetch_all::<(String,)>().await.unwrap();

    (select.exists().await.unwrap(), !rows.is_empty())
}

#[tokio::test]
async fn exists_answers_for_the_rows_the_select_returns() {
    let app = TestApp::new().await;
    let state = &app.state;
    task(&app, "Write", app.user().await).await;

    assert_eq!(answers(by_name(state)).await, (true, true));
    assert_eq!(answers(by_name(state).filter_expression("1 = 0")).await, (false, false));
    assert_eq!(
        answers(by_name(state).filter(col("task_name").eq("Write")).filter_expression("1 = 1"))
            .await,
        (true, true)
    );
    assert_eq!(
        answers(by_name(state).filter(col("task_name").eq("Review")).filter_expression("1 = 1"))
            .await,
        (false, false)
    );
}

/// The tasks named in `left` with their id, and the ones in `right` with the
/// time they were made. Both sides give the name.
fn two_sides<'a>(
    state: &'a AppState,
    left: &[&'static str],
    right: &[&'static str],
) -> Select<'a> {
    Select::new("tasks", state)
        .columns(["task_id", "task_name"])
        .filter(col("task_name").in_values(left))
        .union_all(
            Select::new("tasks", state)
                .columns(["task_name", "task_created"])
                .filter(col("task_name").in_values(right)),
        )
        .order_by(vec!["task_name".to_string()])
}

async fn names_of(select: Select<'_>) -> Vec<String> {
    select
        .fetch_all::<(Option<Uuid>, String)>()
        .await
        .unwrap()
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

#[tokio::test]
async fn a_side_of_a_union_gets_null_for_the_columns_only_the_other_side_has() {
    let app = TestApp::new().await;
    let ann = app.user().await;
    let write = task(&app, "Write", ann).await;
    task(&app, "Review", ann).await;

    let rows = two_sides(&app.state, &["Write"], &["Review"])
        .fetch_all::<JsonRow>()
        .await
        .unwrap();

    let columns = |row: &JsonRow| -> Vec<String> {
        row.as_object().unwrap().keys().cloned().collect()
    };
    let mut expected = named(&["task_id", "task_name", "task_created"]);
    expected.sort();

    assert_eq!(rows.len(), 2);
    for row in &rows {
        let mut columns = columns(row);
        columns.sort();
        assert_eq!(columns, expected);
    }

    let (review, written) = (&rows[0], &rows[1]);
    assert_eq!(review["task_name"], json!("Review"));
    assert_eq!(review["task_id"], Value::Null);
    assert!(review["task_created"].is_string());

    assert_eq!(written["task_name"], json!("Write"));
    assert_eq!(written["task_id"], json!(write.to_string()));
    assert_eq!(written["task_created"], Value::Null);
}

#[tokio::test]
async fn the_filters_of_a_union_stay_on_their_own_side() {
    let app = TestApp::new().await;
    let state = &app.state;
    let ann = app.user().await;
    let bob = app.user().await;
    for (name, creator) in [("Write", ann), ("Review", ann), ("Plan", bob), ("Draft", bob)] {
        task(&app, name, creator).await;
    }

    let union = Select::new("tasks", state)
        .columns(["task_id", "task_name"])
        .filter(col("task_creator_id").eq(ann))
        .filter_group(or(&[
            col("task_name").eq("Write"),
            col("task_name").eq("Plan"),
        ]))
        .union_all(
            Select::new("tasks", state)
                .columns(["task_name"])
                .filter_group(or(&[
                    col("task_name").eq("Review"),
                    col("task_name").eq("Draft"),
                ]))
                .filter(col("task_creator_id").eq(bob)),
        )
        .order_by(vec!["task_name".to_string()]);

    assert_eq!(names_of(union).await, named(&["Draft", "Write"]));
}

#[tokio::test]
async fn order_limit_offset_and_expressions_apply_to_the_rows_of_both_sides_together() {
    let app = TestApp::new().await;
    let state = &app.state;
    let ann = app.user().await;
    for name in ["A", "B", "C", "D", "Other"] {
        task(&app, name, ann).await;
    }
    let union = || two_sides(state, &["B", "D"], &["A", "C"]);

    assert_eq!(names_of(union()).await, named(&["A", "B", "C", "D"]));
    assert_eq!(names_of(union().order(Order::Desc)).await, named(&["D", "C", "B", "A"]));
    assert_eq!(names_of(union().limit(2).offset(1)).await, named(&["B", "C"]));

    let counted = union()
        .expression("count(*) OVER()", "total_count")
        .limit(1)
        .fetch_all::<JsonRow>()
        .await
        .unwrap();
    assert_eq!(counted.len(), 1);
    assert_eq!(counted[0]["task_name"], json!("A"));
    assert_eq!(counted[0]["total_count"], json!(4));
}

#[tokio::test]
async fn exists_on_a_union_is_true_when_either_side_has_a_row() {
    let app = TestApp::new().await;
    let state = &app.state;
    let ann = app.user().await;
    let bob = app.user().await;
    task(&app, "Write", ann).await;
    task(&app, "Review", bob).await;

    let either = |left: &'static str, by: Uuid, right: &'static str| async move {
        Select::new("tasks", state)
            .columns(["task_id", "task_name"])
            .filter(col("task_name").eq(left))
            .filter(col("task_creator_id").eq(by))
            .union_all(
                Select::new("tasks", state)
                    .columns(["task_name"])
                    .filter(col("task_name").eq(right)),
            )
            .exists()
            .await
            .unwrap()
    };

    assert!(either("Write", ann, "Nothing").await);
    assert!(either("Nothing", ann, "Review").await);
    assert!(either("Write", ann, "Review").await);
    assert!(!either("Write", bob, "Nothing").await);
    assert!(!either("Nothing", ann, "Nothing").await);
}

#[tokio::test]
async fn a_union_refuses_what_it_would_otherwise_leave_out() {
    let app = TestApp::new().await;
    let state = &app.state;
    let side = || Select::new("tasks", state).columns(["task_name"]);
    let by = |table: Option<&str>| OrderBy {
        column: "task_name".to_string(),
        table: table.map(str::to_string),
        order: Order::Desc,
        collation: None,
    };
    let ordered = || side().order_by(vec!["task_name".to_string()]);

    let message = "A union is ordered with order_by only";
    for (what, union) in [
        ("order_bys", side().order_bys(vec![by(None)]).union_all(side())),
        ("order_by_table", ordered().order_by_table("tasks".to_string()).union_all(side())),
    ] {
        refused(union.fetch_all::<JsonRow>().await, message, what);
        refused(union.fetch_one::<JsonRow>().await, message, what);
        refused(union.exists().await, message, what);
    }

    let message = "Order, limit, offset and expressions belong on the first select of a union";
    for (what, other) in [
        ("limit", side().limit(1)),
        ("the default limit, asked for", side().limit(10)),
        ("offset", side().offset(1)),
        ("order_by", ordered()),
        ("order_bys", side().order_bys(vec![by(Some("tasks"))])),
        ("expression", side().expression("1", "one")),
    ] {
        let union = ordered().limit(5).offset(0).expression("1", "one").union_all(other);

        refused(union.fetch_all::<JsonRow>().await, message, what);
        refused(union.fetch_one::<JsonRow>().await, message, what);
        refused(union.exists().await, message, what);
    }

    let nested = side().union_all(side().union_all(side()));
    refused(nested.fetch_all::<JsonRow>().await, "A union has two sides", "a third side");
    refused(nested.exists().await, "A union has two sides", "a third side");
}

#[tokio::test]
async fn a_union_needs_explicit_columns_on_both_sides() {
    let app = TestApp::new().await;
    let state = &app.state;
    let with_columns = || Select::new("tasks", state).columns(["task_name"]);
    let without = || Select::new("tasks", state);
    let message = "Both sides of a union need explicit columns";

    for (what, union) in [
        ("left", without().union_all(with_columns())),
        ("right", with_columns().union_all(without())),
        ("both", without().union_all(without())),
    ] {
        refused(union.fetch_all::<JsonRow>().await, message, what);
        refused(union.fetch_one::<JsonRow>().await, message, what);
        refused(union.exists().await, message, what);
    }
}

#[tokio::test]
async fn a_union_refuses_a_join_or_a_subquery_on_either_side() {
    let app = TestApp::new().await;
    let state = &app.state;
    let plain = || Select::new("tasks", state).columns(["task_name"]);
    let joined = || {
        plain().join(Some(Join::left("task_associations", "task_id", "task_association_task_id")))
    };
    let counting = || {
        plain().subquery(
            Subquery::count("task_associations", "task_id", "task_association_task_id"),
            "links",
        )
    };
    let message = "Joins and subqueries are not supported in a union";

    for (what, union) in [
        ("join on the left", joined().union_all(plain())),
        ("join on the right", plain().union_all(joined())),
        ("subquery on the left", counting().union_all(plain())),
        ("subquery on the right", plain().union_all(counting())),
    ] {
        refused(union.fetch_all::<JsonRow>().await, message, what);
        refused(union.fetch_one::<JsonRow>().await, message, what);
        refused(union.exists().await, message, what);
    }
}
