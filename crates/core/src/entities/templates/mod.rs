// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Project templates: export documents kept in the database, with dates
//! relative to the day a project is created from them.

mod create;
mod delete;
mod instantiate;
mod update;

use serde::Deserialize;

pub use create::{create_template, import_template};
pub use delete::delete_template;
pub use instantiate::{create_project_from_template, export_template};
pub use update::{update_template, update_template_data};

pub const TEMPLATE_PERMISSIONS: &[&str] = &["read", "create", "update", "delete"];

#[derive(Deserialize)]
pub struct TemplateDetails {
    pub template_name: String,
    pub template_description: Option<String>,
    pub template_icon: Option<String>,
    pub template_color: Option<String>,
}
