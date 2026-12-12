// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Unauthenticated endpoints for what the sign-in page and emails need: the
//! organisation's name and images, and user avatars.

use actix_web::{web, Scope};

mod organisation;
mod users;

pub fn public_api_router() -> Scope {
    web::scope("/public")
        .service(organisation::organisation_router())
        .service(users::users_router())
}
