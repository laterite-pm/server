// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use clap::Parser;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Run in development mode (use local config.toml)
    #[arg(long)]
    dev: bool,
}

fn main() -> std::io::Result<()> {
    let args = Args::parse();
    laterite_api::run(args.dev)
}
