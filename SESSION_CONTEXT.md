# Session context: Laterite open-source release

Working notes for continuing the release work in a new session. Local only, do not commit.

## Objective

- Get Laterite (`/home/wibo/code/laterite/server` and `/home/wibo/code/laterite/client`) ready for open-source release by working through `server/RELEASE_PLAN.md` one step at a time.
- Next step: **Task sections**, the 5th item under "Authorization gaps".

## Requirements

- Never remove or edit `server/TESTING_PLAN.md`; it stays local and uncommitted. Keep `RELEASE_PLAN.md` unstaged too.
- The user makes the commits. Stage files only when asked, and supply a commit message per step.
- Tests are allowed for this work, but only valuable ones; run them to verify.
- Handlers propagate errors with `?` via `LateriteApiError`, not `match`/`return Ok(e.error_response())` boilerplate.
- Use the query builder (`Select`/`Insert`/`Update`/`Delete`) over raw SQL, and transactions (`execute_with(&mut *tx)`, `insert_with`) for multi-statement writes.
- Client code stays simple: the task sheet reads from the `useTaskSheet()` context, with no prop drilling.
- Tick each item in `RELEASE_PLAN.md` (`- [x]`) when its step is done.
- Readability and simplicity come first. Only abstract when a substantial block is genuinely repeated. Thin wrappers around two or three self-explanatory lines are not wanted.

## Decisions

- Commenting requires both `ensure_task_access` and `tasks:comment`; there is no collaborator bypass.
- Mentioning a non-collaborator in a comment requires `tasks:update`, otherwise the request fails with 403 and no comment is stored.
- Users newly added through a comment mention get a task-scoped `tasks:comment` row in `user_permissions` (`resource_id = task_id`), written with the query builder because `grant_permissions` requires `users:grant-permissions`.
- `delete_task_collaborators` removes that task-scoped grant, in one transaction with the deletes and the activity log.
- Subtasks inherit parent-task collaborators downward only; subtask-only collaborators get no access to the parent.
- `GET /tasks/{id}/collaborators` returns direct and inherited collaborators with an `inherited: bool` field.
- `GET /api/internal/tasks`: omitted/`assignee`/`user` lists are for the signed-in user only (403 plus `AccessDenied` risk event otherwise); `project` needs `ensure_project_access`, filtered to the caller's own collaborations without `tasks:read`; `task` needs `ensure_task_access`; anything else is 400 `invalid-association-type`.
- Grouped task routes use `ensure_group_access` in `group/mod.rs` (project: `ensure_project_access`; assignee: must equal the caller).
- `LateriteApiError::with_status(StatusCode, LateriteError)` lets helpers return `Result<_, LateriteApiError>` and work with `?`.
- Task writes:
  - `create_task` requires `tasks:create`: on the project (plus `project_exists` and `ensure_project_access`), on the parent task's permission resources (plus `task_exists` and `ensure_task_access`), on the caller's own id for `assignee`, or globally when there is no association. Other association pairs return 400 `invalid-association-type`.
  - `set_task_order`: project lists need `ensure_project_access` and `tasks:update`; a user may reorder their own assignee list without `tasks:update`. Lookups and the update are scoped by `task_association_type` (`project`/`assignee`) so the `user` collaborator row is not touched.
  - `set_task_due` needs `tasks:update`; `trash_task` needs `tasks:delete` for both trash and restore.
  - `invalid-order` and `order-key-too-long` map to 400 in `ErrorResponse`.
- Permission helpers: the only shared helper added is `ensure_own_resource(state, owner_id, user_id)` in `users/permissions.rs` (compare ids, record `AccessDenied`, return 403). `ensure_task_permissions`, `ensure_can_add_task_to_project` and `ensure_can_add_subtask` were tried and rejected; call sites keep the explicit `get_task_permission_associated_ids` + `ensure_permissions` pair.

## Work state

### Completed

- `server/RELEASE_PLAN.md` and `client/RELEASE_PLAN.md` written.
- Step 1, comments and mention privilege escalation: server changes plus `crates/core/tests/comments.rs` and `crates/api/tests/comments.rs`.
- Step 2, task list reads: `query_tasks` plus `crates/api/tests/task_reads.rs`.
- Step 3, grouped task list headers: all 10 group endpoints, a third test in `task_reads.rs`, then the `?`/`with_status` refactor.
- Step 4, task writes: core checks, handler error mapping, `crates/api/tests/task_writes.rs`, updates to `crates/core/tests/task_ordering.rs` and `task_links.rs`. Ticked in `RELEASE_PLAN.md`. Appears committed (the files were clean in `git status` afterwards).
- Client: task sheet gated on permissions, `mentionableUsers` on `Editor`/`MentionsPlugin`, "Inherited" collaborator badge (EN/NL), `fields:read` gating that fixed the Activity tab 403, and the `TaskSheetProvider`/`useTaskSheet` refactor in `task-sheet/context.tsx`.

