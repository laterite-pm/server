// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

pub const UUID_COLUMNS: [&str; 36] = [
    "job_id",
    "media_file_id",
    "variant_id",
    "variant_media_id",
    "event_association_associated_id",
    "event_association_event_id",
    "event_id",
    "log_entity_id",
    "log_associated_id",
    "user_id",
    "task_id",
    "project_id",
    "check_file_id",
    "client_id",
    "file_association_associated_id",
    "file_association_file_id",
    "file_association_parent_id",
    "file_id",
    "file_user_id",
    "upload_file_id",
    "pin_associated_id",
    "pin_user_id",
    "task_association_associated_id",
    "task_association_section_id",
    "task_association_task_id",
    "section_associated_id",
    "section_id",
    "log_user_id",
    "comment_associated_id",
    "directory_id",
    "directory_associated_id",
    "directory_parent_id",
    "invite_associated_id",
    "invite_user_id",
    "invite_invited_by",
    "invite_token",
];

pub fn is_uuid_column(column: &str) -> bool {
    UUID_COLUMNS.contains(&column)
}

pub const JSONB_COLUMNS: [&str; 6] = [
    "task_description",
    "project_description",
    "event_description",
    "log_meta",
    "job_payload",
    "invite_meta",
];

pub fn is_jsonb_column(column: &str) -> bool {
    JSONB_COLUMNS.contains(&column)
}
