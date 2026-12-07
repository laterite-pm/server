// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value as JsonValue;
use sqlx::{postgres::PgArguments, query::Query, Postgres};

use crate::utils::error::LateriteError;

/// Represents the value types that can be used in database queries.
///
/// This enum defines the supported value types for query parameters and conditions.
/// Values are used in WHERE clause comparisons, INSERT statements, UPDATE statements,
/// and other database operations. The enum values are serialized/deserialized
/// for JSON communication.
///
/// # Variants
///
/// - `String(String)`: A string value for text comparisons and operations
/// - `Lateral(String)`: A string value representing a table.column to compare against
/// - `Integer(i32)`: An integer value for numeric comparisons and operations
/// - `Bool(bool)`: A boolean value for boolean comparisons and operations
/// - `Json(JsonValue)`: A JSON value for complex data structures
/// - `None`: Represents a NULL value or absence of a value in the database
///
/// # Examples
///
/// ```rust
/// let string_val = QueryValue::String("test".to_string());
/// let int_val = QueryValue::Integer(42);
/// let bool_val = QueryValue::Bool(true);
/// let null_val = QueryValue::None;
/// ```
#[derive(Serialize, Clone, Debug, Eq, PartialEq)]
pub enum QueryValue {
    String(String),
    Lateral(String),
    Integer(i32),
    Bool(bool),
    Json(JsonValue),
    DateTime(DateTime<Utc>),
    None,
}

impl<'de> Deserialize<'de> for QueryValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let json_value = JsonValue::deserialize(deserializer)?;

        match json_value {
            JsonValue::String(s) => {
                // Check if string matches datetime format: "2026-01-17T14:14:06.895130356Z"
                if s.len() >= 20
                    && s.contains('T')
                    && (s.ends_with('Z') || s.contains('+') || s.contains('-'))
                {
                    if let Ok(parsed_datetime) = s.parse::<DateTime<Utc>>() {
                        return Ok(QueryValue::DateTime(parsed_datetime));
                    }
                }
                Ok(QueryValue::String(s))
            }
            JsonValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
                        Ok(QueryValue::Integer(i as i32))
                    } else {
                        Err(serde::de::Error::custom(format!(
                            "Integer value {} out of range for i32",
                            i
                        )))
                    }
                } else {
                    Err(serde::de::Error::custom("Number must be an integer"))
                }
            }
            JsonValue::Bool(b) => Ok(QueryValue::Bool(b)),
            JsonValue::Null => Ok(QueryValue::None),
            JsonValue::Object(_) | JsonValue::Array(_) => Ok(QueryValue::Json(json_value)),
        }
    }
}

impl From<i32> for QueryValue {
    /// Converts an `i32` integer into a `QueryValue::Integer`.
    ///
    /// # Arguments
    ///
    /// * `value` - The integer value to convert
    ///
    /// # Returns
    ///
    /// A `QueryValue::Integer` variant containing the provided integer.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value: QueryValue = 42.into();
    /// ```
    fn from(value: i32) -> Self {
        QueryValue::Integer(value)
    }
}

impl From<String> for QueryValue {
    /// Converts a `String` into a `QueryValue::String`.
    ///
    /// # Arguments
    ///
    /// * `value` - The string value to convert
    ///
    /// # Returns
    ///
    /// A `QueryValue::String` variant containing the provided string.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value: QueryValue = "test".to_string().into();
    /// ```
    fn from(value: String) -> Self {
        QueryValue::String(value)
    }
}

impl From<&str> for QueryValue {
    /// Converts a string slice (`&str`) into a `QueryValue::String`.
    ///
    /// This implementation clones the string slice into an owned `String`.
    ///
    /// # Arguments
    ///
    /// * `value` - The string slice to convert
    ///
    /// # Returns
    ///
    /// A `QueryValue::String` variant containing an owned copy of the string slice.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value: QueryValue = "test".into();
    /// ```
    fn from(value: &str) -> Self {
        QueryValue::String(value.to_owned())
    }
}

