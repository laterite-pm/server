// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Rows the tests start from: tasks and the lists they sit in, projects and
//! who is in them, roles and grants.

use laterite_core::database::query::{col, Insert, Select};
use uuid::Uuid;

use crate::TestApp;

impl TestApp {
    /// A task named `name`, made by `creator`. Returns its id.
    pub async fn task(&self, name: &str, creator: Uuid) -> Uuid {
        Insert::new("tasks", &self.state)
            .set("task_name", name.to_string())
            .set("task_creator_id", creator)
            .entity_column("task_id")
            .returning("task_id")
            .fetch_one::<(Uuid,)>()
            .await
            .expect("a task row")
            .0
    }

    /// Puts the task in a list of `associated_id`, a project or a user, as a
    /// row of that `kind`: in `section` when it has one, at `order_key` when
    /// it has one.
    pub async fn associate(
        &self,
        task_id: Uuid,
        associated_id: Uuid,
        kind: &'static str,
        section: Option<Uuid>,
        order_key: Option<&str>,
    ) {
        Insert::new("task_associations", &self.state)
            .set("task_association_task_id", task_id)
            .set("task_association_associated_id", associated_id)
            .set("task_association_type", kind)
            .set("task_association_section_id", section)
            .set("task_association_order_key", order_key.map(str::to_string))
            .execute()
            .await
            .expect("a task association row");
    }

    /// A task named "Task", made by a new user and put in the project's
    /// list. Returns its id.
    pub async fn task_in(&self, project_id: Uuid) -> Uuid {
        let task_id = self.task("Task", self.user().await).await;

        self.associate(task_id, project_id, "project", None, None)
            .await;

        task_id
    }

    /// A section named `name` of the project or user list, at order key
    /// `a0`. Returns its id.
    pub async fn section(&self, associated_id: Uuid, name: &str) -> Uuid {
        Insert::new("task_sections", &self.state)
            .set("section_name", name.to_string())
            .set("section_order_key", "a0")
            .set("section_associated_id", associated_id)
            .entity_column("section_id")
            .returning("section_id")
            .fetch_one::<(Uuid,)>()
            .await
            .expect("a section row")
            .0
    }

    /// How many links the task has, to a project or to a user.
    pub async fn link_count(&self, task_id: Uuid) -> usize {
        Select::new("task_associations", &self.state)
            .column("task_association_id")
            .filter(col("task_association_task_id").eq(task_id))
            .fetch_all::<(i32,)>()
            .await
            .unwrap()
            .len()
    }

    /// Makes `user_id` a collaborator of the project.
    pub async fn collaborator(&self, project_id: Uuid, user_id: Uuid) {
        Insert::new("project_associations", &self.state)
            .set("project_association_associated_id", user_id)
            .set("project_association_project_id", project_id)
            .set("project_association_type", "user")
            .execute()
            .await
            .expect("a project collaborator row");
    }

    /// Whether `user_id` is a collaborator of the project.
    pub async fn is_collaborator(&self, project_id: Uuid, user_id: Uuid) -> bool {
        Select::new("project_associations", &self.state)
            .filter(col("project_association_project_id").eq(project_id))
            .filter(col("project_association_associated_id").eq(user_id))
            .filter(col("project_association_type").eq("user"))
            .exists()
            .await
            .unwrap()
    }

    /// Grants `permission` to the user, on `resource` or everywhere when it
    /// is `None`.
    pub async fn grant(&self, user_id: Uuid, permission: &str, resource: Option<Uuid>) {
        Insert::new("user_permissions", &self.state)
            .set("user_id", user_id)
            .set("permission", permission.to_string())
            .set("resource_id", resource)
            .execute()
            .await
            .expect("a permission row");
    }

    /// A role named `name` with `permissions`, for associations of
    /// `association_type` and bound to the one in `associated_id` when that
    /// is given. Returns its id.
    pub async fn role(
        &self,
        name: &str,
        association_type: Option<&str>,
        associated_id: Option<Uuid>,
        permissions: &[&str],
    ) -> Uuid {
        let role_id = Insert::new("roles", &self.state)
            .set("role_name", name.to_string())
            .set("role_association_type", association_type.map(str::to_string))
            .set("role_associated_id", associated_id)
            .returning("role_id")
            .fetch_one::<(Uuid,)>()
            .await
            .expect("a role row")
            .0;

        for permission in permissions {
            Insert::new("role_permissions", &self.state)
                .set("role_id", role_id)
                .set("permission", permission.to_string())
                .execute()
                .await
                .expect("a role permission row");
        }

        role_id
    }

    /// Has `user_id` hold `role_id`, within `project` when it has one and
    /// everywhere when that is `None`.
    pub async fn holds(&self, user_id: Uuid, role_id: Uuid, project: Option<Uuid>) {
        Insert::new("user_roles", &self.state)
            .set("role_user_id", user_id)
            .set("role_id", role_id)
            .set("role_associated_id", project)
            .execute()
            .await
            .expect("a user role row");
    }

    /// A new user who is a collaborator of the project and holds `role_id`
    /// in it. Returns the user.
    pub async fn member(&self, project_id: Uuid, role_id: Uuid) -> Uuid {
        let user_id = self.user().await;

        self.collaborator(project_id, user_id).await;
        self.holds(user_id, role_id, Some(project_id)).await;

        user_id
    }

    /// Every role the user holds, each with the project it is held in.
    pub async fn roles_of(&self, user_id: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
        let mut roles = Select::new("user_roles", &self.state)
            .columns(["role_id", "role_associated_id"])
            .filter(col("role_user_id").eq(user_id))
            .limit(100)
            .fetch_all::<(Uuid, Option<Uuid>)>()
            .await
            .unwrap();

        roles.sort();
        roles
    }
}
