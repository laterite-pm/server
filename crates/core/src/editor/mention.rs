// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::editor::nodes::{is_element_node, is_mention_node};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Mention {
    pub user_id: String,
    pub display_name: String,
}

fn extract_mention(node: &Value) -> Vec<Mention> {
    if is_mention_node(node) {
        let user_id = node
            .get("userId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let display_name = node
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        return vec![Mention {
            user_id,
            display_name,
        }];
    }

    if is_element_node(node) {
        return node
            .get("children")
            .and_then(Value::as_array)
            .map(|children| {
                children
                    .iter()
                    .flat_map(extract_mention)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
    }

    Vec::new()
}

pub fn get_editor_mentions(editor_state: &Value) -> Vec<Mention> {
    editor_state
        .get("root")
        .and_then(|root| root.get("children"))
        .and_then(Value::as_array)
        .map(|children| {
            children
                .iter()
                .flat_map(extract_mention)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}
