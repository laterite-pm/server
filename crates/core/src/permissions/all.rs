// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{
    entities::fields::FIELD_PERMISSIONS, entities::files::FILE_PERMISSIONS,
    entities::planner::PLANNER_PERMISSIONS, entities::projects::PROJECT_PERMISSIONS,
    entities::roles::ROLE_PERMISSIONS, entities::settings::SETTING_PERMISSIONS,
    entities::tasks::TASK_PERMISSIONS, entities::templates::TEMPLATE_PERMISSIONS,
    entities::users::USER_PERMISSIONS,
};
use std::sync::LazyLock;

/// All Laterite permissions split by group
pub const SCOPED_PERMISSIONS: &[(&str, &[&str])] = &[
    ("projects", PROJECT_PERMISSIONS),
    ("tasks", TASK_PERMISSIONS),
    ("fields", FIELD_PERMISSIONS),
    ("files", FILE_PERMISSIONS),
    ("users", USER_PERMISSIONS),
    ("roles", ROLE_PERMISSIONS),
    ("settings", SETTING_PERMISSIONS),
    ("planner", PLANNER_PERMISSIONS),
    ("templates", TEMPLATE_PERMISSIONS),
];

// All Laterite permissions in one big vec
pub static ALL_PERMISSIONS: LazyLock<Vec<String>> = LazyLock::new(|| {
    SCOPED_PERMISSIONS
        .iter()
        .flat_map(|(scope, permissions)| permissions.iter().map(move |p| format!("{scope}:{p}")))
        .collect()
});

/// Permissions that can be granted on a project-type role, split by group.
pub fn project_scoped_permissions() -> Vec<(&'static str, Vec<&'static str>)> {
    SCOPED_PERMISSIONS
        .iter()
        .filter(|(group, _)| ["projects", "tasks", "fields", "files", "users", "roles", "planner"].contains(group))
        .map(|(group, perms)| {
            let perms = perms
                .iter()
                .copied()
                // Creating and viewing projects are not relevant for project scoped
                // permissions. A collaborator is automatically allowed to view the project.
                .filter(|perm| *group != "projects" || !["create", "read"].contains(perm))
                // Only permission stuff is relevant in project scope
                .filter(|perm| *group != "users" || !["read", "update", "create", "read-risk", "block"].contains(perm))
                .collect();
            (*group, perms)
        })
        .collect()
}
