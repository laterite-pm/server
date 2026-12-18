// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Template documents for exporting entities. Every `key` is the id of the
//! exported row, so ids inside descriptions, page meta and field values
//! already match the keys.

mod date;
mod project;
mod task;

pub use chrono_tz::Tz;
pub(crate) use date::resolve_value;
pub use date::{Schedule, TemplateDate};
pub use project::{export_project, ProjectExport};
pub use task::{export_task, TaskExport};

pub(crate) const FORMAT_VERSION: u32 = 1;
