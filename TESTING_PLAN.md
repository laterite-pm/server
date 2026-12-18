# Testing plan

Where tests are worth writing in this repository, in the order to write them.

The codebase is about 46k lines of Rust, tests included. The 55 tests it had
were removed to start fresh, and are still in git history at `6c93b51`. Nearly
all the behaviour that can do damage (permissions, sessions, ordering, import)
lives in SQL behind `AppState`, so the useful tests are mostly database-backed,
on the harness in `laterite-testing`.

A ticked item has every case listed under it written. For the others,
`Not covered` and `Open` say what is left.

## Tier 1: pure logic, no setup needed

- [x] **Order keys** (`crates/core/src/utils/order.rs`)
  - The reference cases from the upstream fractional-indexing library the code
    is ported from. They pin the port to the exact keys the reference
    implementation produces, so take them from upstream rather than inventing
    them.
  - The invariant: for any valid `a < b`, the result sorts strictly between
    them.
  - 1,000 inserts at random positions stay valid and ordered.
  - Rejected input: trailing zero, unknown head, equal bounds. Reversed
    bounds are swapped, as current upstream does.
  - Rejected input: characters outside the key alphabet, and keys longer
    than the 50-character columns.
  - Inserts at one spot fail with `order-key-too-long` once the keys reach 50
    characters, after 288 inserts.
- [ ] **Task list query grammar** (`crates/api/src/internal/tasks/group/query.rs`,
      `TaskOrderings` and `TaskFilters`)
  - Ordering: each named column and `field.<uuid>`, with `:asc`, `:desc` or no
    direction. Several entries keep their order.
  - Filters: `status`, `assignee`, `closed`, `due_start`, `due_end` and
    `field.<uuid>`, and `none` as a value for status and assignee. A field
    value is kept as given.
  - `date_range`: both bounds, open on either side, open on both.
  - Every message for bad input: unknown column, unknown direction, bad field
    id, missing `:`, unknown name, bad id, bad boolean, bad timestamp, missing
    `..`.
  - Written, and pinned as the code behaves today in
    `rejects_ordering_it_cannot_parse`: an empty `order_by` is an error
    instead of the default ordering. A space after a comma is an error too,
    and no test pins that. Check whether either is meant.
- [x] **Access tokens** (`crates/core/src/database/token.rs`)
  - A token names the user and the session it was created for.
  - A token expires two minutes after it is made.
  - An expired token and a token signed with another key are rejected.
  - `access_token_session_id` still reads the session from an expired token.
    It is the only function that skips the expiry check, and only
    `refresh_session` calls it.
  - An expired token stays valid for the 60-second leeway jsonwebtoken allows
    by default.
  - A token of another kind, without a user id, that isn't a token, or with
    another session's payload in it, is rejected. One without a usable
    session id still names its user, and names no session.
  - A token from before the session id was added is rejected.
  - An expired token is reported with the message `ExpiredSignature`.
    `validate_access_token` matches on that text to send `expired-access-token`.
  - `validate_access_token` is reached through `get_user_id` in the request
    helpers tests. Its answer for an expired token is not covered there.
- [ ] **Request helpers** (`crates/api/src/web_auth.rs`)
  - `get_auth_token_from_headers`: a missing header, a header that isn't text,
    and one with the wrong number of parts are each rejected with their own
    code. The token is whatever follows the first space.
  - `client_origin`: the peer address by default, a forwarded address only
    when the config trusts forwarded headers, cut to 45 characters. A request
    without an address has none.
  - Country: read from the configured header and upper-cased; anything but
    two letters is ignored; nothing is read when no header is configured.
  - `get_user_id`: a valid token gives the user; a missing header and a token
    that isn't one each answer 401 with the reason as JSON.
  - Needs no database: the tests build an `AppState` on a pool that is never
    connected.
  - Written, and pinned as the code behaves today: the scheme word isn't
    checked, so `Basic <token>` works like `Bearer <token>`, and `Bearer `
    gives an empty token that only fails when it is validated. Check whether
    either is meant.
  - Not covered: the 401 for an expired token, which needs the harness to
    make such a token.
- [x] **Google sign-in domains** (`crates/core/src/config/auth.rs`, `applies_to`)
  - Case-insensitive domain match, no `@`, two `@`s, credentials missing.
