// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::{
        query::{col, Delete, Select},
    },
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        files::ensure_file_permission,
    },
    storage::add_storage_usage,
    utils::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct NoteSize {
    note_size: i64,
}

#[derive(FromRow)]
struct FileAssociation {
    file_association_associated_id: Uuid,
}

pub async fn delete_note(
    state: &AppState,
    file_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    ensure_file_permission(state, user_id, file_id, "delete").await?;

    let mut tx = state.db_pool.begin().await?;

    let note = Select::new("notes", state)
        .columns(["note_size"])
        .filter(col("note_id").eq(file_id))
        .fetch_one_with::<_, NoteSize>(&mut *tx)
        .await?;

    let associations = Select::new("file_associations", state)
        .columns(["file_association_associated_id"])
        .filter(col("file_association_file_id").eq(file_id))
        .fetch_all::<FileAssociation>()
        .await?;

    Delete::new("files", state)
        .filter(col("file_id").eq(file_id))
        .execute_with(&mut *tx)
        .await?;

    for association in &associations {
        add_storage_usage(
            &mut tx,
            state,
            association.file_association_associated_id,
            -note.note_size,
        )
        .await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "delete".to_string(),
        log_entity_id: file_id,
        log_associated_id: associations
            .first()
            .map(|a| a.file_association_associated_id),
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