### Uncommitted

The `ensure_own_resource` refactor, six files:

- `crates/core/src/entities/users/permissions.rs` (new helper)
- `crates/core/src/entities/users/mod.rs` (export)
- `crates/core/src/entities/tasks/create.rs`
- `crates/core/src/entities/tasks/set_order.rs`
- `crates/api/src/internal/tasks/tasks.rs`
- `crates/api/src/internal/tasks/group/mod.rs`

Build and tests passed after it (all `laterite-api` tests, core `task_ordering` and `task_links`). Suggested commit message:

```
refactor: Share the own-list check through ensure_own_resource

Replace the repeated "associated id must be the caller, otherwise
record AccessDenied and answer 403" block in create_task,
set_task_order, query_tasks and ensure_group_access with one helper.
```

### Blocked

- None.

## Next steps

1. **Task sections**: add authorization to the section endpoints (`crates/api/src/internal/tasks/sections.rs`, `crates/core/src/entities/tasks/sections/`). `set_task_section_order` currently only calls `get_user_id` with no permission check.
2. Remaining items in order: task assignee read, planner events and scheduling, activity log, pins, role permissions read, editor image URL signing, then the CI/onboarding sections.
3. Per step: implement, add focused tests, run them plus `cargo build`, tick the item, give a commit message.

## Relevant files

- `server/RELEASE_PLAN.md`: step checklist; first four authorization items are ticked.
- `server/crates/api/src/error.rs`: `LateriteApiError`, `with_status`, `ErrorResponse` mapping (400/403/429/500).
- `server/crates/api/src/internal/tasks/tasks.rs`: task handlers.
- `server/crates/api/src/internal/tasks/sections.rs`: section handlers, next to authorize.
- `server/crates/api/src/internal/tasks/group/mod.rs`: `ensure_group_access`.
- `server/crates/core/src/entities/tasks/utils.rs`: `ensure_task_access`, `get_task_permission_associated_ids`, `task_exists`, `task_section_exists`.
- `server/crates/core/src/entities/projects/utils.rs`: `ensure_project_access`, `project_exists`.
- `server/crates/core/src/entities/users/permissions.rs`: `ensure_permissions`, `has_permissions`, `ensure_own_resource`.
- `server/crates/core/src/entities/tasks/associations/create.rs`: `link_task`, the reference pattern for project/parent-task checks.
- `server/crates/api/tests/task_reads.rs`, `task_writes.rs`: API test style to follow (uses `common::Api`).
- `server/crates/testing/src/fixtures.rs`: fixtures `task`, `task_in`, `associate`, `section`, `collaborator`, `grant`, `role`, `member`.
- `client/src/components/tasks/task-sheet/context.tsx`: `useTaskSheet` permissions.
- `client/src/lib/common/tasks/usetasks/new.tsx`: the `/tasks/create` payload the client sends.

## Other context

- Task permissions are `read`, `create`, `update`, `delete`, `set-status`, `set-field`, `comment` (`TASK_PERMISSIONS` in `entities/tasks/mod.rs`).
- The client sends `POST /tasks/create` with `association_type` of `project`, `assignee`, or `task` (subtasks use the parent task id as `associated_id`), plus `section_id` and `order_position`. It gates creation on `tasks:create` and deletion on `tasks:delete`.
- `create_task` adds the creator as a collaborator through `TaskCollaborators::new(...).create(state)` without `.ensure_permission()`; that stays.
- Client commit state is unknown; a one-line change to `task-sheet/context.tsx` (dropping `|| isCollaborator`) may still be uncommitted. Check `git status` in the client before staging.
- Pre-existing client TypeScript errors are unrelated and were left alone, including `comment_association_type` missing in `task-sheet-comments.tsx`.
- Pre-existing server warnings (`MediaVariantSize`, `ensure_page_permission` unused imports, dead code in `database/query`) are unrelated.
- The files and directories handlers (`crates/api/src/internal/files/`) still `match` on `get_task_permission_associated_ids` instead of using `?`; not touched.
- Open policy note, not acted on: the mention auto-grant lets a `tasks:update` holder give `tasks:comment` on one task without `users:grant-permissions`. The user saw this trade-off and kept the behaviour.