- [x] **Editor content** (`crates/core/src/editor/`,
      `crates/core/src/database/transformers/editor.rs`)
  - Text, mention and file-id extraction from nested editor JSON.
  - Malformed and unknown nodes.
  - `collect_image_nodes`, the walk that adds `urls` to the images in task and
    comment lists: nesting, a file id that isn't a UUID, nodes that aren't
    images.
- [x] **Export nesting** (`crates/core/src/export/task.rs`, `nest_subtasks`)
  - Deep nesting, and subtasks whose parent is not in the export.
- [ ] **Notification preference inheritance**
      (`crates/core/src/entities/notifications/preferences.rs`)
  - Task overrides project, project overrides global.
  - A type-specific preference overrides an all-types one at the same level.
  - Removing an override restores inheritance.
  - Conflicting projects disable, whatever the row order.
  - A setting for every type replaces the settings for single types
    at the same level and channel. Written against the database in
    `crates/core/tests/notification_preferences.rs`.
  - Not covered: the query that gathers the rows for a task and its
    projects, and the delete in `update_user_notification_preferences`
    that removes an override. Both need the database.
- [x] **Due date buckets** (`crates/api/src/internal/tasks/group/utils.rs`)
  - Bucket windows run end to end, with no gap and no overlap.
  - The week and month buckets on their last day.
  - Also written: in December the month ends on 1 January, and a
    window's SQL filter leaves its end to the next bucket.
- [x] **Actor ids** (`crates/core/src/actor.rs`)
  - Sentinel UUIDs are rejected as user ids, also when deserialized.
- [x] **Password hashing** (`crates/core/src/utils/hash.rs`)
  - Correct password verifies, wrong password does not, a malformed hash is
    an error and not a match.
  - Written, and pinned as the code behaves today: a malformed hash is no
    match and no error, `Ok(false)`, and a warning naming the user is logged.
    That is meant. The warning itself isn't checked by a test.

## Tier 2: database-backed, highest value

- [ ] **Permissions** (`crates/core/src/entities/users/permissions.rs`)
  - One test per rule the comments already state, mostly negative ones.
  - A project role stops counting when the user is no longer a collaborator.
  - A role bound to an association only counts for that association.
  - A global grant absorbs the scoped one.
  - Task permissions are inherited through the project.
  - Written in `crates/core/tests/permissions.rs`: these and the other rules
    the comments state, on fixtures made with the query builders.
  - Not covered: that direct grants are checked before roles, which only
    shows in speed, and the risk event a refusal records.
  - The fixtures for a task, a collaborator, a role and a grant that were in
    that file are in `laterite-testing` now.
- [ ] **Sessions** (`crates/core/src/auth/session.rs`, tests in
      `crates/core/tests/sessions.rs`)
  - A new session's access token names that user and that session, and only
    a hash of the refresh token is stored.
  - Refreshing replaces the refresh token and keeps the session. An expired
    access token still refreshes its session.
  - A replaced refresh token still works inside the grace period. After it,
    using one ends the session for everyone and records a risk event.
  - An idle session and a session past its maximum age can't be refreshed,
    each tested a minute before and a minute after the limit.
  - An access token from another session of the same user, or from another
    user, is rejected, and the refusal doesn't use up the session.
  - A missing access token, an unknown refresh token and a blocked user are
    rejected.
  - Revoking ends only that session, an unknown token is not an error, and
    revoking a user's sessions leaves other users alone.
  - Signing in removes that user's expired sessions and no one else's.
  - A blocked user can't refresh: `a_blocked_user_cannot_refresh`, in the
    same file.
  - Not covered: two refreshes racing on the same token.