impl From<JsonValue> for QueryValue {
    /// Converts a `JsonValue` into a `QueryValue::Json`.
    ///
    /// # Arguments
    ///
    /// * `value` - The JSON value to convert
    ///
    /// # Returns
    ///
    /// A `QueryValue::Json` variant containing the provided JSON value.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let json = serde_json::json!({"key": "value"});
    /// let value: QueryValue = json.into();
    /// ```
    fn from(value: JsonValue) -> Self {
        QueryValue::Json(value)
    }
}

/// A trait for extracting typed values from `QueryValue`.
///
/// This trait provides a type-safe way to extract specific value types
/// from `QueryValue` enum variants. Implementations return `Some(value)` if
/// the variant matches the requested type, or `None` otherwise.
///
/// # Type Parameters
///
/// * `T` - The target type to extract (e.g., `String`, `i32`, or `bool`)
///
/// # Examples
///
/// ```rust
/// let value = QueryValue::String("test".to_string());
/// let str_value: Option<String> = value.to_value();
/// assert_eq!(str_value, Some("test".to_string()));
///
/// let int_value = QueryValue::Integer(42);
/// let extracted: Option<i32> = int_value.to_value();
/// assert_eq!(extracted, Some(42));
/// ```
pub trait ToValue<T> {
    /// Extracts a typed value from `QueryValue` if the variant matches the requested type.
    ///
    /// # Returns
    ///
    /// Returns `Some(value)` if the `QueryValue` variant matches the requested type `T`,
    /// or `None` if the variant does not match.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value = QueryValue::String("hello".to_string());
    /// assert_eq!(value.to_value::<String>(), Some("hello".to_string()));
    /// assert_eq!(value.to_value::<i32>(), None);
    /// ```
    fn to_value(&self) -> Option<T>;
}

impl ToValue<String> for QueryValue {
    /// Extracts a `String` value from `QueryValue` if it is a `String` variant.
    ///
    /// # Returns
    ///
    /// Returns `Some(String)` if the `QueryValue` is a `String` variant,
    /// otherwise returns `None`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value = QueryValue::String("test".to_string());
    /// assert_eq!(value.to_value(), Some("test".to_string()));
    ///
    /// let int_value = QueryValue::Integer(42);
    /// assert_eq!(int_value.to_value::<String>(), None);
    /// ```
    fn to_value(&self) -> Option<String> {
        match self {
            QueryValue::String(value) => Some(value.clone()),
            QueryValue::Lateral(value) => Some(value.clone()),
            _ => None,
        }
    }
}

impl ToValue<i32> for QueryValue {
    /// Extracts an `i32` value from `QueryValue` if it is an `Integer` variant.
    ///
    /// # Returns
    ///
    /// Returns `Some(i32)` if the `QueryValue` is an `Integer` variant,
    /// otherwise returns `None`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value = QueryValue::Integer(42);
    /// assert_eq!(value.to_value(), Some(42));
    ///
    /// let string_value = QueryValue::String("test".to_string());
    /// assert_eq!(string_value.to_value::<i32>(), None);
    /// ```
    fn to_value(&self) -> Option<i32> {
        match self {
            QueryValue::Integer(value) => Some(*value),
            _ => None,
        }
    }
}

