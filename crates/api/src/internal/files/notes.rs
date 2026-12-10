// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    delete, get, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use laterite_core::database::tables::{Files, Table};
use laterite_core::{
    database::{
        query::{col, Join, Order, Select},
        query_v1::JsonRow,
    },
    entities::{
        files::{
            self, ensure_file_permission, file_permission_resource_ids, CreateNoteData,
            NoteAssociationType, UpdateNoteData,
        },
        users::has_permissions,
    },
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};

pub fn notes_router() -> Scope {
    web::scope("notes")
        .service(get_notes)
        .service(create_note)
        .service(get_note)
        .service(update_note)
        .service(delete_note)
}

#[derive(Deserialize)]
struct NotesParams {
    associated_id: Uuid,
    association_type: NoteAssociationType,
    search: Option<String>,
    order: Option<Order>,
    #[serde(default)]
    order_by: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_notes(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<NotesParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let resource_ids = match file_permission_resource_ids(
        &state,
        &params.association_type,
        params.associated_id,
    )
    .await
    {
        Ok(ids) => ids,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    // Without the read permission a user only sees the notes they created themselves.
    let can_read_all = match has_permissions(user_id, &resource_ids, &["files:read"], &state).await
    {
        Ok(v) => v,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    let order_by = params.order_by.checked(Files::COLUMNS)?;

    let mut query = Select::new("files", &state)
        .columns(["file_id", "file_name", "file_user_id", "file_created"])
        .join(Some(
            Join::inner("notes", "file_id", "note_id").columns(["note_preview", "note_size"]),
        ))
        .join(Some(
            Join::inner("file_associations", "file_id", "file_association_file_id")
                .columns(["file_association_id"])
                .filter(col("file_association_associated_id").eq(params.associated_id))
                .filter(col("file_association_type").eq(params.association_type.as_str())),
        ))
        .order_by(order_by)
        .order(params.order)
        .limit(params.limit)
        .offset(params.offset);

    if !can_read_all {
        query = query.filter(col("file_user_id").eq(user_id));
    }

    if let Some(search) = params.search.as_deref().filter(|s| !s.is_empty()) {
        query = query.filter(col("file_name").ilike(format!("%{search}%")));
    }

    Ok(match query.fetch_all::<JsonRow>().await {
        Ok(rows) => HttpResponse::Ok().json(rows),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[get("{file_id}")]
pub async fn get_note(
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
                message: format!("Note with ID '{file_id}' does not exist"),
                error: "note-not-found".to_string(),
            }),
            _ => e.error_response(),
        };
    }

    match Select::new("files", &state)
        .columns(["file_id", "file_name", "file_user_id", "file_created"])
        .join(Some(Join::inner("notes", "file_id", "note_id").columns([
            "note_content",
            "note_preview",
            "note_size",
        ])))
        .filter(col("file_id").eq(file_id))
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(row) => HttpResponse::Ok().json(row),
        Err(e) if e.error == "row-not-found" => HttpResponse::NotFound().json(LateriteError {
            message: format!("Note with ID '{file_id}' does not exist"),
            error: "note-not-found".to_string(),
        }),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[post("create")]
pub async fn create_note(
    state: Data<AppState>,
    req: HttpRequest,
    data: web::Json<CreateNoteData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match files::create_note(&state, &data, user_id).await {
        Ok(file_id) => HttpResponse::Ok().json(json!({"file_id": file_id})),
        Err(e) => e.error_response(),
    }
}

#[put("{file_id}/update")]
pub async fn update_note(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    data: web::Json<UpdateNoteData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let file_id = path.into_inner();

    match files::update_note(&state, file_id, &data, user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "row-not-found" => HttpResponse::NotFound().json(LateriteError {
                message: format!("Note with ID '{file_id}' does not exist"),
                error: "note-not-found".to_string(),
            }),
            "no-data-to-update" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    }
}

#[delete("{file_id}")]
pub async fn delete_note(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let file_id = path.into_inner();

    match files::delete_note(&state, file_id, user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) if e.error == "row-not-found" => HttpResponse::NotFound().json(LateriteError {
            message: format!("Note with ID '{file_id}' does not exist"),
            error: "note-not-found".to_string(),
        }),
        Err(e) => e.error_response(),
    }
}
