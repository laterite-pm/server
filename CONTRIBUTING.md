# Contributing to Laterite server

Thanks for your interest in contributing.

## Before you start

- **Bugs and small fixes:** open an issue or go straight to a pull request.
- **Larger changes and new features:** open an issue first to discuss the
  approach. This avoids work on something that will not be merged.
- **Security problems:** do not open an issue. Follow
  [SECURITY.md](SECURITY.md).

## Contributor licence agreement

Before a pull request can be merged, you need to sign the
[contributor licence agreement](CLA.md). You are asked to do this once, on your
first pull request.

In short: you keep the copyright in your work, and you give the project the
right to use it and to license it under other terms. Read the full text before
signing.

## Development

The [README](README.md) explains how to run the server locally.

A few rules for changes:

- Keep a pull request to one subject. Leave unrelated fixes and refactors for
  a separate pull request.
- Match the style of the code around your change.
- Every new source file starts with the SPDX header used throughout the
  repository:

  ```
  // SPDX-FileCopyrightText: 2026 Wibo Kuipers
  // SPDX-License-Identifier: AGPL-3.0-only
  ```

- When you add, change or remove an endpoint, update the matching request file
  in `postman/collections/` in the same pull request.
- Make sure `cargo build` and `cargo clippy` pass without new warnings.

## Licence

Laterite server is licensed under the GNU Affero General Public License,
version 3. See [LICENSE](LICENSE).