impl ToValue<bool> for QueryValue {
    /// Extracts a `bool` value from `QueryValue` if it is a `Bool` variant.
    ///
    /// # Returns
    ///
    /// Returns `Some(bool)` if the `QueryValue` is a `Bool` variant,
    /// otherwise returns `None`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let value = QueryValue::Bool(true);
    /// assert_eq!(value.to_value(), Some(true));
    ///
    /// let int_value = QueryValue::Integer(42);
    /// assert_eq!(int_value.to_value::<bool>(), None);
    /// ```
    fn to_value(&self) -> Option<bool> {
        match self {
            QueryValue::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

impl ToValue<JsonValue> for QueryValue {
    /// Extracts a `JsonValue` from `QueryValue` if it is a `Json` variant.
    ///
    /// # Returns
    ///
    /// Returns `Some(JsonValue)` if the `QueryValue` is a `Json` variant,
    /// otherwise returns `None`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let json = serde_json::json!({"key": "value"});
    /// let value = QueryValue::Json(json.clone());
    /// assert_eq!(value.to_value(), Some(json));
    ///
    /// let int_value = QueryValue::Integer(42);
    /// assert_eq!(int_value.to_value::<JsonValue>(), None);
    /// ```
    fn to_value(&self) -> Option<JsonValue> {
        match self {
            QueryValue::Json(value) => Some(value.clone()),
            _ => None,
        }
    }
}

/// A trait for converting serde_json::Value to QueryValue.
///
/// This trait provides a way to convert JSON values into appropriate QueryValue
/// variants based on their type and content.
pub trait FromJsonValue {
    /// Converts a serde_json::Value into a QueryValue.
    ///
    /// # Arguments
    ///
    /// * `value` - The JSON value to convert
    ///
    /// # Returns
    ///
    /// Returns a QueryValue variant appropriate for the JSON value type.
    fn from_json_value(value: &JsonValue) -> Result<QueryValue, LateriteError>;
}

impl FromJsonValue for QueryValue {
    fn from_json_value(value: &JsonValue) -> Result<QueryValue, LateriteError> {
        if value.is_null() {
            return Ok(QueryValue::None);
        }

        if let Some(v) = value.as_i64() {
            return Ok(QueryValue::Integer(v as i32));
        }

        if let Some(v) = value.as_bool() {
            return Ok(QueryValue::Bool(v));
        }

        if let Some(v) = value.as_str() {
            if v.is_empty() {
                return Ok(QueryValue::None);
            }

            // Check if string matches datetime format: "2026-01-17T14:14:06.895130356Z"
            if v.len() >= 20
                && v.contains('T')
                && (v.ends_with('Z') || v.contains('+') || v.contains('-'))
            {
                let parsed_datetime: DateTime<Utc> = v.parse()?;
                return Ok(QueryValue::DateTime(parsed_datetime));
            }

            return Ok(QueryValue::String(v.to_string()));
        }

        if value.is_object() || value.is_array() {
            return Ok(QueryValue::Json(value.clone()));
        }

        return Err(LateriteError {
            message: "Unable to determine the QueryValue type for the provided JSON Value"
                .to_string(),
            error: "type-not-determined".to_string(),
        });
    }
}

/// Binds a `QueryValue` to a SQLx query for PostgreSQL.
///
/// This function takes a `QueryValue` and binds it to the provided SQLx query,
/// returning the modified query with the value bound as a parameter. The function
/// handles all `QueryValue` variants appropriately:
///
/// - `Integer`, `String`, `Bool`, and `Json` values are bound directly to the query
/// - `None` values are bound as `NULL` using `Option<N>::None`, where `N` is the generic
///   type parameter (defaults to `JsonValue`). This allows control over the PostgreSQL
///   type used for NULL values when Postgres needs more specific type information.
/// - `Lateral` values are not bound (they represent table.column references)
///
/// # Arguments
///
/// * `value` - The `QueryValue` to bind to the query
/// * `query` - The SQLx query to bind the value to
///
/// # Returns
///
/// Returns the modified query with the value bound as a parameter.
///
/// # Examples
///
/// ```rust
/// use sqlx::postgres::PgArguments;
/// use sqlx::query::Query;
/// use sqlx::Postgres;
///
/// let value = QueryValue::Integer(42);
/// let query = sqlx::query("SELECT * FROM users WHERE id = $1");
/// let bound_query = bind_value_to_query(&value, query);
///
/// // When Postgres needs a specific type for NULL:
/// let none_value = QueryValue::None;
/// let query = sqlx::query("UPDATE users SET name = $1 WHERE id = $2");
/// let bound_query = bind_value_to_query::<String>(&none_value, query);
/// ```
pub fn bind_value_to_query<'a, N>(
    value: &'a QueryValue,
    mut query: Query<'a, Postgres, PgArguments>,
) -> Query<'a, Postgres, PgArguments>
where
    N: 'a + Send + sqlx::Encode<'a, Postgres> + sqlx::Type<Postgres>,
{
    query = match value {
        QueryValue::Integer(v) => query.bind(v),
        QueryValue::String(v) => query.bind(v),
        QueryValue::Bool(v) => query.bind(v),
        QueryValue::Json(v) => query.bind(v),
        QueryValue::DateTime(v) => query.bind(v),
        QueryValue::Lateral(_) => query,
        QueryValue::None => query.bind::<Option<N>>(None),
    };

    return query;
}
