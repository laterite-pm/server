// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;

pub fn is_mention_node(node: &Value) -> bool {
    node.get("type")
        .and_then(Value::as_str)
        .map(|t| t == "mention")
        .unwrap_or(false)
}

pub fn is_file_node(node: &Value) -> bool {
    node.get("fileId").and_then(Value::as_str).is_some()
}

pub fn is_element_node(node: &Value) -> bool {
    node.get("children").map(|c| c.is_array()).unwrap_or(false)
}
