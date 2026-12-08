// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Combines the version files in `db/` into one AlphaDB version source, which
//! `db migrate` embeds so the binary can migrate without the repository.

use std::{env, fs, path::PathBuf};

use alphadb::{prelude::Get, version_source::build_version_source_from_dir};

fn main() {
    let source_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../db");

    println!("cargo:rerun-if-changed={}", source_dir.display());

    let version_source = match build_version_source_from_dir(&source_dir) {
        Ok(version_source) => version_source,
        Err(e) => panic!("invalid version source in {}: {}", source_dir.display(), e.message()),
    };

    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("version_source.json"),
        version_source.to_string(),
    )
    .unwrap();
}
