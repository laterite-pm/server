// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::{
        query::{col, or, Delete, Filter, Insert, Join, Order, OrderBy, Select, Subquery, Update},
        query_v1::JsonRow,
    },
    utils::error::LateriteError,
    AppState,
};
use laterite_testing::TestApp;
use uuid::Uuid;

/// What a request could send where a name is expected.
const NOT_A_NAME: &str = "task_name || (SELECT password FROM lt_users LIMIT 1) AS task_name";

fn refused<T>(result: Result<T, LateriteError>, what: &str) {
    match result {
        Ok(_) => panic!("{what}: ran"),
        Err(e) => assert_eq!(e.error, "invalid-identifier", "{what}: {}", e.message),
    }
}

async fn refused_in_every_way_to_run(select: Select<'_>, what: &str) {
    refused(select.fetch_all::<JsonRow>().await, what);
    refused(select.fetch_one::<JsonRow>().await, what);
    refused(select.exists().await, what);
}

fn tasks(state: &AppState) -> Select<'_> {
    Select::new("tasks", state).columns(["task_id"])
}

fn comments() -> Subquery {
    Subquery::json_agg("comments", "task_id", "comment_associated_id").columns(["comment_id"])
}

async fn task_count(app: &TestApp) -> usize {
    Select::new("tasks", &app.state)
        .column("task_id")
        .limit(1000)
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .len()
}

#[tokio::test]
async fn a_select_refuses_a_name_that_is_not_one() {
    let app = TestApp::new().await;
    let state = &app.state;
    let bad = || NOT_A_NAME.to_string();
    let by = |column: &str, table: Option<&str>, collation: Option<&str>| {
        tasks(state).order_bys(vec![OrderBy {
            column: column.to_string(),
            table: table.map(str::to_string),
            order: Order::Asc,
            collation: collation.map(str::to_string),
        }])
    };
    let by_task_id = || tasks(state).order_by(vec!["task_id".to_string()]);

    let selects = [
        ("table", Select::new(NOT_A_NAME, state)),
        ("columns", Select::new("tasks", state).columns(["task_id", NOT_A_NAME])),
        ("column", Select::new("tasks", state).column(NOT_A_NAME)),
        ("alias", tasks(state).alias(NOT_A_NAME)),
        ("order column", tasks(state).order_by(vec![bad()])),
        ("second order column", tasks(state).order_by(vec!["task_id".to_string(), bad()])),
        ("order table", by_task_id().order_by_table(bad())),
        ("collation", by_task_id().collate(bad())),
        ("column of an order", by(NOT_A_NAME, None, None)),
        ("table of an order", by("task_id", Some(NOT_A_NAME), None)),
        ("collation of an order", by("task_id", None, Some(NOT_A_NAME))),
        ("alias of an expression", tasks(state).expression("1", NOT_A_NAME)),
        ("alias of a subquery", tasks(state).subquery(comments(), NOT_A_NAME)),
        (
            "column of a union",
            Select::new("tasks", state)
                .columns(["task_id", NOT_A_NAME])
                .union_all(tasks(state)),
        ),
    ];

    for (what, select) in selects {
        refused_in_every_way_to_run(select, what).await;
    }

    // `exists` leaves the other side of a union out altogether.
    let what = "column of the other side of a union";
    let other_side = Select::new("tasks", state).columns(["task_id", NOT_A_NAME]);
    let union = tasks(state).union_all(other_side);
    refused(union.fetch_all::<JsonRow>().await, what);
    refused(union.fetch_one::<JsonRow>().await, what);
}

#[tokio::test]
async fn a_join_refuses_a_name_that_is_not_one() {
    let app = TestApp::new().await;
    let state = &app.state;
    let join = || Join::left("task_associations", "task_id", "task_association_task_id");
    let lateral = || Join::left_lateral("task_associations", "task_id", "task_association_task_id");

    let joins = [
        ("table", Join::left(NOT_A_NAME, "task_id", "task_association_task_id")),
        ("from column", Join::inner("task_associations", NOT_A_NAME, "task_association_task_id")),
        ("to column", Join::right("task_associations", "task_id", NOT_A_NAME)),
        ("alias", join().alias(NOT_A_NAME)),
        ("from table", join().from_table(NOT_A_NAME)),
        ("to table", join().to_table(NOT_A_NAME)),
        ("column", join().columns(["task_association_id", NOT_A_NAME])),
        ("order", lateral().order_by(NOT_A_NAME)),
        ("collation", lateral().order_by("task_association_id").collate(NOT_A_NAME)),
        ("filter", join().filter(col(NOT_A_NAME).eq(1))),
    ];

    for (what, join) in joins {
        refused_in_every_way_to_run(tasks(state).join(Some(join.clone())), what).await;

        let in_a_subquery = tasks(state).subquery(comments().join(join.clone()), "comments");
        refused(in_a_subquery.fetch_all::<JsonRow>().await, what);

        let update = Update::new("tasks", state)
            .set("task_name", "Renamed".to_string())
            .join(join)
            .filter(col("task_id").eq(Uuid::new_v4()));
        refused(update.execute().await, what);
    }
}

