// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    database::query::{col, Join, Select},
    entities::resources::{delete_resources, ResourceRow},
    utils::error::LateriteError,
    AppState,
};

/// Deletes the files associated with `owner_ids` that have no association
/// outside of them. Files shared with anything else keep existing; their
/// associations to the owners go when the owners are deleted.
pub async fn delete_owned_files(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    owner_ids: &[Uuid],
) -> Result<usize, LateriteError> {
    if owner_ids.is_empty() {
        return Ok(0);
    }

    let prefix = &state.config.database.table_prefix;

    let mut file_ids: Vec<Uuid> = Select::new("file_associations", state)
        .columns(Vec::<&str>::new())
        .expression(
            format!("{prefix}_file_associations.file_association_file_id"),
            "resource_id",
        )
        .join(Some(
            Join::left(
                "file_associations",
                "file_association_file_id",
                "file_association_file_id",
            )
            .alias("other_owner")
            .columns(Vec::<&str>::new())
            .filter(
                col("file_association_associated_id")
                    .table("other_owner")
                    .not_in(owner_ids),
            ),
        ))
        .filter(
            col("file_association_associated_id")
                .table("file_associations")
                .in_values(owner_ids),
        )
        .filter(col("file_association_id").table("other_owner").is_null())
        .fetch_all_with::<_, ResourceRow>(&mut **tx)
        .await?
        .into_iter()
        .map(|row| row.resource_id)
        .collect();

    file_ids.sort();
    file_ids.dedup();

    delete_resources(tx, state, &file_ids).await?;

    Ok(file_ids.len())
}
