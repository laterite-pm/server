# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Only releases with user-facing changes are listed. A release that is not listed
contains packaging or CI changes only; the occasional fix it carries is included
in the next listed release.

## [Unreleased]

## [0.1.1] - 2026-12-13

### Added

- CLI: `db migrate` applies pending database migrations. The version files in `db/` are embedded in the binary, so the AlphaDB CLI is no longer needed to set up or update the database.
- CLI: `auth register --superadmin` grants the new user all permissions. It asks for confirmation unless `--yes` is passed.
- SSO for the desktop app. `/api/sso/{provider}/start` accepts `desktop_port` and `challenge`, and the outcome is redirected to the app on that loopback port. A code issued this way can only be redeemed at `/api/internal/auth/token/sso` together with the matching `verifier`.
- Public API: `GET /api/public/organisation` returns the organisation name, logos, favicon and sign-in photos for the sign-in page.
- Planner sharing (`/api/internal/planner/share`, `/api/internal/planner/shared`) and event deletion (`DELETE /api/internal/planner/events/{event_id}`).
- `GET /api/internal/tasks/{task_id}/collaborators` now includes collaborators inherited from parent tasks, marked with `inherited`.

### Changed

- Improved contrast ratios in the default theme.
- Release archives are named `laterite-<version>-<platform>.tar.gz` instead of `laterite-server-<version>-<platform>.tar.gz`.
- The order endpoints for tasks, task sections, pages and pins accept `previous_order_key` and `next_order_key` in reverse order. The key is generated between the two either way; only equal keys are still rejected.
- Refreshing a session needs the access token of that same session. Before, any access token ever issued to the user was accepted. An access token issued before this change can't be refreshed, so every signed-in user has to sign in once more after the update.
- `GET /api/internal/settings/organisation` needs a token, as the sign-in page takes the organisation from `GET /api/public/organisation` now. A client from before this change gets a 401 there, so its sign-in page shows no organisation name, logo or photos until the client is updated as well.

### Fixed

- Order keys with characters outside `0-9A-Za-z`, or longer than 50 characters, are rejected with `invalid-order`. Some of them crashed the request before, others were stored and broke later reordering.
- Reordering fails with `order-key-too-long` when there is no room left between two keys, instead of a database error.
- Creating a task association with an invalid `task_association_order_key` returns a 400.

### Security

- Enforced authorization checks across comments (including mention-added collaborators), task reads, grouped task lists, task writes, task sections, task assignee reads, planner events and scheduling, activity log queries, pins (including hiding revoked projects), and role permission reads.
- Scoped editor image URL signing so image nodes only receive signed variant URLs for files attached to the task or comment resource being rendered.

## [0.1.0] - 2026-12-07

Initial release.

[Unreleased]: https://github.com/laterite-pm/server/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/laterite-pm/server/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/laterite-pm/server/releases/tag/v0.1.0