- [ ] **Risk scoring** (`crates/core/src/risk/score.rs`)
  - Per-type caps.
  - `AccessDenied` counts distinct resources, not events.
  - Blocking needs `abuse > 0`, anomalies alone only flag.
  - Shadow mode logs and lets the request through.
  - The arithmetic sits in `score_events`, a pure function, so the first three
    are unit tests in `score.rs`.
  - Against the database, in `crates/core/tests/risk.rs`: what the query
    counts for refused requests, shadow mode, that only the subject's own
    events count, and that events from before the window are left out.
  - Hard limits, next to the score. A user refused on `max_denied_resources`
    different resources is blocked whatever the score: a unit test for the
    rule, and against the database that such a user can no longer refresh.
    `max_invites` (`crates/core/src/risk/invite.rs`) refuses invites and
    nothing else, counts a batch in full, and counts only the user's own
    invites within the window.
  - Pinned as the code behaves today: a block lifts once the events leave the
    window, and the session is still there. Check whether that is meant.
  - Not covered: the log lines of shadow mode and of a block, scoring by IP,
    that a scoring error lets the request through, and that the three invite
    handlers call the invite gate.
- [ ] **Task ordering** (`crates/core/src/entities/tasks/set_order.rs`,
      `recalculate_order.rs`)
  - Moves between sections, moves to first and to last.
  - Recalculation preserves the existing order.
  - `create_task_association` rejects an invalid client-supplied order key.
  - Written in `crates/core/tests/task_ordering.rs`. Also: a move changes only
    the list it names, a section move is logged with both sections, and
    recalculation numbers every list on its own, places tasks that share a
    key or have none by age, and writes only the keys that change.
  - A move in a list the task is not in is refused with
    `task-association-not-found`, which the handler answers with a 404.
  - Open: the set-order handlers answer every error with a 500, including
    `invalid-order` and `order-key-too-long`. Import stores the order keys
    from the import file without validating them.
  - Open: neither `set_task_order` nor its handler checks a permission, so
    any signed-in user who knows a task's id can move it. The tests move
    tasks as a user without a single grant. Creating a task, its due date,
    trashing it and sections are unchecked as well. New associations,
    collaborators and the assignee are checked now, see Task links.
  - Open, read from the code and not tested: a move in a user's own list
    also writes the key and the section to the row that makes that user a
    collaborator.
  - Not covered: the order of the sections themselves
    (`sections/set_order.rs`). The cycle check in `create_task_association`
    is covered under Task links.
  - The task and section fixtures that were in that file are in
    `laterite-testing` now.
- [ ] **Task links** (`crates/core/src/entities/tasks/associations/create.rs`,
      `collaborators/`)
  - A task's permissions are read from what it is linked to, so the three
    requests that link one check first: `link_task`, adding collaborators and
    setting the assignee each take `tasks:update` on the task.
  - Linking to a project also takes access to that project and `tasks:create`
    in it. Linking to a parent task takes the same on the parent. Nothing else
    can be linked through `link_task`, and a parent can't go under its own
    subtask.
  - A new task still gets its creator as collaborator without any grant.
  - Written in `crates/core/tests/task_links.rs`, and for the three routes in
    `crates/api/tests/task_links.rs`: 403 for a user who may not update the
    task, 404 for an unknown task, 400 for another kind of link.
  - Open: a comment needs no permission, and a mention in it makes the
    mentioned user a collaborator of the task.
- [ ] **User roles** (`crates/core/src/entities/users/roles.rs`)
  - Roles set within a project replace only the ones held there, and each of
    them has to be for that project: a role for everywhere or for another
    project is refused, also next to a valid one.
  - Without naming a project the whole set is replaced, which takes
    `users:grant-permissions` everywhere.
  - A role made for one project is refused in another.
  - Written in `crates/core/tests/user_roles.rs`.
  - Not covered: `get_user_roles`, the `global` flag, and the route.
- [ ] **Export and import round trip** (`crates/core/src/export/`,
      `crates/core/src/import/`)
  - Export a project, import it, export again and compare apart from ids.
  - Written in `crates/core/tests/round_trip.rs`, on a project holding one
    of everything an export carries. All of it comes back.
  - Pinned as the export behaves today, and sorted in the comparison: the
    fields of an imported project share one creation time, and a task's
    collaborators and tags are aggregated without an order, so none of the
    three has a fixed place in the document. Check whether that is meant.
  - Not covered: importing as a user, importing a single task, and documents
    from another instance.
