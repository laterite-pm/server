// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{web, Scope};

mod projects;
mod tasks;

pub fn export_router() -> Scope {
    web::scope("/export")
        .service(projects::export_project)
        .service(tasks::export_task)
}
