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
    state: &'a AppState,
) -> TransformFut<'a>;

/// Registry of server-side response transformers.
///
/// Each entry is a `(table, column, transformer)` triple. The transformer runs
/// inside `Select::fetch_all` / `fetch_one` when the result type is `JsonRow`,
/// `table` was involved in the query (base or joined), and `column` is present
/// on at least one row.
///
/// To add a transformer: write a helper function with the signature of
/// [`TransformerFn`] (see [`task_description`] as the template) and append a
/// new triple here. No other changes needed.
pub const TRANSFORMERS: &[(&str, &str, TransformerFn)] = &[
    ("tasks", "task_description", editor::editor_value_transformer),
    ("comments", "comment_body", editor::editor_value_transformer),
];
