// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::UserId};
use actix_web::{
    delete, get,
    http::StatusCode,
    post, put,
    web::{self, Data},
    HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use laterite_core::{
    actor::Actor,
    database::{
        query::{col, Select},
        query_v1::JsonRow,
        tables::{ProjectTemplates, Table},
    },
    entities::{
        templates::{self, TemplateDetails},
        users::ensure_permissions,
    },
    export::{Schedule, Tz},
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

// A template can be imported from an export document, which holds a whole
// project and outgrows the default JSON limit.
const MAX_TEMPLATE_SIZE: usize = 100 * 1024 * 1024;

pub fn templates_router() -> Scope {
    web::scope("/templates")
        .app_data(web::JsonConfig::default().limit(MAX_TEMPLATE_SIZE))
        .service(get_templates)
        .service(create_template)
        .service(import_template)
        .service(template_router())
}

fn template_router() -> Scope {
    web::scope("{template_id}")
        .service(export_template)
        .service(update_template)
        .service(update_template_data)
        .service(delete_template)
        .service(create_project)
}

fn with_status(e: LateriteError) -> LateriteApiError {
    match e.error.as_str() {
        "template-not-found" | "project-not-found" => {
            LateriteApiError::with_status(StatusCode::NOT_FOUND, e)
        }
        "missing-template-name"
        | "missing-project-name"
        | "unsupported-format-version"
        | "invalid-template-document"
        | "invalid-field-config"
        | "missing-start-date"
        | "invalid-relative-date" => LateriteApiError::with_status(StatusCode::BAD_REQUEST, e),
        _ => e.into(),
    }
}

#[derive(Deserialize)]
struct TemplateParams {
    template_id: Uuid,
}

#[derive(Deserialize)]
struct TemplatesQuery {
    search: Option<String>,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
struct CreateTemplateBody {
    project_id: Uuid,
    timezone: Tz,

    #[serde(flatten)]
    details: TemplateDetails,
}

#[derive(Deserialize)]
struct ImportTemplateBody {
    data: Value,

    #[serde(flatten)]
    details: TemplateDetails,
}

#[derive(Deserialize)]
struct UpdateTemplateDataBody {
    project_id: Uuid,
    timezone: Tz,
}

#[derive(Deserialize)]
struct CreateProjectBody {
    name: String,

    #[serde(flatten)]
    schedule: Schedule,
}

#[get("")]
pub async fn get_templates(
    state: Data<AppState>,
    user_id: UserId,
    query: web::Query<TemplatesQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    ensure_permissions(*user_id, &[], &["templates:read"], &state).await?;

    let columns = query.columns.checked(ProjectTemplates::COLUMNS)?;
    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let templates = Select::new("project_templates", &state)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .filter(col("template_name").ilike(pattern))
        .order_by(vec!["template_name".to_string()])
        .fetch_all::<JsonRow>()
        .await?;

    Ok(HttpResponse::Ok().json(templates))
}

#[post("create")]
pub async fn create_template(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<CreateTemplateBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;
    let body = body.into_inner();

    let template_id =
        templates::create_template(&state, body.project_id, body.timezone, body.details, actor)
            .await
            .map_err(with_status)?;

    Ok(HttpResponse::Ok().json(json!({"template_id": template_id})))
}

#[post("import")]
pub async fn import_template(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<ImportTemplateBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;
    let body = body.into_inner();

    let template_id = templates::import_template(&state, body.data, body.details, actor)
        .await
        .map_err(with_status)?;

    Ok(HttpResponse::Ok().json(json!({"template_id": template_id})))
}

#[get("export")]
pub async fn export_template(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<TemplateParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;

    let data = templates::export_template(&state, path.template_id, actor)
        .await
        .map_err(with_status)?;

    Ok(HttpResponse::Ok().json(data))
}

#[put("update")]
pub async fn update_template(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<TemplateDetails>,
    path: web::Path<TemplateParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;

    templates::update_template(&state, path.template_id, body.into_inner(), actor)
        .await
        .map_err(with_status)?;

    Ok(HttpResponse::NoContent().finish())
}

#[put("data")]
pub async fn update_template_data(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<UpdateTemplateDataBody>,
    path: web::Path<TemplateParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;

    templates::update_template_data(
        &state,
        path.template_id,
        body.project_id,
        body.timezone,
        actor,
    )
    .await
    .map_err(with_status)?;

    Ok(HttpResponse::NoContent().finish())
}

#[delete("")]
pub async fn delete_template(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<TemplateParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;

    templates::delete_template(&state, path.template_id, actor)
        .await
        .map_err(with_status)?;

    Ok(HttpResponse::NoContent().finish())
}

#[post("projects")]
pub async fn create_project(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<CreateProjectBody>,
    path: web::Path<TemplateParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = Actor::user(*user_id)?;
    let body = body.into_inner();

    let project_id = templates::create_project_from_template(
        &state,
        path.template_id,
        body.name,
        body.schedule,
        actor,
    )
    .await
    .map_err(with_status)?;

    Ok(HttpResponse::Ok().json(json!({"project_id": project_id})))
}
