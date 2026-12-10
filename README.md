# Laterite server

[![Latest release](https://img.shields.io/github/v/release/laterite-pm/server)](https://github.com/laterite-pm/server/releases/latest)
[![Tests](https://github.com/laterite-pm/server/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/laterite-pm/server/actions/workflows/test.yml)
[![Licence: AGPL-3.0](https://img.shields.io/github/license/laterite-pm/server)](LICENSE)
[![Docker image](https://img.shields.io/badge/ghcr.io-laterite--pm%2Fserver-blue?logo=docker&logoColor=white)](https://github.com/laterite-pm/server/pkgs/container/server)

Server for [Laterite](https://laterite.app), the open-source, self-hostable
project management platform.

This repository holds the HTTP API, the command-line tool and the backup tool.
The web and desktop client lives in a separate repository under the
[laterite-pm](https://github.com/laterite-pm) organisation.

> Laterite is in early development. Expect breaking changes between releases.

## What's in here

| Path            | Contents                                                                                   |
| --------------- | ------------------------------------------------------------------------------------------ |
| `src/`          | The `laterite-server` binary. Parses arguments and starts the API.                         |
| `crates/api`    | The HTTP API: the internal API used by the client, a small public API, and SSO sign-in.    |
| `crates/core`   | Everything that isn't HTTP: tasks, projects, files, permissions, mail, storage, job queue. |
| `crates/cli`    | The `laterite` CLI: user management, project export and import, trash, database dumps.     |
| `crates/backup` | `laterite-backup`, a daemon that dumps the database on a schedule and removes old dumps.   |
| `crates/stats`  | Task counts and time series, used by the project overview.                                 |
| `crates/macros` | The `#[optional_fields]` macro used on the data structs.                                   |
| `db/`           | The database structure as AlphaDB version files, applied in order.                         |
| `postman/`      | Postman collection of the API, one request file per endpoint.                              |

Laterite needs PostgreSQL. Files are stored on disk, in an S3-compatible
bucket, or in Google Cloud Storage.

## Development setup

You need Docker and a Rust toolchain for the CLI.

1. Create your local config. The example works with the Docker setup as is.

   ```sh
   cp config.example.toml config.toml
   ```

2. Start the server and its services.

   ```sh
   docker compose up
   ```

   This starts PostgreSQL, the server with automatic rebuilds on change, Mailpit
   for outgoing mail, and local stand-ins for S3 (MinIO) and Google Cloud
   Storage.

3. Create the database structure from the version files in `db/` with the
   CLI. Run it on your machine, not inside the container: with `--dev` the CLI
   connects to the database through `localhost:54`. Run it again after pulling
   new version files.

   ```sh
   cargo run -p laterite-cli -- --dev db migrate
   ```

4. Create a first user.

   ```sh
   cargo run -p laterite-cli -- --dev auth register
   ```

| Service       | Address               |
| ------------- | --------------------- |
| API           | http://localhost:9000 |
| PostgreSQL    | `localhost:54`        |
| Mailpit inbox | http://localhost:8028 |
| MinIO console | http://localhost:9091 |

## Configuration

Started with `--dev`, the server and the CLI read `config.toml` from the
repository root. Without it they read `/etc/laterite/config.toml`, and fall
back to `~/.config/laterite/config.toml`.

`config.example.toml` lists the available settings.

## Releases

Tagged releases publish Linux binaries on the GitHub releases page and Docker
images for the server and the backup tool on the GitHub container registry.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first. You
will be asked to sign the [contributor licence agreement](CLA.md) on your first
pull request.

To report a security problem, follow [SECURITY.md](SECURITY.md) instead of
opening an issue.

## Licence

Copyright (C) 2026 Wibo Kuipers

Laterite server is free software: you can redistribute it and/or modify it
under the terms of the GNU Affero General Public License, version 3, as
published by the Free Software Foundation.

It is distributed in the hope that it will be useful, but without any warranty;
without even the implied warranty of merchantability or fitness for a
particular purpose. See [LICENSE](LICENSE) for the full text.

If you run a modified version of Laterite as a network service, the licence
requires you to offer the source of your version to its users.
