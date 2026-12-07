// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{web, Scope};

use crate::internal::auth::{providers::get_providers, token::token_router, user::user_router};

mod providers;
mod token;
mod user;

pub fn auth_router() -> Scope {
    return web::scope("/auth")
        .service(get_providers)
        .service(token_router())
        .service(user_router());
}
