// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::editor::nodes::{is_element_node, is_mention_node};
use serde_json::Value;

fn extract_text(node: &Value, out: &mut String) {
    if is_mention_node(node) {
        if let Some(name) = node.get("displayName").and_then(Value::as_str) {
            out.push('@');
            out.push_str(name);
        }
        return;
    }

    if let Some(text) = node.get("text").and_then(Value::as_str) {
        out.push_str(text);
        return;
    }

    if is_element_node(node) {
        // Nodes with children of their own that follow each other, like the items
        // of a list, are blocks, so each starts a new line.
        let mut after_element = false;

        for child in node["children"].as_array().into_iter().flatten() {
            if is_element_node(child) {
                if after_element {
                    out.push('\n');
                }

                after_element = true;
            }

            extract_text(child, out);
        }
    }
}

/// Flattens an editor document to plain text, one line per block. Blocks nested
/// inside one, such as the items of a list, each get a line of their own.
pub fn get_editor_text(editor_state: &Value) -> String {
    editor_state
        .get("root")
        .and_then(|root| root.get("children"))
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .map(|block| {
                    let mut line = String::new();
                    extract_text(block, &mut line);
                    line
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Non-empty, trimmed lines of `get_editor_text`.
pub fn get_editor_paragraphs(editor_state: &Value) -> Vec<String> {
    get_editor_text(editor_state)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}
