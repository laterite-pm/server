# Open-source release plan (server)

Checklist of security, CI, packaging, documentation and hygiene items to resolve
before making this repository public.

## 1. Before going public (blockers)

### Authorization gaps

Close every unchecked read and write so a signed-in user cannot read or alter
resources outside their permissions:

- [x] **Comments & mention privilege escalation**
  (`crates/core/src/entities/comments/create.rs`, `crates/api/src/internal/comments.rs`)
  - Check access/permission on `comment_associated_id` before inserting a
    comment (`ensure_task_access` for tasks; reject unknown association types).
  - Restrict mentions in `create_comment` so mentioning a user cannot silently
    add them as a collaborator on a task the commenter cannot update (or
    require `tasks:update` / existing project access before calling
    `TaskCollaborators::create`).
  - In `GET /api/internal/comments`, reject or authorize non-`task`
    `association_type` values instead of skipping the check.
  - Return `e.error_response()` instead of `HttpResponse::InternalServerError()`
    in `create_comment`, `update_comment`, `trash_comment`, and
    `restore_comment` so `insufficient-permissions` maps to 403.
- [x] **Task list reads** (`crates/api/src/internal/tasks/tasks.rs`)
  - In `query_tasks` (`GET /api/internal/tasks`), authorize `associated_id`
    (caller's own user id, or a project/task the caller has access to) instead
    of allowing arbitrary UUIDs.
- [x] **Grouped task list headers** (`crates/api/src/internal/tasks/group/`)
  - Check access on `associated_id` in `status.rs`, `section.rs`, `due.rs`, and
    `assignee.rs` (matching `field.rs`) before returning group headers or tasks.
- [x] **Task writes** (`crates/core/src/entities/tasks/`, `crates/api/src/internal/tasks/tasks.rs`)
  - Check permissions in `create_task`, `set_task_order`, `set_task_due`,
    `trash_task`, and `restore_task`.
  - Map order errors (`invalid-order`, `order-key-too-long`,
    `insufficient-permissions`) via `e.error_response()` / 400 in the
    `set-order` handlers instead of returning 500.
- [x] **Task sections** (`crates/api/src/internal/tasks/sections.rs`,
      `crates/core/src/entities/tasks/sections/{create,update,set_order}.rs`)
  - Pass `user_id` into `set_task_section_order`.
  - Check project/user ownership or task-section permissions on create, update,
    and reorder, and map errors with `e.error_response()`.
- [x] **Task assignee read** (`crates/api/src/internal/tasks/assignee.rs`)
  - Replace `let _user_id = get_user_id(&state, &req)?;` in
    `query_task_assignee` with an `ensure_task_access` check.
- [x] **Planner events & task scheduling** (`crates/api/src/internal/planner.rs`,
      `crates/api/src/internal/tasks/events.rs`,
      `crates/core/src/entities/planner/{create,update}.rs`)
  - Scope `POST /api/internal/planner/events/query` to events the caller is
    permitted to see (and drop or hide linked task names for inaccessible tasks).
  - Enforce permissions/ownership on `create_planner_event`,
    `update_planner_event`, and `schedule_task_events`.
- [x] **Activity log** (`crates/api/src/internal/activity.rs`)
  - In `query_activity`, authorize every supported `entity` type (`project`,
    `task`, `comment`, `file`, `user`, `role`, etc.) and reject unknown ones.
- [x] **Pins** (`crates/core/src/entities/pins/create.rs`, `crates/api/src/internal/pins.rs`)
  - Verify the caller has access to `associated_id` before creating a pin (and
    filter or re-check access when `get_pins` joins `projects` so revoked
    projects do not leak their metadata).
- [x] **Role permissions read** (`crates/core/src/entities/roles/permissions.rs`)
  - In `get_role_permissions`, load the role's actual `role_associated_id` first
    and check `roles:read` against that scope instead of trusting the
    caller-supplied `associated_id`.
- [x] **Editor image URL signing** (`crates/core/src/database/transformers/editor.rs`)
  - In `editor_value_transformer`, only sign variant URLs for files that belong
    to the resource being rendered (or that the caller has `files:read` on), so
    embedding an arbitrary `fileId` UUID cannot mint valid image URLs.

### CI & contributor workflow

- [x] **Public PR runner safety** (`.github/workflows/test.yml`)
  - Switch `pull_request` jobs off the paid `blacksmith-32vcpu-ubuntu-2404`
    runner onto `ubuntu-latest` (or gate Blacksmith behind `push` on `main` /
    maintainer approval) so external PRs and forks work without exposing paid
    runner capacity.
- [x] **Verify CLA enforcement**
  - `README.md`, `CONTRIBUTING.md`, and `CLA.md` promise a CLA check on pull
    requests, but `.github/workflows/` has no CLA job. Confirm the org-level
    CLA app is active on `laterite-pm/server` (or add a workflow).

### Onboarding & configuration traps

- [x] **Fix README first-user command & release note** (`README.md`)
  - Change step 4 to `cargo run -p laterite-cli -- --dev auth register --superadmin`
    so a fresh install gets an account with permissions.
  - Update the Releases section to mention macOS binaries alongside Linux
    binaries (matching `.github/workflows/release.yml`).
- [ ] **Add a self-hosting guide** (`README.md` or a linked doc)
  - Document a minimal production deployment using `ghcr.io/laterite-pm/server`,
    `ghcr.io/laterite-pm/server-backup`, PostgreSQL, `laterite db migrate`,
    `laterite auth register --superadmin`, and pairing with the web client.
- [ ] **Resolve `table_prefix` mismatch** (`config.example.toml`, `db/`, SQL queries)
  - Either remove `table_prefix` from `config.example.toml` (document `lt_` as
    fixed, since `db/*.json` hardcodes `lt_`), or replace the hardcoded `lt_`
    table names in `crates/core/src/database/token.rs`,
    `crates/core/src/entities/users/permissions.rs`,
    `crates/core/src/entities/activity/feed.rs`,
    `crates/api/src/internal/tasks/tasks.rs`,
    `crates/api/src/internal/tasks/group/due.rs`, and
    `crates/api/src/internal/files/directories.rs`.
- [ ] **Resolve `~/.config/laterite/config.toml` collision with the desktop client**
  (`crates/core/src/config/get.rs`, `README.md`)
  - Coordinate with the client repo so the desktop app and server/CLI do not
    share the same config filename, and consider adding a `--config <path>` CLI
    flag (or `LATERITE_CONFIG` env var) for self-hosters and containers.

---

## 2. Security hardening (recommended before or soon after `0.1.x`)

- [x] **Restrict signing key file permissions** (`crates/core/src/database/token.rs`)
  - When `init_auth_keys` creates `ek.der` / `auth_keys.der`, set mode `0600` on
    Unix instead of writing with the default umask.
- [x] **Secure temp SQL file during DB restore** (`crates/backup/src/db.rs`)
  - In `restore_db`, create the temporary restore script with a random filename
    and `0600` permissions (or inside a private temp directory) instead of a
    predictable `/tmp/laterite-restore-<db>-<pid>.sql`.
- [ ] **Reduce account enumeration on password sign-in**
  (`crates/core/src/auth/token.rs`, `crates/api/src/internal/auth/token.rs`)
  - Decide whether to collapse `unknown-email-address` and `invalid-password`
    into a single generic credential error and run a dummy Argon2 verify when
    the email is missing to equalize timing. *(Coordinate error handling with
    `client/src/lib/web/auth.tsx` and `client/src/lib/tauri/auth.tsx`.)*
- [ ] **Make SSO handoff codes single-use** (`crates/core/src/auth/sso.rs`)
  - Store or track redeemed handoff codes (e.g. a short-lived jti table or
    in-memory cache) so a code cannot be redeemed more than once within its
    60-second window.
- [ ] **Keep JWTs out of access logs for WebSocket stream**
  (`crates/api/src/internal/notifications/stream.rs`, `crates/api/src/lib.rs`)
  - Either redact `token=` in access logs or exchange for a short-lived,
    single-use WebSocket ticket instead of passing the access JWT in the query
    string. Also check `risk::ensure_allowed` on connect.
- [ ] **Cache or offload public PNG transcoding**
  (`crates/api/src/public/organisation.rs`)
  - Avoid decoding and re-encoding `format=png` synchronously on the request
    worker on every unauthenticated hit (cache the PNG variant on upload or in
    memory, or move work to `spawn_blocking`).
- [ ] **Bound multipart file count on upload**
  (`crates/api/src/internal/files/uploads.rs`)
  - Add a maximum number of file parts per request alongside `MAX_FILE_SIZE`.
- [ ] **Skip provider picture fetch for blocked/pending users**
  (`crates/core/src/auth/sso.rs`)
  - Move the `Job::FetchProviderPicture` enqueue after the `blocked`/`pending`
    checks, and cap downloaded response size while streaming in
    `crates/core/src/entities/users/avatar.rs`.

---

## 3. Packaging, licensing & repo polish

- [ ] **Full REUSE compliance** (`LICENSES/AGPL-3.0-only.txt`, `REUSE.toml`)
  - Add `LICENSES/AGPL-3.0-only.txt` (identical to `LICENSE`) and run
    `reuse lint` to confirm zero missing headers or license texts.
- [ ] **Clean up `Dockerfile.release`** (`Dockerfile.release`)
  - Replace `pkg-config` and `libssl-dev` in the runtime stage with `libssl3`.
  - Run the server as a non-root user.
  - Align `EXPOSE` with the default/example port (or document it).
- [ ] **Harden dev `docker-compose.yml`** (`docker-compose.yml`)
  - Pin PostgreSQL to `postgres:18` instead of `postgres:latest` (the volume
    path `/var/lib/postgresql/18/data` will break when Postgres 19 releases).
  - Consider using an unprivileged host port (e.g. `5433:5432`) instead of
    `54:5432` so rootless Docker works without extra privileges (update
    `README.md` and `crates/cli/src/db/migrate.rs` if changed).
- [ ] **Allow `--dev` without `.git`** (`crates/core/src/config/get.rs`)
  - Fall back to the current working directory (or `CARGO_MANIFEST_DIR` parent
    containing `Cargo.toml`) so `--dev` works from a GitHub source tarball.
- [ ] **Fix stale repo files**
  - Fix the AlphaDB build instructions (`src/alphadb`, `cargo build --features mysql`)
    in `AGENTS.md`, and remove duplicate `CLAUDE.md` (or symlink it).
  - Remove the duplicate `.service(files::files_router())` line in
    `crates/api/src/internal/mod.rs`.
  - Update `postman/collections/Internal API/.resources/definition.yaml` to
    refresh tokens with `POST` + JSON body instead of `GET` + query params.
  - Check `crates/core/src/entities/tasks/recalculate_order.rs` and
    `crates/core/src/import/` to validate imported order keys (flagged in
    `TESTING_PLAN.md`).

---

## 4. Final pre-release checklist

- [ ] Scan full git history for leaked secrets, credentials, or private domains
      (e.g. `gitleaks detect` or `trufflehog git`).
- [ ] Confirm GitHub repository settings before switching visibility to public:
  - Private Vulnerability Reporting enabled (referenced in `SECURITY.md`).
  - GitHub Actions approval required for outside collaborators on PRs.
  - Branch protection on `main` requiring `test.yml` and CLA check.
  - GHCR package visibility for `server` and `server-backup` set to public.
- [ ] Verify `cargo test --workspace --locked` and `cargo clippy --workspace`
      pass cleanly.
- [ ] Cut a coordinated release tag (e.g. `v0.2.0`) alongside `laterite-pm/client`
      so the `[Unreleased]` breaking changes in `CHANGELOG.md` are shipped
      together.
