// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod assignee;
pub mod associations;
pub mod collaborators;
pub mod events;
mod group;
pub mod sections;
pub mod stats;
pub mod tasks;

pub use events::task_events_router;
pub use group::task_group_router;
pub use sections::task_sections_router;
pub use stats::task_stats_router;
pub use tasks::tasks_router;
