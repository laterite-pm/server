// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

/// Returns a full name when at least the first name is known.
pub fn display_name(first_name: Option<&str>, last_name: Option<&str>) -> Option<String> {
    match (first_name, last_name) {
        (Some(first), Some(last)) => Some(format!("{first} {last}")),
        (Some(first), None) => Some(first.to_string()),
        _ => None,
    }
}

/// Up to two uppercase initials, taken from the names `display_name` would use.
pub fn initials(first_name: Option<&str>, last_name: Option<&str>) -> String {
    let initials: String = match (first_name, last_name) {
        (Some(first), Some(last)) => first.chars().take(1).chain(last.chars().take(1)).collect(),
        (Some(first), None) => first.chars().take(2).collect(),
        _ => String::new(),
    };
    initials.to_uppercase()
}
