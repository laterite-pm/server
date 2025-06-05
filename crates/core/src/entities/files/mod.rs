// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod create;
mod delete;
mod directories;
mod images;
mod notes;
mod process;
mod utils;

pub use create::{create_uploaded_file, CreateUploadedFileData};
pub use delete::delete_owned_files;

pub use directories::{create_directory, CreateDirectoryData};
pub use process::{
    process_uploaded_image_job, ORIGINAL_VARIANT_LABEL, PROCESSING_TEMP_VARIANT_LABEL,
};

pub use images::{create_uploaded_image, CreateUploadedImageData};
pub use notes::{
    create_note, delete_note, update_note, CreateNoteData, NoteAssociationType, UpdateNoteData,
};
pub use utils::{ensure_file_permission, file_permission_resource_ids};

pub const FILE_PERMISSIONS: &[&str] = &["read", "create", "update", "delete"];
