// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

/// The subject a stat is counted for. A user's tasks are the ones assigned to them.
#[derive(Clone, Copy, Debug)]
pub enum StatsScope {
    User(Uuid),
    Project(Uuid),
}

impl StatsScope {
    pub(crate) fn id(&self) -> Uuid {
        match self {
            StatsScope::User(id) | StatsScope::Project(id) => *id,
        }
    }

    pub(crate) fn task_association_type(&self) -> &'static str {
        match self {
            StatsScope::User(_) => "assignee",
            StatsScope::Project(_) => "project",
        }
    }
}