#[tokio::test]
async fn a_filter_refuses_a_name_that_is_not_one() {
    let app = TestApp::new().await;
    let state = &app.state;

    let filters: [(&str, Filter); 7] = [
        ("column", col(NOT_A_NAME).eq(1)),
        ("lowered column", col(NOT_A_NAME).lower().eq("x".to_string())),
        ("table", col("task_id").table(NOT_A_NAME).is_null()),
        ("compared column", col("task_id").eq_col(NOT_A_NAME)),
        ("column in a list", col("task_id").in_cols(&["task_id", NOT_A_NAME])),
        ("column of a range", col("task_created").between_cols("task_created", NOT_A_NAME)),
        ("compared column with two tables", col("task_id").eq_col("lt_tasks.lt_tasks.task_id")),
    ];

    for (what, filter) in filters {
        refused_in_every_way_to_run(tasks(state).filter(filter.clone()), what).await;
        let group = or(std::slice::from_ref(&filter));
        refused_in_every_way_to_run(tasks(state).filter_group(group), what).await;

        let update = Update::new("tasks", state)
            .set("task_name", "Renamed".to_string())
            .filter(filter.clone());
        refused(update.execute().await, what);
        refused(Delete::new("tasks", state).filter(filter).execute().await, what);
    }
}

#[tokio::test]
async fn a_compared_column_can_name_its_table() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    let itself = Select::new("users", &app.state)
        .column("user_id")
        .filter(col("user_id").eq_col("lt_users.user_id"))
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap();

    assert_eq!(itself, [(user_id,)]);
}

#[tokio::test]
async fn a_subquery_refuses_a_name_that_is_not_one() {
    let app = TestApp::new().await;
    let state = &app.state;

    let subqueries = [
        ("table", Subquery::count(NOT_A_NAME, "task_id", "comment_associated_id")),
        ("from column", Subquery::count("comments", NOT_A_NAME, "comment_associated_id")),
        ("to column", Subquery::count("comments", "task_id", NOT_A_NAME)),
        ("alias", comments().alias(NOT_A_NAME)),
        ("from table", comments().from_table(NOT_A_NAME)),
        ("column", comments().columns(["comment_id", NOT_A_NAME])),
        ("order", comments().order_by(NOT_A_NAME)),
        ("collation", comments().order_by("comment_id").collate(NOT_A_NAME)),
        ("filter", comments().filter(col(NOT_A_NAME).eq(1))),
    ];

    for (what, subquery) in subqueries {
        let select = tasks(state).subquery(subquery, "comments");

        refused(select.fetch_all::<JsonRow>().await, what);
        refused(select.fetch_one::<JsonRow>().await, what);
    }
}

#[tokio::test]
async fn nothing_is_written_under_a_name_that_is_not_one() {
    let app = TestApp::new().await;
    let state = &app.state;
    let named = || "Task".to_string();
    let one_task = || col("task_id").eq(Uuid::new_v4());

    let inserts = [
        ("table", Insert::new(NOT_A_NAME, state).set("task_name", named())),
        ("column", Insert::new("tasks", state).set(NOT_A_NAME, named())),
        ("empty column", Insert::new("tasks", state).set_null::<String>(NOT_A_NAME)),
        (
            "returned column",
            Insert::new("tasks", state)
                .set("task_name", named())
                .returning(NOT_A_NAME),
        ),
        (
            "entity column",
            Insert::new("tasks", state)
                .set("task_name", named())
                .entity_column(NOT_A_NAME),
        ),
    ];
    for (what, insert) in inserts {
        refused(insert.execute().await, what);
        refused(insert.fetch_one::<(Uuid,)>().await, what);
    }

    let updates = [
        ("table", Update::new(NOT_A_NAME, state).set("task_name", named())),
        ("column", Update::new("tasks", state).set(NOT_A_NAME, named())),
        ("emptied column", Update::new("tasks", state).set_null::<String>(NOT_A_NAME)),
        ("column set to an expression", Update::new("tasks", state).set_raw(NOT_A_NAME, "NOW()")),
    ];
    for (what, update) in updates {
        refused(update.filter(one_task()).execute().await, what);
    }

    refused(Delete::new(NOT_A_NAME, state).filter(one_task()).execute().await, "table");

    assert_eq!(task_count(&app).await, 0);
}

#[tokio::test]
async fn lower_compares_the_column_in_lowercase_and_leaves_the_value_alone() {
    let app = TestApp::new().await;
    let (user_id,) = Insert::new("users", &app.state)
        .set("email", "Mixed.Case@Example.Test".to_string())
        .set("first_name", "Test".to_string())
        .set("last_name", "User".to_string())
        .entity_column("user_id")
        .returning("user_id")
        .fetch_one::<(Uuid,)>()
        .await
        .unwrap();
    let found = |filter: Filter| {
        let state = &app.state;
        async move {
            Select::new("users", state)
                .column("user_id")
                .filter(filter)
                .fetch_all::<(Uuid,)>()
                .await
                .unwrap()
        }
    };
    let lowercase = || "mixed.case@example.test".to_string();

    assert!(found(col("email").eq(lowercase())).await.is_empty());
    assert_eq!(found(col("email").lower().eq(lowercase())).await, [(user_id,)]);
    assert_eq!(found(col("email").table("users").lower().eq(lowercase())).await, [(user_id,)]);

    let as_stored = "Mixed.Case@Example.Test".to_string();
    assert!(found(col("email").lower().eq(as_stored)).await.is_empty());
}
