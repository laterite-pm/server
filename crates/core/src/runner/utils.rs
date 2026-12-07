// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Days, Utc};

pub fn get_cutoff(days: impl Into<u64>) -> DateTime<Utc> {
    Utc::now() - Days::new(days.into())
}
