// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{get, web::Data, HttpResponse};
use laterite_core::{auth::SsoProvider, AppState};
use serde_json::json;

/// Unauthenticated: the sign-in page needs this before a user has a token.
#[get("providers")]
pub async fn get_providers(state: Data<AppState>) -> HttpResponse {
    let providers = SsoProvider::ALL
        .into_iter()
        .filter(|provider| provider.enabled(&state))
        .map(|provider| provider.as_str())
        .collect::<Vec<&str>>();

    HttpResponse::Ok().json(json!({ "providers": providers }))
}
