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
