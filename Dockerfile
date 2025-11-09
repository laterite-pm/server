# SPDX-FileCopyrightText: 2026 Wibo Kuipers
# SPDX-License-Identifier: AGPL-3.0-only

FROM rust:latest

WORKDIR /app

RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

RUN cargo install watchexec-cli

CMD ["watchexec", "--poll", "--restart", "--watch", "src", "--watch", "crates", "--watch", "Cargo.toml", "--watch", "Cargo.lock", "--ignore", ".cargo", "--ignore", "target", "--ignore", "storage", "cargo", "run", "--", "--dev"]
