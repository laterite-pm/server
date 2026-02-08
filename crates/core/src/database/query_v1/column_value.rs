// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;
use sqlx::{postgres::PgRow, Row};
use uuid::Uuid;

use crate::{database::query_v1::QueryValue, utils::error::LateriteError};

/// Extracts a column value from a PostgreSQL row and converts it to a `QueryValue`.
///
/// This function attempts to extract a value from the specified column in a PostgreSQL row
/// by trying multiple type conversions in a specific order. The function will return the
/// first successful type match, allowing for flexible type handling.
///
/// # Type Detection Order
///
/// The function attempts to extract the value in the following order:
/// 1. `Option<String>` - If present and not `None`, returns `QueryValue::String`
/// 2. `i32` - Returns `QueryValue::Integer`
/// 3. `i64` - Converts to `i32` and returns `QueryValue::Integer`
/// 4. `bool` - Returns `QueryValue::Bool`
/// 5. `String` - Returns `QueryValue::String`
/// 6. `serde_json::Value` - Returns `QueryValue::Json`
/// 7. `Uuid` - Converts to string and returns `QueryValue::String`
///
/// # Arguments
///
/// * `row` - A reference to the PostgreSQL row (`PgRow`) to extract the value from
/// * `column` - The name of the column to extract the value from
///
/// # Returns
///
/// Returns `Ok(QueryValue)` if the column value was successfully extracted and converted,
/// or `Err(LateriteError)` if the column type could not be determined or the column
/// doesn't exist.
///
/// # Examples
///
/// ```rust
/// use sqlx::postgres::PgRow;
/// use sqlx::Row;
///
/// // Assuming you have a PgRow from a query result
/// let row: PgRow = /* ... */;
/// match get_column_value(&row, "user_id") {
///     Ok(QueryValue::Integer(id)) => println!("User ID: {}", id),
///     Ok(QueryValue::String(name)) => println!("Name: {}", name),
///     Err(e) => eprintln!("Error: {}", e.message),
/// }
/// ```
pub fn get_column_value(row: &PgRow, column: &str) -> Result<QueryValue, LateriteError> {
    if let Ok(v) = row.try_get::<Option<String>, _>(column) {
        if let Some(s) = v {
            return Ok(QueryValue::String(s));
        }
    }

    if let Ok(v) = row.try_get::<i32, _>(column) {
        return Ok(QueryValue::Integer(v));
    }

    if let Ok(v) = row.try_get::<i64, _>(column) {
        return Ok(QueryValue::Integer(v as i32));
    }

    if let Ok(v) = row.try_get::<bool, _>(column) {
        return Ok(QueryValue::Bool(v));
    }

    if let Ok(v) = row.try_get::<String, _>(column) {
        return Ok(QueryValue::String(v));
    }

    if let Ok(v) = row.try_get::<Value, _>(column) {
        return Ok(QueryValue::Json(v));
    }

    if let Ok(v) = row.try_get::<Uuid, _>(column) {
        return Ok(QueryValue::String(v.to_string()));
    }

    Err(LateriteError {
        message: format!("Unable to determine type for column: {}", column),
        error: "unknown-column-type".to_string(),
        ..Default::default()
    })
}
