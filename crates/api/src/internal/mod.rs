// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{web, Scope};

mod activity;
mod auth;
mod comments;
mod config;
mod email_invitations;
mod export;
mod files;
mod import;
mod invites;
mod notifications;
mod pages;
mod permissions;
mod pins;
mod planner;
mod projects;
mod roles;
mod settings;
mod status;
mod tasks;
mod templates;
mod users;

pub fn internal_api_router() -> Scope {
    web::scope("/internal")
        .service(auth::auth_router())
        .service(config::config_router())
        .service(projects::projects_router())
        .service(tasks::tasks_router())
        .service(status::statuses_router())
        .service(pins::pins_router())
        .service(users::users_router())
        .service(activity::activity_router())
        .service(files::files_router())
        .service(files::files_router())
        .service(permissions::permissions_router())
        .service(roles::roles_router())
        .service(settings::settings_router())
        .service(planner::planner_router())
        .service(comments::comments_router())
        .service(invites::invites_router())
        .service(email_invitations::email_invitations_router())
        .service(notifications::notifications_router())
        .service(pages::pages_router())
        .service(export::export_router())
        .service(import::import_router())
        .service(templates::templates_router())
}
