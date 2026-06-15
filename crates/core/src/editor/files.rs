// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    {
        database::query::{col, Select},
        editor::nodes::{is_element_node, is_file_node},
        storage::create_authenticated_image_urls,
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct VariantRow {
    variant_media_id: Uuid,
    variant_id: Uuid,
    variant_label: String,
}

#[derive(Serialize)]
pub struct EditorFile {
    pub file_id: Uuid,
    pub urls: HashMap<String, String>,
}

fn extract_file_id(node: &Value) -> Vec<Uuid> {
    if is_file_node(node) {
        return node
            .get("fileId")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .into_iter()
            .collect();
    }

    if is_element_node(node) {
        return node
            .get("children")
            .and_then(Value::as_array)
            .map(|children| children.iter().flat_map(extract_file_id).collect())
            .unwrap_or_default();
    }

    Vec::new()
}

fn collect_file_ids(editor_state: &Value) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = editor_state
        .get("root")
        .and_then(|root| root.get("children"))
        .and_then(Value::as_array)
        .map(|children| children.iter().flat_map(extract_file_id).collect())
        .unwrap_or_default();

    ids.sort();
    ids.dedup();
    ids
}

/// Wraps editor content as `{content, files}`. `files` lists every node with a
/// `fileId` found inside the content, each carrying short-lived authenticated
/// variant URLs.
pub async fn wrap_editor_content(
    state: &AppState,
    editor_state: Value,
) -> Result<Value, LateriteError> {
    let file_ids = collect_file_ids(&editor_state);

    if file_ids.is_empty() {
        return Ok(json!({
            "content": editor_state,
            "files": Vec::<EditorFile>::new(),
        }));
    }

    let variants = Select::new("media_variants", state)
        .columns(["variant_media_id", "variant_id", "variant_label"])
        .filter(col("variant_media_id").in_values(&file_ids))
        .limit(1000)
        .fetch_all::<VariantRow>()
        .await?;

    let mut variants_by_file: HashMap<Uuid, Vec<(String, Uuid)>> = HashMap::new();
    for v in variants {
        variants_by_file
            .entry(v.variant_media_id)
            .or_default()
            .push((v.variant_label, v.variant_id));
    }

    let mut files = Vec::with_capacity(file_ids.len());

    for file_id in file_ids {
        let Some(variants) = variants_by_file.get(&file_id) else {
            continue;
        };
        let urls =
            create_authenticated_image_urls(&state.auth_keys.encoding_key, file_id, variants)?;
        files.push(EditorFile { file_id, urls });
    }

    Ok(json!({
        "content": editor_state,
        "files": files,
    }))
}
