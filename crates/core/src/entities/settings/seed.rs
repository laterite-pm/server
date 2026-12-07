// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use sqlx::{prelude::FromRow, PgConnection};
use uuid::Uuid;

use super::{get_setting, keys::{OrganisationDefaultTheme, ProjectCreatorRole, Setting, Theme}};
use crate::{
    database::query::{col, Insert, Select},
    permissions::project_scoped_permissions,
    utils::error::LateriteError,
    AppState,
};

const ROLE_NAME: &str = "Project Admin";

#[derive(FromRow)]
struct ReturningRole {
    role_id: Uuid,
}

/// Returns the role every project creator is granted. When the setting is unset
/// or points at a role that no longer exists, a project-type "Project Admin" role
/// is created (or reused by name) and stored in the setting first.
pub async fn ensure_project_creator_role(state: &AppState) -> Result<Uuid, LateriteError> {
    if let Some(role_id) = get_setting::<ProjectCreatorRole>(state).await? {
        let exists = Select::new("roles", state)
            .filter(col("role_id").eq(role_id))
            .exists()
            .await?;

        if exists {
            return Ok(role_id);
        }
    }

    let mut tx = state.db_pool.begin().await?;

    let role_id = match find_role_by_name(state).await? {
        Some(role_id) => role_id,
        None => {
            let created = Insert::new("roles", state)
                .set("role_name", ROLE_NAME)
                .set("role_association_type", "project")
                .returning("role_id")
                .fetch_one_with::<_, ReturningRole>(&mut *tx)
                .await;

            match created {
                Ok(role) => {
                    let permissions: Vec<String> = project_scoped_permissions()
                        .into_iter()
                        .flat_map(|(group, perms)| {
                            perms.into_iter().map(move |p| format!("{group}:{p}"))
                        })
                        .collect();

                    let prefix = &state.config.database.table_prefix;
                    let sql = format!(
                        "INSERT INTO {prefix}_role_permissions (role_id, permission) \
                         SELECT $1, unnest($2::text[])"
                    );
                    sqlx::query(&sql)
                        .bind(role.role_id)
                        .bind(&permissions)
                        .execute(&mut *tx)
                        .await?;

                    role.role_id
                }
                // Another request seeded the role between our lookup and insert.
                Err(e) if e.error == "duplicate-association" => {
                    tx.rollback().await?;
                    return match find_role_by_name(state).await? {
                        Some(role_id) => Ok(role_id),
                        None => Err(e),
                    };
                }
                Err(e) => return Err(e),
            }
        }
    };

    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "INSERT INTO {prefix}_settings (setting_key, setting_value) VALUES ($1, $2) \
         ON CONFLICT (setting_key) WHERE setting_associated_id IS NULL \
         DO UPDATE SET setting_value = EXCLUDED.setting_value"
    );
    sqlx::query(&sql)
        .bind(ProjectCreatorRole::KEY)
        .bind(json!(role_id))
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(role_id)
}

/// Stores the organisation's default theme as the theme of a newly created user.
/// Does nothing when no default theme is set.
pub async fn apply_default_theme(
    conn: &mut PgConnection,
    state: &AppState,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    let Some(theme_id) = get_setting::<OrganisationDefaultTheme>(state).await? else {
        return Ok(());
    };

    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "INSERT INTO {prefix}_settings (setting_key, setting_associated_id, setting_value) VALUES ($1, $2, $3)"
    );
    sqlx::query(&sql)
        .bind(Theme::KEY)
        .bind(user_id)
        .bind(json!(theme_id))
        .execute(conn)
        .await?;

    Ok(())
}

async fn find_role_by_name(state: &AppState) -> Result<Option<Uuid>, LateriteError> {
    let rows = Select::new("roles", state)
        .column("role_id")
        .filter(col("role_name").eq(ROLE_NAME))
        .filter(col("role_association_type").eq("project"))
        .filter(col("role_associated_id").is_null())
        .fetch_all::<(Uuid,)>()
        .await?;

    Ok(rows.first().map(|(role_id,)| *role_id))
}
