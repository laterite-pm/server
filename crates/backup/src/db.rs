// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use chrono::Utc;
use laterite_core::{config::ConfigDatabase, utils::LateriteError};
use tokio::process::Command;
use uuid::Uuid;

struct RestoreTempDir(PathBuf);

impl Drop for RestoreTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn create_restore_script() -> Result<(RestoreTempDir, PathBuf), LateriteError> {
    let dir = std::env::temp_dir().join(format!("laterite-restore-{}", Uuid::new_v4()));

    let mut dir_builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    dir_builder.mode(0o700);
    dir_builder.create(&dir).map_err(|e| LateriteError {
        message: format!("Failed to create temporary restore directory: {e}"),
        error: "backup-restore-error".to_string(),
    })?;

    let guard = RestoreTempDir(dir);
    let script_path = guard.0.join("restore.sql");

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(&script_path).map_err(|e| LateriteError {
        message: format!("Failed to create temporary restore script: {e}"),
        error: "backup-restore-error".to_string(),
    })?;

    Ok((guard, script_path))
}

/// Dumps `db` in `pg_dump` custom format to `<directory>/<database>/` and
/// returns the path of the dump.
///
/// `host` and `port` are passed separately from `db` so callers can connect
/// through a different address than the one in the config.
pub async fn dump_db(db: &ConfigDatabase, directory: &Path) -> Result<PathBuf, LateriteError> {
    let directory = directory.join(&db.database);

    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to prepare backup directory: {e}"),
            error: "backup-directory-error".to_string(),
        })?;

    let filepath = directory.join(format!(
        "{}-{}.dump",
        db.database,
        Utc::now().format("%Y%m%d-%H%M%S")
    ));

    // Dump to a temp name so an interrupted run never leaves a file that looks complete.
    let tmp_path = filepath.with_extension("dump.tmp");

    let output = Command::new("pg_dump")
        .arg("--format=custom")
        .arg("--no-password")
        .arg("--host")
        .arg(&db.host)
        .arg("--port")
        .arg(db.port.to_string())
        .arg("--username")
        .arg(&db.username)
        .arg("--dbname")
        .arg(&db.database)
        .arg("--file")
        .arg(&tmp_path)
        .env("PGPASSWORD", &db.password)
        .output()
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to run pg_dump: {e}"),
            error: "backup-dump-error".to_string(),
        })?;

    if !output.status.success() {
        let _ = tokio::fs::remove_file(&tmp_path).await;

        return Err(LateriteError {
            message: format!(
                "pg_dump failed for {}: {}",
                db.database,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            error: "backup-dump-error".to_string(),
        });
    }

    tokio::fs::rename(&tmp_path, &filepath)
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to finalize backup file: {e}"),
            error: "backup-dump-error".to_string(),
        })?;

    Ok(filepath)
}

/// Restores a `pg_dump` custom format dump into `db`, replacing everything in the `public` schema.
///
/// Runs in a single transaction, so a failed restore leaves the database untouched.
pub async fn restore_db(db: &ConfigDatabase, filepath: &Path) -> Result<(), LateriteError> {
    // Converted to SQL up front. Piping pg_restore into psql would commit a
    // half-restored database if pg_restore died midway.
    let (_temp_dir, script_path) = create_restore_script()?;

    let output = Command::new("pg_restore")
        // The dump may come from an environment with a different database user.
        .arg("--no-owner")
        .arg("--no-acl")
        .arg("--file")
        .arg(&script_path)
        .arg(filepath)
        .output()
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to run pg_restore: {e}"),
            error: "backup-restore-error".to_string(),
        })?;

    if !output.status.success() {
        return Err(LateriteError {
            message: format!(
                "pg_restore failed for {}: {}",
                filepath.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            error: "backup-restore-error".to_string(),
        });
    }

    // The schema is dropped as a whole instead of using `pg_restore --clean`,
    // which fails when the database has objects the dump doesn't know about
    // that depend on ones it does.
    let output = Command::new("psql")
        .arg("--single-transaction")
        .arg("--set")
        .arg("ON_ERROR_STOP=1")
        .arg("--quiet")
        .arg("--no-psqlrc")
        .arg("--no-password")
        .arg("--host")
        .arg(&db.host)
        .arg("--port")
        .arg(db.port.to_string())
        .arg("--username")
        .arg(&db.username)
        .arg("--dbname")
        .arg(&db.database)
        .arg("--command")
        .arg("DROP SCHEMA IF EXISTS public CASCADE; CREATE SCHEMA public;")
        .arg("--file")
        .arg(&script_path)
        .env("PGPASSWORD", &db.password)
        .stdout(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to run psql: {e}"),
            error: "backup-restore-error".to_string(),
        })?;

    if !output.status.success() {
        return Err(LateriteError {
            message: format!(
                "Restore failed for {}: {}",
                db.database,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            error: "backup-restore-error".to_string(),
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn restore_temp_script_is_private_random_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt;

        let (dir_a, script_a) = create_restore_script().unwrap();
        let (dir_b, script_b) = create_restore_script().unwrap();

        assert_ne!(dir_a.0, dir_b.0);
        assert_eq!(std::fs::metadata(&dir_a.0).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&script_a).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(script_b.exists());

        let removed_dir = dir_a.0.clone();
        drop(dir_a);
        assert!(!removed_dir.exists());
        assert!(!script_a.exists());
    }
}