- [ ] **Query builder** (`crates/core/src/database/query/`)
  - Join SQL: default tables, `from_table`, `to_table`, alias, lateral.
  - Parameter numbering across joins and subqueries.
  - Union column padding with `NULL`.
  - The two union error cases: missing explicit columns, joins or subqueries
    present.
  - Written in `crates/core/tests/query_select.rs`, against the database and
    by the rows a query returns, not by its SQL: the rows only come out right
    when the tables, the aliases and the placeholders in it do.
  - Joins: left and inner on the default tables, `from_table` and `to_table`,
    one table joined twice under two aliases, and a lateral join with its
    filter, order, direction and limit.
  - Parameters: one select that binds a different value in two subqueries,
    the join inside each, two joins, the filters and a filter group, run
    through `fetch_all`, `fetch_one` and `exists`. An update through a join
    binds what it sets before what it filters on.
  - Unions: the padding, a column both sides have, filters and filter groups
    on their own side, and order, limit, offset and expressions over the
    rows of both sides. Both error cases, on either side.
  - A union refuses what it used to leave out without a word, with
    `invalid-union`: `order_bys` and `order_by_table` on the first select,
    and a limit, an offset, an order or an expression on the second, or a
    union of its own.
  - `exists` answers for the rows the select returns: it applies
    `filter_expression`, and on a union it is true when either side has a
    row. It refuses the same unions the fetches do.
  - Names. Every table, column, alias and collation a builder writes into
    the SQL has to be a plain name, in a select, a join, a filter, a
    subquery, an insert, an update and a delete. A compared column may name
    its table, and `lower()` compares a column in lowercase. In
    `crates/core/tests/query_names.rs`, with the rule itself as unit tests in
    `name.rs`.
  - Open: a select without `limit` returns 10 rows at most. Check whether
    every caller that leaves it out means that.
  - Not covered: right and full outer joins, `destinct`, `for_update`, and
    `expression`, `filter_expression`, `set_raw` and `order_by_expression`,
    which take SQL as it is given on purpose.
- [ ] **Themes** (`crates/core/src/entities/themes/get.rs`)
  - A custom theme is listed and read by its id, a core theme by its name.
    Written in `crates/core/tests/themes.rs`.
  - Not covered: a definition without defaults or without a config.

- [ ] **Invites** (`crates/core/src/entities/invites/`)
  - An invite to a project takes `projects:manage-collaborators` there, and
    `users:grant-permissions` there when it carries roles. A batch with an
    unknown user, or with a user who has a pending invite to that
    association, invites no one.
  - Only the invited user accepts, once, and until the invite expires: a
    minute before and a minute after. Accepting makes the user a
    collaborator with the invited roles, skips a role that was deleted or is
    already held, and marks the notification read.
  - Everyone invited but the sender is notified, and a batch is logged once.
  - Written in `crates/core/tests/invites.rs`.
  - Only an invite to a project can be sent. A batch with a user who is in
    the project already invites no one, with `already-collaborator`. A role
    has to exist and be unbound or bound to the association of the invite,
    as when roles are set directly.
  - The sender is checked again on accept, as for an email invitation:
    without `projects:manage-collaborators`, or `users:grant-permissions`
    when the invite carries roles, it is void with `invite-revoked` until
    they are back. Nothing is recorded against the sender.
  - An invite grants every role it carries, also more than 10.
  - Not covered: two accepts at once, and that the handler calls the invite
    gate, see Risk scoring.
- [ ] **Email invitations** (`crates/core/src/entities/email_invitations/`)
  - Sending takes `users:create`, `projects:manage-collaborators` on the
    project when there is one, and `users:grant-permissions` for roles. The
    address has to be valid and no user's, an association comes with its
    type, and a role has to be of that type and unbound or bound to that
    association, or for the whole organisation when there is none.
  - A token is valid while its invitation is pending and not expired, a
    minute before and a minute after. Anything that isn't 64 hex characters
    is refused, and so is the stored hash.
  - Accepting makes a verified, active user with the invited address and a
    hashed password, a collaborator with the invited roles when there is a
    project, and with roles for everywhere when there is no association.
  - An invitation is accepted once, also when two accepts come at once.
  - A refused registration (another address, names, password, an address
    taken since) leaves the invitation pending.
  - The sender is checked again on accept: without any of the three
    permissions the invitation is void until they are back. A deleted role
    is skipped.
  - Cancelling and sending again take the permissions sending took, and work
    on a pending invitation only. A cancelled token is dead.
  - Written in `crates/core/tests/email_invitations.rs`. The test app has no
    mailer, so sending ends in `mail-disabled`: the tests check everything up
    to there, and that nothing is stored when the mail doesn't go out. The
    invitations that are accepted are rows the tests insert, with a token
    of their own.
  - An accept that is refused because the sender lost a permission answers
    `invalid-invitation`. Not covered: that it records nothing against the
    sender, which is checked for an invite.
  - What a role is associated with can't be changed after it is created:
    the body of `update_role` has no field for it and refuses a request that
    sends one. Not written: no test calls `update_role`, and there is no
    `crates/core/tests/roles.rs`. Not covered either: the status the route
    answers such a request with.
  - Not covered: an invitation that is mailed, so the token in the link, the
    new token of a resend and that the old link stops working. That needs
    an SMTP server, such as the mailpit in `docker-compose.yml`. The routes
    are not covered either.

