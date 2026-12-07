// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Unauthenticated endpoints for static assets, such as organisation images
//! referenced from emails and the browser tab, and user avatars.

use actix_web::{web, Scope};

mod organisation;
mod users;

pub fn public_api_router() -> Scope {
    web::scope("/public")
        .service(organisation::organisation_router())
        .service(users::users_router())
}
