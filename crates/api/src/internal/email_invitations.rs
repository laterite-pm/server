// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    delete, post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use laterite_core::{
    entities::email_invitations,
    risk::{self, RiskEvent, RiskEventType, RiskSubject},
    AppState,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{error::ErrorResponse, web_auth::get_user_id};

pub fn email_invitations_router() -> Scope {
    web::scope("/email-invitations")
        .service(create_email_invitation)
        .service(validate)
        .service(accept)
        .service(resend)
        .service(cancel)
}

#[post("validate")]
async fn validate(
    state: Data<AppState>,
    body: web::Json<email_invitations::ValidateEmailInvitationData>,
) -> HttpResponse {
    match email_invitations::validate_email_invitation(&state, &body.token).await {
        Ok(email) => HttpResponse::Ok().json(json!({ "email": email })),
        Err(e) => match e.error.as_str() {
            "invalid-invitation" => HttpResponse::BadRequest().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[post("accept")]
async fn accept(
    state: Data<AppState>,
    body: web::Json<email_invitations::AcceptEmailInvitationData>,
) -> HttpResponse {
    match email_invitations::accept_email_invitation(&state, &body).await {
        Ok(user_id) => HttpResponse::Created().json(json!({ "user_id": user_id })),
        Err(e) => match e.error.as_str() {
            "invalid-invitation" | "invalid-registration" => HttpResponse::BadRequest().json(e),
            "registration-conflict" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}

#[post("create")]
pub async fn create_email_invitation(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<email_invitations::CreateEmailInvitationData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = risk::ensure_allowed(&state, RiskSubject::User(user_id)).await {
        return e.error_response();
    }

    match email_invitations::create_email_invitation(&state, &body, user_id).await {
        Ok(invitation) => {
            RiskEvent {
                event_type: RiskEventType::InviteSent,
                user_id: Some(user_id),
                ip: None,
                resource_id: Some(invitation.email_invitation_id),
                meta: Some(json!({
                    "association_type": body.association_type,
                    "associated_id": body.associated_id,
                })),
            }
            .record(&state)
            .await;

            HttpResponse::Created().json(invitation)
        }
        Err(e) => match e.error.as_str() {
            "invalid-email" | "invalid-association" => HttpResponse::BadRequest().json(e),
            "role-not-found" | "project-not-found" => HttpResponse::NotFound().json(e),
            "role-not-applicable" => HttpResponse::UnprocessableEntity().json(e),
            _ => e.error_response(),
        },
    }
}

#[derive(Deserialize)]
struct EmailInvitationParams {
    email_invitation_id: Uuid,
}

#[post("{email_invitation_id}/resend")]
async fn resend(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<EmailInvitationParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = risk::ensure_allowed(&state, RiskSubject::User(user_id)).await {
        return e.error_response();
    }

    match email_invitations::resend_email_invitation(&state, path.email_invitation_id, user_id)
        .await
    {
        Ok(invitation) => {
            RiskEvent {
                event_type: RiskEventType::InviteSent,
                user_id: Some(user_id),
                ip: None,
                resource_id: Some(path.email_invitation_id),
                meta: None,
            }
            .record(&state)
            .await;

            HttpResponse::Ok().json(invitation)
        }
        Err(e) => match e.error.as_str() {
            "invitation-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    }
}

#[delete("{email_invitation_id}")]
async fn cancel(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<EmailInvitationParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match email_invitations::cancel_email_invitation(&state, path.email_invitation_id, user_id)
        .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "invitation-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    }
}
