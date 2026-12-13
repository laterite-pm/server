docker compose up

````

3. Apply the database migrations from the host. With `--dev`, the CLI rewrites the Docker database address (`postgres:5432`) to `localhost:54`. Re-run this command after pulling new migration files in `db/`:

```sh
cargo run -p laterite-cli -- --dev db migrate
````

4. Register an initial admin account:

   ```sh
   cargo run -p laterite-cli -- --dev auth register --superadmin
   ```

| Service       | Address               |
| ------------- | --------------------- |
| API           | http://localhost:9000 |
| PostgreSQL    | `localhost:54`        |
| Mailpit inbox | http://localhost:8028 |
| MinIO console | http://localhost:9091 |

## Configuration

When started with `--dev`, `laterite-server` and `laterite` load `config.toml` from the repository root. Otherwise they read `/etc/laterite/config.toml` and fall back to `~/.config/laterite/config.toml`.

See `config.example.toml` for the full list of options and defaults.

## Project layout

| Path             | Description                                                                         |
| ---------------- | ----------------------------------------------------------------------------------- |
| `src/`           | `laterite-server` entrypoint; parses CLI flags and starts the HTTP server.          |
| `crates/api`     | Actix HTTP API (internal client API, public endpoints, and SSO callbacks).          |
| `crates/core`    | Domain logic, database queries, permissions, mail, storage backends, and job queue. |
| `crates/cli`     | `laterite` CLI for migrations, user registration, import/export, and maintenance.   |
| `crates/backup`  | `laterite-backup` daemon for scheduled `pg_dump` backups and retention cleanup.     |
| `crates/stats`   | Task count and time-series queries for project overviews.                           |
| `crates/macros`  | Procedural macros (`#[optional_fields]`).                                           |
| `crates/testing` | Database-backed test harness and fixtures.                                          |
| `db/`            | AlphaDB schema migration files, embedded in the CLI binary.                         |
| `postman/`       | Postman collection mirroring the HTTP routes.                                       |

## Releases

Tagged releases publish archives containing `laterite-server`, `laterite`, and `laterite-backup` for Linux (`x86_64`, `aarch64`) and macOS (`aarch64`, `x86_64`) on the GitHub releases page.

Container images are published to GitHub Container Registry:

- `ghcr.io/laterite-pm/server`
- `ghcr.io/laterite-pm/server-backup`

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. First-time contributors are asked to sign the [contributor licence agreement](CLA.md).

Security issues should be reported privately following [SECURITY.md](SECURITY.md) rather than through public issues.

## Licence

Copyright (C) 2026 Wibo Kuipers

Laterite server is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License, version 3, as published by the Free Software Foundation.

It is distributed in the hope that it will be useful, but without any warranty; without even the implied warranty of merchantability or fitness for a particular purpose. See [LICENSE](LICENSE) for the full text.

If you run a modified version of Laterite as a network service, the licence requires you to offer the source of your version to its users.
