// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::database::tables::{
    ActivityLog, Comments, Directories, Files, Pages, Pins, PlannerEvents, Projects, Statuses,
    Table, Tasks, UserProfiles, Users,
};
use laterite_testing::TestApp;

/// The name of a table struct with all of its columns, hidden ones included.
fn described<T: Table>() -> (&'static str, Vec<&'static str>) {
    let mut columns: Vec<&str> = T::COLUMNS.iter().chain(T::HIDDEN).copied().collect();
    columns.sort();

    (T::NAME, columns)
}

#[tokio::test]
async fn every_table_struct_has_the_columns_of_its_table() {
    let app = TestApp::new().await;
    let tables = [
        described::<ActivityLog>(),
        described::<Comments>(),
        described::<Directories>(),
        described::<Files>(),
        described::<Pages>(),
        described::<Pins>(),
        described::<PlannerEvents>(),
        described::<Projects>(),
        described::<Statuses>(),
        described::<Tasks>(),
        described::<Users>(),
    ];

    for (name, columns) in tables {
        let in_database: Vec<(String,)> = sqlx::query_as(
            "SELECT column_name::text FROM information_schema.columns \
             WHERE table_name = $1 ORDER BY column_name",
        )
        .bind(format!("lt_{name}"))
        .fetch_all(&app.state.db_pool)
        .await
        .unwrap();
        let in_database: Vec<&str> = in_database.iter().map(|(c,)| c.as_str()).collect();

        assert_eq!(columns, in_database, "{name}");
    }
}

#[test]
fn the_password_of_a_user_is_hidden() {
    assert_eq!(Users::HIDDEN, ["password"]);
    assert!(!Users::COLUMNS.contains(&"password"));
}

#[test]
fn a_profile_holds_only_columns_a_user_has() {
    assert_eq!(UserProfiles::NAME, Users::NAME);
    assert!(UserProfiles::HIDDEN.is_empty());

    for column in UserProfiles::COLUMNS {
        assert!(Users::COLUMNS.contains(column), "{column}");
    }
}
