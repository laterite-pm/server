// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Rows in `lt_resources`, the shared id space that most entities hang off.

use sqlx::{prelude::FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    database::{
        query::{col, Delete, Select},
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
pub(crate) struct ResourceRow {
    pub resource_id: Uuid,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct DeleteSummary {
    pub projects: usize,
    pub tasks: usize,
    pub files: usize,
    pub comments: usize,
    pub sections: usize,
    pub directories: usize,
    pub events: usize,
}

impl std::ops::AddAssign for DeleteSummary {
    fn add_assign(&mut self, other: Self) {
        self.projects += other.projects;
        self.tasks += other.tasks;
        self.files += other.files;
        self.comments += other.comments;
        self.sections += other.sections;
        self.directories += other.directories;
        self.events += other.events;
    }
}

pub async fn delete_resources(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    resource_ids: &[Uuid],
) -> Result<(), LateriteError> {
    if resource_ids.is_empty() {
        return Ok(());
    }

    Delete::new("resources", state)
        .filter(col("resource_id").in_values(resource_ids))
        .execute_with(&mut **tx)
        .await?;

    Ok(())
}

/// The `id_column` resource ids of the `table` rows whose `owner_column` is
/// one of `owner_ids`. Used for rows that are deleted with their owner but
/// have a resource row of their own, which the owner's cascade leaves behind.
pub async fn owned_resource_ids(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    table: &str,
    id_column: &str,
    owner_column: &str,
    owner_ids: &[Uuid],
) -> Result<Vec<Uuid>, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let rows = Select::new(table, state)
        .columns(Vec::<&str>::new())
        .expression(format!("{prefix}_{table}.{id_column}"), "resource_id")
        .filter(col(owner_column).in_values(owner_ids))
        .fetch_all_with::<_, ResourceRow>(&mut **tx)
        .await?;

    Ok(rows.into_iter().map(|row| row.resource_id).collect())
}
