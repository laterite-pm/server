// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value as JsonValue;

use crate::{
    database::query_v1::{
        bind_value_to_query, get_column_value, value::FromJsonValue, QueryValue,
    },
    utils::error::LateriteError,
    AppState,
};

pub struct Insert<'a, T>
where
    T: serde::Serialize,
{
    pub table: &'a str,
    pub data: T,
    pub state: &'a AppState,
    pub return_column: Option<String>,
}

impl<'a, T> Insert<'a, T>
where
    T: serde::Serialize,
{
    pub fn new(table: &'a str, state: &'a AppState, data: T) -> Self {
        Self {
            table,
            data,
            state,
            return_column: None,
        }
    }

    pub fn return_column<S: Into<String>>(mut self, column: S) -> Self {
        self.return_column = Some(column.into());
        self
    }

    pub fn build(&self) -> Result<(String, Vec<QueryValue>), LateriteError> {
        let prefix = &self.state.config.database.table_prefix;
        let mut query = format!("INSERT INTO {prefix}_{}", &self.table);
        let mut values: Vec<QueryValue> = Vec::new();

        let serialized = serde_json::to_value(&self.data).map_err(|e| LateriteError {
            message: format!("Failed to serialize data: {}", e),
            error: "serialization-error".to_string(),
            ..Default::default()
        })?;

        let serialized = serialized.as_object().ok_or_else(|| LateriteError {
            message: "Data must be serializable to JSON".to_string(),
            error: "invalid-data-type".to_string(),
            ..Default::default()
        })?;

        if serialized.is_empty() {
            return Err(LateriteError {
                message: "The request was made without any data to insert".to_string(),
                error: "no-data-to-insert".to_string(),
                ..Default::default()
            });
        }

        let mut columns_string = String::new();
        let mut values_string = String::new();
        let mut param_index = 1;

        for (key, value_raw) in serialized.iter() {
            values.push(QueryValue::from_json_value(value_raw)?);

            if key.ends_with("_id") {
                values_string = format!("{values_string}${param_index}::uuid,");
            } else {
                values_string = format!("{values_string}${param_index},");
            }

            columns_string = format!("{columns_string}{key},");
            param_index += 1;
        }

        // Remove trailing comma (always added after columns and values)
        columns_string.pop();
        values_string.pop();

        query = format!("{query} ({columns_string}) VALUES ({values_string})");

        if let Some(column) = &self.return_column {
            query = format!("{query} RETURNING {column}");
        };

        Ok((query, values))
    }

    pub async fn insert(&self) -> Result<Option<String>, LateriteError> {
        let build = &self.build()?;
        let mut q = sqlx::query(&build.0);

        for item in &build.1 {
            q = bind_value_to_query::<JsonValue>(item, q);
        }

        let return_value = match &self.return_column {
            Some(c) => {
                let row = q.fetch_one(&self.state.db_pool).await?;
                let v = match get_column_value(&row, c.as_str())? {
                    QueryValue::Integer(v) => Some(v.to_string()),
                    QueryValue::String(v) => Some(v.to_string()),
                    QueryValue::Bool(v) => Some(v.to_string()),
                    QueryValue::Json(v) => Some(v.to_string()),
                    QueryValue::DateTime(v) => Some(v.to_string()),
                    QueryValue::Lateral(v) => Some(v.to_string()),
                    QueryValue::None => None,
                };
                v
            }
            None => {
                q.execute(&self.state.db_pool).await?;
                None
            }
        };

        Ok(return_value)
    }
}
