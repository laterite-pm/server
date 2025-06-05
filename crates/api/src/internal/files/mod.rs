// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod directories;
mod download;
mod files;
mod notes;
mod uploads;
mod variants;

use actix_web::{web, Scope};
use directories::directories_router;
use download::serve_upload;
use files::{get_file, get_files, set_file_parent};
use notes::notes_router;
use uploads::upload_file_resource;
use variants::serve_media_variant;

pub fn file_router() -> Scope {
    web::scope("{file_id}")
        .service(get_file)
        .service(serve_upload)
        .service(set_file_parent)
}

pub fn files_router() -> Scope {
    web::scope("files")
        .service(get_files)
        .service(serve_media_variant)
        .service(upload_file_resource())
        .service(directories_router())
        .service(notes_router())
        .service(file_router())
}
