// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{web, Scope};

mod projects;

// Export documents hold every task and comment of a project, which the default
// 2 MB JSON limit is too small for.
const MAX_IMPORT_SIZE: usize = 100 * 1024 * 1024;

pub fn import_router() -> Scope {
    web::scope("/import")
        .app_data(web::JsonConfig::default().limit(MAX_IMPORT_SIZE))
        .service(projects::import_project)
}
