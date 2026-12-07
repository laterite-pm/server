// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{postgres::PgRow, Column, FromRow, Row};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRow(pub serde_json::Value);

impl std::ops::Deref for JsonRow {
    type Target = serde_json::Value;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'r> FromRow<'r, PgRow> for JsonRow {
    fn from_row(row: &'r PgRow) -> Result<Self, sqlx::Error> {
        let mut obj = Map::new();

        for (i, column) in row.columns().iter().enumerate() {
            let column_name = column.name().to_string();

            let value = match row.try_get::<Option<String>, _>(i) {
                Ok(Some(v)) => Value::String(v),
                Ok(None) => Value::Null,
                Err(_) => {
                    if let Ok(v) = row.try_get::<i32, _>(i) {
                        Value::Number(v.into())
                    } else if let Ok(v) = row.try_get::<i64, _>(i) {
                        Value::Number(v.into())
                    } else if let Ok(v) = row.try_get::<f32, _>(i) {
                        Value::Number(
                            serde_json::Number::from_f64(v as f64)
                                .unwrap_or(serde_json::Number::from(0)),
                        )
                    } else if let Ok(v) = row.try_get::<f64, _>(i) {
                        Value::Number(
                            serde_json::Number::from_f64(v).unwrap_or(serde_json::Number::from(0)),
                        )
                    } else if let Ok(v) = row.try_get::<bool, _>(i) {
                        Value::Bool(v)
                    } else if let Ok(v) = row.try_get::<chrono::DateTime<chrono::Utc>, _>(i) {
                        Value::String(v.to_rfc3339())
                    } else if let Ok(v) = row.try_get::<chrono::NaiveDateTime, _>(i) {
                        Value::String(v.format("%Y-%m-%d %H:%M:%S").to_string())
                    } else if let Ok(v) = row.try_get::<chrono::NaiveDate, _>(i) {
                        Value::String(v.format("%Y-%m-%d").to_string())
                    } else if let Ok(v) = row.try_get::<uuid::Uuid, _>(i) {
                        Value::String(v.to_string())
                    } else if let Ok(v) = row.try_get::<serde_json::Value, _>(i) {
                        v
                    } else {
                        Value::Null
                    }
                }
            };

            obj.insert(column_name, value);
        }

        Ok(JsonRow(Value::Object(obj)))
    }
}
