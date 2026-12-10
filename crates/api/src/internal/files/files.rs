// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use actix_web::{
    get, patch,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use serde::Deserialize;
use sqlx::FromRow;
use uuid::Uuid;

use laterite_core::database::tables::{Files, Table};
use laterite_core::{
    actor::Actor,
    database::{
        query::{col, or, Join, Order, Select, Update},
        query_v1::JsonRow,
    },
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        files::ensure_file_permission,
        tasks::get_task_permission_associated_ids,
        users::has_permissions,
    },
    storage::{create_authenticated_image_urls, create_authenticated_upload_url},
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;

#[derive(FromRow)]
struct VariantRow {
    variant_media_id: Uuid,
    variant_id: Uuid,
    variant_label: String,
}

#[derive(FromRow)]
struct VariantDetailRow {
    variant_label: String,
    variant_mime_type: String,
    variant_width: i32,
    variant_height: i32,
    variant_size: i64,
}

fn select_files<'a>(state: &'a Data<AppState>) -> Select<'a> {
    Select::new("files", state)
        .columns([
            "file_id",
            "file_name",
            "file_type",
            "file_user_id",
            "file_created",
        ])
        .join(Some(
            Join::left("file_uploads", "file_id", "upload_file_id").columns([
                "upload_hash",
                "upload_mime_type",
                "upload_size",
            ]),
        ))
        .join(Some(
            Join::left("media", "file_id", "media_file_id").columns([
                "media_type",
                "media_duration",
                "media_size",
                "media_blurhash",
            ]),
        ))
        .join(Some(
            Join::left("notes", "file_id", "note_id").columns(["note_size"]),
        ))
        .join(Some(
            Join::left("users", "file_user_id", "user_id").columns(["first_name", "last_name"]),
        ))
}

/// Inserts `urls` onto every row: `{ download }` for a stored upload, or a
/// `variant label → authenticated URL` map when the file has media variants.
async fn attach_urls(state: &Data<AppState>, rows: &mut [JsonRow]) -> Result<(), LateriteError> {
    let file_ids: Vec<Uuid> = rows
        .iter()
        .filter_map(|row| row.0.get("file_id")?.as_str()?.parse().ok())
        .collect();
    if file_ids.is_empty() {
        return Ok(());
    }

    let variants = Select::new("media_variants", state)
        .columns(["variant_media_id", "variant_id", "variant_label"])
        .filter(col("variant_media_id").in_values(&file_ids))
        .limit(1000) // TODO: rows past this limit silently get no urls
        .fetch_all::<VariantRow>()
        .await?;

    let mut variants_by_file: HashMap<Uuid, Vec<(String, Uuid)>> = HashMap::new();
    for v in variants {
        variants_by_file
            .entry(v.variant_media_id)
            .or_default()
            .push((v.variant_label, v.variant_id));
    }

    for row in rows {
        let Some(obj) = row.0.as_object_mut() else {
            continue;
        };
        let Some(file_id) = obj
            .get("file_id")
            .and_then(|id| id.as_str()?.parse::<Uuid>().ok())
        else {
            continue;
        };

        if obj.get("upload_hash").is_some_and(|hash| hash.is_string()) {
            let url = create_authenticated_upload_url(&state.auth_keys.encoding_key, file_id)?;
            obj.insert("urls".to_string(), serde_json::json!({ "download": url }));
        } else if let Some(variants) = variants_by_file.get(&file_id) {
            let urls =
                create_authenticated_image_urls(&state.auth_keys.encoding_key, file_id, variants)?;
            obj.insert("urls".to_string(), serde_json::to_value(urls).unwrap());
        }
    }

    Ok(())
}

#[get("")]
pub async fn get_file(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let file_id = path.into_inner();

    if let Err(e) = ensure_file_permission(&state, user_id, file_id, "read").await {
        return match e.error.as_str() {
            "row-not-found" => HttpResponse::NotFound().json(LateriteError {
                message: format!("File with ID '{file_id}' does not exist"),
                error: "file-not-found".to_string(),
            }),
            _ => e.error_response(),
        };
    }

    let mut row = match select_files(&state)
        .filter(col("file_id").eq(file_id))
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(row) => row,
        Err(e) if e.error == "row-not-found" => {
            return HttpResponse::NotFound().json(LateriteError {
                message: format!("File with ID '{file_id}' does not exist"),
                error: "file-not-found".to_string(),
            })
        }
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };

    if let Err(e) = attach_urls(&state, std::slice::from_mut(&mut row)).await {
        return HttpResponse::InternalServerError().json(e);
    }

    let variants = match Select::new("media_variants", &state)
        .columns([
            "variant_label",
            "variant_mime_type",
            "variant_width",
            "variant_height",
            "variant_size",
        ])
        .filter(col("variant_media_id").eq(file_id))
        .fetch_all::<VariantDetailRow>()
        .await
    {
        Ok(variants) => variants,
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };

    let variants: serde_json::Map<String, serde_json::Value> = variants
        .into_iter()
        .map(|v| {
            (
                v.variant_label,
                serde_json::json!({
                    "mime_type": v.variant_mime_type,
                    "width": v.variant_width,
                    "height": v.variant_height,
                    "size": v.variant_size,
                }),
            )
        })
        .collect();

    if !variants.is_empty() {
        if let Some(obj) = row.0.as_object_mut() {
            obj.insert("variants".to_string(), serde_json::Value::Object(variants));
        }
    }

    HttpResponse::Ok().json(row)
}

