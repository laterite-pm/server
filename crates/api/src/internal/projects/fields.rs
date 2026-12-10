// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    delete, get, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    database::{
        query::{col, Select, Subquery},
        query_v1::JsonRow,
    },
    entities::fields::{self, options},
    entities::users::ensure_permissions,
    AppState,
};

pub fn project_fields_router() -> Scope {
    web::scope("/fields")
        .service(get_project_fields)
        .service(create_project_field)
        .service(project_field_router())
}

fn project_field_router() -> Scope {
    web::scope("{field_id}")
        .service(update_project_field)
        .service(delete_project_field)
        .service(
            web::scope("/options")
                .service(create_project_field_option)
                .service(update_project_field_option)
                .service(delete_project_field_option),
        )
}

#[derive(Deserialize)]
struct ProjectFieldsParams {
    project_id: Uuid,
}

#[derive(Deserialize)]
struct ProjectFieldParams {
    project_id: Uuid,
    field_id: Uuid,
}

#[derive(Deserialize)]
struct ProjectFieldOptionParams {
    project_id: Uuid,
    field_id: Uuid,
    option_id: Uuid,
}

#[get("")]
pub async fn get_project_fields(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectFieldsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = ensure_permissions(user_id, &[path.project_id], &["fields:read"], &state).await
    {
        return Ok(e.error_response());
    }

    let prefix = &state.config.database.table_prefix;

    let fields = match Select::new("fields", &state)
        .columns(["field_id", "field_name", "field_type", "field_config"])
        .filter(col("field_association_type").eq("project"))
        .filter(col("field_associated_id").eq(path.project_id))
        .order_by(vec!["field_created".to_string()])
        .subquery(
            Subquery::json_agg("field_options", "field_id", "option_field_id")
                .columns([
                    "option_id",
                    "option_name",
                    "option_color",
                    "option_icon",
                    "option_order_key",
                ])
                // By name for a field set to alphabetical order: the CASE is null
                // for every other field, leaving the order key to decide.
                .order_by_expression(format!(
                    "CASE WHEN {prefix}_fields.field_config ->> 'option_order' = 'alphabetical' \
                        THEN lower({prefix}_field_options.option_name) END, \
                    {prefix}_field_options.option_order_key COLLATE \"C\""
                )),
            "options",
        )
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => d,
        Err(e) => return Ok(e.error_response()),
    };

    Ok(HttpResponse::Ok().json(fields))
}

#[post("create")]
pub async fn create_project_field(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<fields::CreateFieldData>,
    path: web::Path<ProjectFieldsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match fields::create_field(&state, "project", &path.project_id, &body, &user_id).await {
        Ok(field_id) => HttpResponse::Ok().json(json!({"field_id": field_id})),
        Err(e) => match e.error.as_str() {
            "invalid-field-config" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[put("update")]
pub async fn update_project_field(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<fields::UpdateFieldData>,
    path: web::Path<ProjectFieldParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match fields::update_field(
        &state,
        &path.field_id,
        "project",
        &path.project_id,
        &user_id,
        &body,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "field-not-found" => HttpResponse::NotFound().json(e),
            "empty-body" | "invalid-field-config" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[delete("")]
pub async fn delete_project_field(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectFieldParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match fields::delete_field(
        &state,
        &path.field_id,
        "project",
        &path.project_id,
        &user_id,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "field-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    })
}

#[post("create")]
pub async fn create_project_field_option(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<options::CreateFieldOptionData>,
    path: web::Path<ProjectFieldParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match options::create_field_option(
        &state,
        "project",
        &path.project_id,
        &path.field_id,
        &body,
        &user_id,
    )
    .await
    {
        Ok(option_id) => HttpResponse::Ok().json(json!({"option_id": option_id})),
        Err(e) => match e.error.as_str() {
            "field-not-found" => HttpResponse::NotFound().json(e),
            "field-options-not-supported" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[put("{option_id}/update")]
pub async fn update_project_field_option(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<options::UpdateFieldOptionData>,
    path: web::Path<ProjectFieldOptionParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match options::update_field_option(
        &state,
        "project",
        &path.project_id,
        &path.field_id,
        &path.option_id,
        &user_id,
        &body,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "field-not-found" | "option-not-found" => HttpResponse::NotFound().json(e),
            "empty-body" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[delete("{option_id}")]
pub async fn delete_project_field_option(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectFieldOptionParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match options::delete_field_option(
        &state,
        "project",
        &path.project_id,
        &path.field_id,
        &path.option_id,
        &user_id,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "field-not-found" | "option-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    })
}