- [ ] **Queue worker** (`crates/core/src/queue/`)
  - An enqueued job is run once and marked completed, not before the time it
    is scheduled for, and in the order of those times. Two sets of workers
    on one database run every job once.
  - A failing job goes back to pending with its error, waits 2 seconds, then
    4, doubling up to 10 minutes, and is failed for good after its last
    attempt. It doesn't hold up the jobs behind it.
  - A job gets the attempts it is enqueued with, or the configured number.
    One enqueued in a transaction is there once that commits.
  - A job of a kind no queue takes stays pending. The redis backend keeps no
    job and runs none.
  - Written in `crates/core/tests/queue.rs`, on the workers `spawn` starts,
    polling every 10 ms. The tests wait for what they expect, so they depend
    on time: the two that check a wait allow it a second of slack.
  - As unit tests in `job.rs`: a job reads back from the kind and payload it
    is stored as, and every kind is claimed by exactly one queue.
  - A job whose payload doesn't read is failed with the error, without
    being run or retried, and the jobs behind it go on.
  - A job that runs past `job_timeout_secs`, 10 minutes unless configured,
    is stopped and counts as a failed attempt, with `job-timeout`.
  - A job still running 5 minutes after that timeout has lost its worker,
    to a restart of the server for one. The queue of its kind gives it
    another attempt, or fails it when it has none left. One running for
    less is left alone.
  - Not covered: the handlers of the jobs themselves, a job that succeeds
    on a retry, that the queues don't wait for each other, and that running
    workers look for abandoned jobs every minute: the tests only see the
    look at startup.

Not read in depth yet, check whether it belongs here: project deletion
(cascades).

## Tier 3: a thin HTTP layer

- [ ] A small matrix per resource: no token gives 401, a missing permission
      gives 403, the right permission gives 200. This catches a route wired to
      the wrong permission, which nothing else will.
  - Written in `crates/api/tests/permissions.rs`, as two tables of requests:
    32 routes that name a permission and need no body or a plain one, and 8
    that take access to the task or the project they name. Without a token
    every route in both answers 401, and so does `GET settings/organisation`.
    A user without the permission gets 403, and one holding a single one of
    the permissions a route takes gets through: that is what tells a route
    wired to the wrong permission. On the access routes an outsider gets
    403, and who may read the resource, or collaborates on it, gets through.
    Each of its nine tests was seen to fail on a break made for it.
  - Also there: a file, an image and the notification stream answer 401 to a
    token in the query that isn't one. The sign-in providers and
    `GET /api/public/organisation` answer without a token, the public
    organisation without the default theme, and the organisation settings
    behind a token to any signed-in user.
  - Granting and revoking with an empty list changes nothing and checks no
    permission, so those requests carry one permission. Accepting an invite
    ends in the same catch-all arm as sending one, but nothing in it can be
    refused on a permission: a sender who lost theirs gets `invite-revoked`.
  - Not covered: the routes with a body of their own, the files, the grouped
    task lists, the task routes that check no permission, and the routes
    that use a permission to filter what they list instead of refusing
    (`GET projects`, `GET files` and `GET files/notes`).
  - Open, unchecked writes: creating a task, its order, its due date,
    trashing and restoring it, sections, comments, planner events and the
    events scheduled for a task, and a pin on a project the user can't open.
  - Open, unchecked reads: `GET tasks` for another user or a project, the
    activity of anything but a task, every planner event, the headers of the
    grouped task lists, the assignee of any task, the permissions of any
    role, and the signed URLs an image node gets for any file.
