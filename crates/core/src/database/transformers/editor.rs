// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    {
        database::{
            query::{col, Select},
            query_v1::JsonRow,
            transformers::TransformFut,
        },
        storage::create_authenticated_image_urls,
    },
    AppState,
};

#[derive(FromRow)]
struct VariantRow {
    variant_media_id: Uuid,
    variant_id: Uuid,
    variant_label: String,
}

pub fn editor_value_transformer<'a>(
    rows: &'a mut [JsonRow],
    column: &'a str,
    state: &'a AppState,
) -> TransformFut<'a> {
    Box::pin(async move {
        let mut image_nodes: Vec<(Uuid, &mut Value)> = Vec::new();
        for row in rows.iter_mut() {
            collect_image_nodes(&mut row.0[column], &mut image_nodes);
        }

        if image_nodes.is_empty() {
            return Ok(());
        }

        let mut file_ids: Vec<Uuid> = image_nodes.iter().map(|(id, _)| *id).collect();
        file_ids.sort();
        file_ids.dedup();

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

        let mut urls_by_file: HashMap<Uuid, Value> = HashMap::new();
        for (file_id, variants) in &variants_by_file {
            let urls =
                create_authenticated_image_urls(&state.auth_keys.encoding_key, *file_id, variants)?;
            urls_by_file.insert(*file_id, serde_json::to_value(urls).unwrap());
        }

        for (file_id, node) in image_nodes {
            let Some(urls) = urls_by_file.get(&file_id) else {
                continue;
            };
            let Value::Object(map) = node else { continue };
            map.insert("urls".to_string(), urls.clone());
        }

        Ok(())
    })
}

fn collect_image_nodes<'a>(node: &'a mut Value, out: &mut Vec<(Uuid, &'a mut Value)>) {
    let image_id: Option<Uuid> = (|| {
        let map = node.as_object()?;
        if map.get("type")?.as_str()? != "image" {
            return None;
        }
        Uuid::parse_str(map.get("fileId")?.as_str()?).ok()
    })();

    if let Some(id) = image_id {
        out.push((id, node));
        return;
    }

    match node {
        Value::Object(map) => {
            for value in map.values_mut() {
                collect_image_nodes(value, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_image_nodes(item, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIRST: &str = "3f2504e0-4f89-41d3-9a0c-0305e82c3301";
    const SECOND: &str = "9b2d7c1a-5e4f-4a6b-8c3d-1f0e2d3c4b5a";

    /// A document whose top-level blocks are the given nodes.
    fn document(blocks: Value) -> Value {
        json!({ "root": { "children": blocks } })
    }

    fn image(file_id: impl Into<Value>) -> Value {
        json!({ "type": "image", "fileId": file_id.into() })
    }

    fn text(content: &str) -> Value {
        json!({ "type": "text", "text": content })
    }

    /// The image nodes `value` holds, with their file ids, in document order.
    fn images(value: &mut Value) -> Vec<(Uuid, &mut Value)> {
        let mut nodes = Vec::new();
        collect_image_nodes(value, &mut nodes);
        nodes
    }

    fn image_ids(value: &mut Value) -> Vec<String> {
        images(value)
            .iter()
            .map(|(id, _)| id.to_string())
            .collect()
    }

    #[test]
    fn images_are_found_wherever_they_are_nested() {
        let mut content = document(json!([
            image(FIRST),
            {
                "type": "list",
                "children": [{
                    "type": "listitem",
                    "children": [{ "type": "paragraph", "children": [image(SECOND)] }],
                }],
            },
        ]));

        assert_eq!(image_ids(&mut content), [FIRST, SECOND]);
    }

    #[test]
    fn the_nodes_it_hands_back_are_the_images_themselves() {
        let mut content = document(json!([{
            "type": "paragraph",
            "children": [image(FIRST), text(" and "), image(SECOND)],
        }]));

        // What the transformer does with them: add the URLs to the node.
        for (_, node) in images(&mut content) {
            node["urls"] = json!({ "md": "url" });
        }

        assert_eq!(
            content,
            document(json!([{
                "type": "paragraph",
                "children": [
                    { "type": "image", "fileId": FIRST, "urls": { "md": "url" } },
                    text(" and "),
                    { "type": "image", "fileId": SECOND, "urls": { "md": "url" } },
                ],
            }]))
        );
    }

    #[test]
    fn an_image_without_a_valid_file_id_is_skipped() {
        let mut content = document(json!([{
            "type": "paragraph",
            // one still uploading, one with an id that means nothing
            "children": [image(json!(null)), image(json!("not-a-uuid")), image(FIRST)],
        }]));

        assert_eq!(image_ids(&mut content), [FIRST]);
    }

    #[test]
    fn only_image_nodes_count() {
        let mut content = document(json!([{
            "type": "paragraph",
            // A node of another type with a file id is walked into, not collected.
            "children": [{ "type": "file", "fileId": FIRST, "children": [image(SECOND)] }],
        }]));

        assert_eq!(image_ids(&mut content), [SECOND]);
    }

    #[test]
    fn content_without_images_gives_nothing() {
        let text_only = document(json!([{
            "type": "paragraph",
            "children": [text("Hello")],
        }]));

        for mut content in [json!(null), json!("a state stored as a string"), json!(7), text_only]
        {
            assert!(image_ids(&mut content).is_empty(), "{content}");
        }
    }
}
