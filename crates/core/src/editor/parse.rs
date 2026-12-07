// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;

/// Accepts an editor state stored either as JSON or as a JSON-encoded string.
pub fn parse_editor_state(value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::String(raw) => serde_json::from_str(raw).ok(),
        other => Some(other.clone()),
    }
}
