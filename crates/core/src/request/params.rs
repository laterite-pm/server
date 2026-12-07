// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

/// A query-parameter value holding a comma-separated list, e.g.
/// `?columns=first_name,last_name,user_id`.
///
/// Deserializes transparently from the raw query string, and can be split
/// into a `Vec<String>` with [`CommaSeparated::to_vec`].
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(transparent)]
pub struct CommaSeparated(String);

impl CommaSeparated {
    /// Splits the raw value on commas, trimming whitespace and dropping empty
    /// entries.
    pub fn to_vec(&self) -> Vec<String> {
        self.0
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}
