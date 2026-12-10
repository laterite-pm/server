// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    entities::invites,
    risk::{self, RiskEvent, RiskEventType},
    AppState,
};

use crate::error::ErrorResponse;

pub fn invites_router() -> Scope {
    web::scope("/invites")
        .service(create_invites)
        .service(accept_invite)
}

#[post("create")]
pub async fn create_invites(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<invites::CreateInviteData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) =
        risk::ensure_invite_allowed(&state, user_id, body.invite_user_ids.len()).await
    {
        return e.error_response();
    }

    match invites::create_invites(&state, &body, user_id).await {
        Ok(v) => {
            for invite_id in &v {
                RiskEvent {
                    event_type: RiskEventType::InviteSent,
                    user_id: Some(user_id),
                    ip: None,
                    resource_id: Some(*invite_id),
                    meta: Some(json!({
                        "association_type": body.invite_association_type,
                        "associated_id": body.invite_associated_id,
                    })),
                }
                .record(&state)
                .await;
            }

            HttpResponse::Ok().json(json!({"invite_ids": v}))
        }
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "duplicate-association" => HttpResponse::Conflict().json(e),
            "foreign-key-violation" => HttpResponse::UnprocessableEntity().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[derive(Deserialize)]
struct InviteParams {
    invite_id: Uuid,
}

#[post("{invite_id}/accept")]
pub async fn accept_invite(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<InviteParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match invites::accept_invite(&state, &path.invite_id, &user_id).await {
        Ok(i) => HttpResponse::Ok().json(i),
        Err(e) => match e.error.as_str() {
            "invite-not-found" => HttpResponse::NotFound().json(e),
            "invite-not-pending" | "duplicate-association" => HttpResponse::Conflict().json(e),
            "invite-expired" => HttpResponse::Gone().json(e),
            "unsupported-invite-type" => HttpResponse::UnprocessableEntity().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}