#[derive(Deserialize)]
struct FilesParams {
    associated_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    order: Option<Order>,
    #[serde(default)]
    order_by: Columns,
    search: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_files(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<FilesParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let order_by = params.order_by.checked(Files::COLUMNS)?;

    let mut query = select_files(&state)
        .order_by(order_by)
        .order(params.order)
        .limit(params.limit)
        .offset(params.offset);

    if let Some(associated_id) = params.associated_id {
        let parent_filter = match params.parent_id {
            Some(parent_id) => col("file_association_parent_id").eq(parent_id),
            None => col("file_association_parent_id").is_null(),
        };

        let association_join =
            Join::inner("file_associations", "file_id", "file_association_file_id")
                .columns(["file_association_id"])
                .filter(parent_filter);

        // Also surface files attached to tasks that are attached to this id if it's a project
        let task_bridge_join = Join::left(
            "task_associations",
            "file_association_associated_id",
            "task_association_task_id",
        )
        .from_table("file_associations")
        .filter(col("task_association_type").eq("project"));

        query = query
            .join(Some(association_join))
            .join(Some(task_bridge_join))
            .filter_group(or(&[
                col("file_association_associated_id")
                    .table("file_associations")
                    .eq(associated_id),
                col("task_association_associated_id")
                    .table("task_associations")
                    .eq(associated_id),
            ]));

        // Without the read permission a user only sees the files they created
        // themselves. associated_id is a project or a task; for a task, grants on
        // its projects count too (for a project the helper just returns the id).
        let resource_ids = match get_task_permission_associated_ids(&state, associated_id).await {
            Ok(ids) => ids,
            Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
        };

        let can_read_all =
            match has_permissions(user_id, &resource_ids, &["files:read"], &state).await {
                Ok(v) => v,
                Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
            };

        if !can_read_all {
            query = query.filter(col("file_user_id").eq(user_id));
        }
    } else {
        // No associated_id: list the requesting user's own files
        query = query.filter(col("file_user_id").eq(user_id));
    }

    if let Some(search) = params.search.as_deref().filter(|s| !s.is_empty()) {
        query = query.filter(col("file_name").ilike(format!("%{search}%")));
    }

    let mut rows = match query.fetch_all::<JsonRow>().await {
        Ok(rows) => rows,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    if let Err(e) = attach_urls(&state, &mut rows).await {
        return Ok(HttpResponse::InternalServerError().json(e));
    }

    Ok(HttpResponse::Ok().json(rows))
}

#[derive(Deserialize)]
pub struct SetFileParentBody {
    association_id: i32,
    parent_id: Option<Uuid>,
}

#[patch("parent")]
pub async fn set_file_parent(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<SetFileParentBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    let file_id = path.into_inner();

    if let Err(e) = ensure_file_permission(&state, user_id, file_id, "update").await {
        return match e.error.as_str() {
            "row-not-found" => HttpResponse::NotFound().json(LateriteError {
                message: format!("File with ID '{file_id}' does not exist"),
                error: "file-not-found".to_string(),
            }),
            _ => e.error_response(),
        };
    }

    if let Err(e) = Update::new("file_associations", &state)
        .set("file_association_parent_id", body.parent_id)
        .filter(col("file_association_file_id").eq(file_id))
        .filter(col("file_association_id").eq(body.association_id))
        .execute()
        .await
    {
        return HttpResponse::InternalServerError().json(e);
    }

    let activity_log = CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "set-parent".to_string(),
        log_entity_id: file_id,
        log_associated_id: None,
        log_meta: Some(
            serde_json::json!({ "parent_id": body.parent_id, "association_id": body.association_id }),
        ),
        log_user_id: actor,
    };

    if let Err(e) = activity_log.insert(&state).await {
        return HttpResponse::InternalServerError().json(e);
    }

    HttpResponse::NoContent().finish()
}
