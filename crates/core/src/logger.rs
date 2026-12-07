// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use chrono::{SecondsFormat, Utc};
use log::{Level, Log, Metadata, Record};

use crate::config::ConfigLog;

pub struct FileLogger {
    error_log: Option<Mutex<File>>,
    app_log: Option<Mutex<File>>,
    risk_log: Option<Mutex<File>>,
    access_log: Option<Mutex<File>>,
    backup_log: Option<Mutex<File>>,
}

/// A file that can't be opened is reported once and skipped, so a bad path
/// costs that log file but never stops the server.
fn open_log_file(path: &Path) -> Option<Mutex<File>> {
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("Unable to create log directory {}: {e}", parent.display());
            return None;
        }
    }

    match OpenOptions::new().create(true).append(true).open(path) {
        Ok(file) => Some(Mutex::new(file)),
        Err(e) => {
            eprintln!("Unable to open log file {}: {e}", path.display());
            None
        }
    }
}

impl FileLogger {
    pub fn new(config: &ConfigLog) -> Self {
        Self {
            error_log: open_log_file(&config.location.join("laterite-error.log")),
            app_log: open_log_file(&config.location.join("laterite-app.log")),
            risk_log: open_log_file(&config.location.join("laterite-risk.log")),
            access_log: config
                .access_log
                .then(|| open_log_file(&config.location.join("laterite-access.log")))
                .flatten(),
            backup_log: open_log_file(&config.location.join("laterite-backup.log")),
        }
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Info
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }

        let line = format!(
            "[{} {} {}] {}\n",
            Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            record.level(),
            record.target(),
            record.args()
        );

        eprint!("{line}");

        let file = if record.target() == "risk" {
            &self.risk_log
        } else if record.target() == "access" {
            &self.access_log
        } else if record.target() == "backup" {
            &self.backup_log
        } else if record.level() == Level::Error {
            &self.error_log
        } else {
            &self.app_log
        };

        if let Some(file) = file {
            if let Ok(mut file) = file.lock() {
                let _ = file.write_all(line.as_bytes());
            }
        }
    }

    fn flush(&self) {}
}
