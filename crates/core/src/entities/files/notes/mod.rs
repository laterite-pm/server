// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

mod create;
mod delete;
mod update;

pub use create::{create_note, CreateNoteData};
pub use delete::delete_note;
pub use update::{update_note, UpdateNoteData};

#[derive(Serialize, Deserialize, Clone, sqlx::Type, Debug)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "varchar", rename_all = "lowercase")]
pub enum NoteAssociationType {
    Project,
    Task,
}

impl NoteAssociationType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Task => "task",
        }
    }
}
