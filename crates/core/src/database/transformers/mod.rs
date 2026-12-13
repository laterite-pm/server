// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::future::Future;
use std::pin::Pin;


mod editor;

use crate::{database::query_v1::JsonRow, utils::error::LateriteError, AppState};

/// Boxed, `Send`-able future returned by a transformer implementation.
pub type TransformFut<'a> = Pin<Box<dyn Future<Output = Result<(), LateriteError>> + Send + 'a>>;

pub type TransformerFn = for<'a> fn(
    rows: &'a mut [JsonRow],
    column: &'a str,
    owner_column: &'a str,
    state: &'a AppState,
) -> TransformFut<'a>;

/// Registry of server-side response transformers.
///
/// Each entry is `(table, column, owner_column, transformer)`. The transformer
/// runs inside `Select::fetch_all` / `fetch_one` when the result type is
/// `JsonRow`, `table` was involved in the query (base or joined), and `column`
/// is present on at least one row.
///
/// `owner_column` holds the id of the resource the files in `column` are
/// attached to: the task, for a comment as well. A query has to select it next
/// to `column`, or the images in `column` come back without URLs.
pub const TRANSFORMERS: &[(&str, &str, &str, TransformerFn)] = &[
    ("tasks", "task_description", "task_id", editor::editor_value_transformer),
    ("comments", "comment_body", "comment_associated_id", editor::editor_value_transformer),
];
