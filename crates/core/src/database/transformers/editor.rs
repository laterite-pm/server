// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    {
        database::{
            query::{col, Join, Select},
            query_v1::JsonRow,
            transformers::TransformFut,
        },
        storage::create_authenticated_image_urls,
    },
    AppState,
};

#[derive(FromRow)]
struct AttachedVariant {
    file_association_associated_id: Uuid,
    file_association_file_id: Uuid,
    variant_id: Uuid,
    variant_label: String,
}

struct Image<'a> {
    owner_id: Uuid,
    file_id: Uuid,
    node: &'a mut Value,
}

/// Gives the image nodes in `column` signed URLs for their variants.
///
/// An image is only signed when its file is attached to the resource in
/// `owner_column`. Signing by `fileId` alone would hand out a URL for any
/// file whose id someone pastes into their own content. A row selected
/// without `owner_column` gets no URLs.
pub fn editor_value_transformer<'a>(
    rows: &'a mut [JsonRow],
    column: &'a str,
    owner_column: &'a str,
    state: &'a AppState,
) -> TransformFut<'a> {
    Box::pin(async move {
        let mut images: Vec<Image> = Vec::new();

        for row in rows.iter_mut() {
            let owner_id = row
                .0
                .get(owner_column)
                .and_then(Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok());

            let Some(content) = row.0.get_mut(column) else {
                continue;
            };

            let mut nodes = Vec::new();
            collect_image_nodes(content, &mut nodes);

            for (file_id, node) in nodes {
                // The client saves the URLs it was given along with the content.
                if let Some(node) = node.as_object_mut() {
                    node.remove("urls");
                }

                if let Some(owner_id) = owner_id {
                    images.push(Image { owner_id, file_id, node });
                }
            }
        }

        if images.is_empty() {
            return Ok(());
        }

        let owner_ids: Vec<Uuid> = images
            .iter()
            .map(|image| image.owner_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let file_ids: Vec<Uuid> = images
            .iter()
            .map(|image| image.file_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        // Matches any of the owners with any of the files. The lookup below
        // only takes the variants of a file attached to the image's own owner.
        let attached = Select::new("file_associations", state)
            .columns(["file_association_associated_id", "file_association_file_id"])
            .filter(col("file_association_associated_id").in_values(&owner_ids))
            .filter(col("file_association_file_id").in_values(&file_ids))
            .join(Some(
                Join::inner("media_variants", "file_association_file_id", "variant_media_id")
                    .columns(["variant_id", "variant_label"]),
            ))
            .limit(100_000)
            .fetch_all::<AttachedVariant>()
            .await?;

        let mut variants: HashMap<(Uuid, Uuid), Vec<(String, Uuid)>> = HashMap::new();
        for variant in attached {
            variants
                .entry((
                    variant.file_association_associated_id,
                    variant.file_association_file_id,
                ))
                .or_default()
                .push((variant.variant_label, variant.variant_id));
        }

        for image in images {
            let Some(variants) = variants.get(&(image.owner_id, image.file_id)) else {
                continue;
            };

            let urls = create_authenticated_image_urls(
                &state.auth_keys.encoding_key,
                image.file_id,
                variants,
            )?;
            image.node["urls"] = serde_json::to_value(urls)?;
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