- [x] **Request columns** (`crates/api/tests/request_columns.rs`)
  - Every list request the client makes is answered, with the columns and
    the order it asks for, and none of the answers holds a password hash.
  - A column or an order a route doesn't list is refused with
    `invalid-column`: `password`, `*` and a piece of SQL, on each of them.
  - The rule is `Columns` in `crates/core/src/request/params.rs`, with unit
    tests there: a comma-separated value and a JSON list name the same
    columns, a column outside the list is refused by name, no columns is not
    an error.
  - The list of a route is the `COLUMNS` of a table struct in
    `crates/core/src/database/tables.rs`, derived from its fields.
    `crates/core/tests/tables.rs` compares every struct with its table in the
    database, and checks that `password` is hidden and that a profile holds
    only columns a user has.
  - The requests are copied from the client by hand.
- [ ] **Planner query** (`crates/api/tests/planner_events.rs`)
  - The window holds every event that overlaps it, both ends included, and an
    event planned for a task comes with the id and the name of that task.
  - Joins and filters in the body do nothing, and a column outside the list is
    refused.
  - Open: the query returns the events of every user.

## Skip

- Thin CRUD handlers, `From` impls in `error.rs`, serde derives, CLI prompts,
  and the `pg_dump` wrapper in backup.
- Tests that assert a builder stored the field it was just given. Several of
  the removed query builder tests were like this. They can't fail for an
  interesting reason.
- The Rust examples in doc comments. `laterite-core` sets `doctest = false`,
  so `cargo test` skips the query builder examples. The two in
  `crates/macros/src/lib.rs` are not marked `ignore` and, by reading them,
  cannot compile. Not run.

## Harness for tier 2

- [x] `laterite-testing` (`crates/testing`): `TestApp::new()` gives an
      `AppState` on a PostgreSQL database of its own, with the structure from
      `db/` applied through AlphaDB, and drops it when the test ends. It uses
      the server from `docker compose up postgres` unless the
      `LATERITE_TEST_DB_*` variables point elsewhere.
- [x] Fixture builders, in `crates/testing/src/fixtures.rs`: next to
      `TestApp::user()` and `project()`, `task`, `task_in`, `associate`,
      `section`, `collaborator`, `grant`, `role`, `holds` and `member`, and
      to read back `is_collaborator`, `link_count` and `roles_of`.
- [x] Signed-in helpers, in `laterite-testing`: `TestApp::sign_in`,
      `refresh`, `session_of`, `session_count` and `expired_access_token`,
      plus `error_code` and `CLIENT_IP`. Anything that needs a session uses
      these, so the tier 3 tests don't copy them. Helpers for one test file
      stay in that file.
- [x] Requests over HTTP, for tier 3, in `crates/api/tests/common/mod.rs`:
      `Api::new()` puts the internal router on a `TestApp`, `admin()` and
      `token()` sign a user in, `get()` and `post()` return the status and
      the JSON of an answer, and so do `send()`, for a request of any method,
      and `unsigned()`, for one sent without a token. The public router is
      mounted under `/api`, where the server mounts it. The api crate has
      `laterite-testing` as a dev-dependency for it.
- [x] A test job in CI, with a PostgreSQL service:
      `.github/workflows/test.yml` runs `cargo test --workspace --locked` on
      every push to `main` and on pull requests.
- Database tests live in `crates/<crate>/tests/`, not in `#[cfg(test)]`
  modules: the harness depends on `laterite-core`, so a unit test inside core
  would see two copies of it.

## Keeping the tests useful

- Write the test names first, as sentences, such as
  `task_overrides_project_and_removing_overrides_restores_inheritance`. That
  list is the spec. The bodies are the cheap part.
- For each test, break the code on purpose once and confirm the test fails.

## Order of work

- [x] 1. Tier 1 for order keys and the query grammar.
- [x] 2. The harness, and sessions on it.
- [x] 3. Permissions, then the round trip.
- [ ] 4. The rest of tier 2, then tier 3.

`AGENTS.md` tells agents not to write or run tests. Lift that explicitly for
any part you want agent help with.
