// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde_json::Value as JsonValue;
use sqlx::{postgres::PgArguments, query::Query, Encode, Postgres, Type};
use uuid::Uuid;

/// A marker trait for values that can be bound to SQL queries.
///
/// All standard Rust types that sqlx supports automatically implement this trait.
pub trait TypedValue {}

impl TypedValue for i16 {}
impl TypedValue for i32 {}
impl TypedValue for i64 {}
impl TypedValue for f32 {}
impl TypedValue for f64 {}
impl TypedValue for bool {}
impl TypedValue for String {}
impl TypedValue for &str {}
impl TypedValue for Vec<u8> {}
impl TypedValue for DateTime<Utc> {}
impl TypedValue for JsonValue {}
impl TypedValue for uuid::Uuid {}
impl<T: TypedValue> TypedValue for Option<T> {} // Optional types for nullable columns

/// Binds a typed value to a sqlx query.
///
/// # Type Safety
///
/// The compiler ensures that only types supported by PostgreSQL can be bound.
/// This prevents runtime errors from type mismatches.
///
/// # Examples
///
/// ```rust
/// let query = sqlx::query("SELECT * FROM users WHERE id = $1");
/// let query = bind_typed_value(42_i32, query);
///
/// let query = sqlx::query("SELECT * FROM users WHERE name = $1");
/// let query = bind_typed_value("John", query);
///
/// // NULL values with proper typing
/// let query = sqlx::query("UPDATE users SET email = $1");
/// let query = bind_typed_value(None::<String>, query);
/// ```
pub fn bind_typed_value<'a, T>(
    value: T,
    query: Query<'a, Postgres, PgArguments>,
) -> Query<'a, Postgres, PgArguments>
where
    T: 'a + Encode<'a, Postgres> + Type<Postgres> + Send,
{
    query.bind(value)
}

/// A boxed value that can be stored in collections.
///
/// This type erases the specific type of a value while maintaining
/// the ability to bind it to a query. Useful for storing multiple
/// different types in a Vec or other collection.
pub struct BoxedValue {
    bind_query: std::sync::Arc<
        dyn Fn(Query<'_, Postgres, PgArguments>) -> Query<'_, Postgres, PgArguments> + Send + Sync,
    >,
    bind_scalar: std::sync::Arc<
        dyn Fn(
                sqlx::query::QueryScalar<'_, Postgres, bool, PgArguments>,
            ) -> sqlx::query::QueryScalar<'_, Postgres, bool, PgArguments>
            + Send
            + Sync,
    >,
}

/// Internal enum for JSON deserialization.
/// This represents the different types of values that can be deserialized from JSON.
#[derive(serde::Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum DeserializableValue {
    String(String),
    Uuid(Uuid),
    Integer(i64),
    Float(f64),
    Bool(bool),
    Timestamp(DateTime<Utc>),
}

impl<'de> serde::Deserialize<'de> for BoxedValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = DeserializableValue::deserialize(deserializer)?;
        Ok(BoxedValue::from(value))
    }
}

impl Clone for BoxedValue {
    fn clone(&self) -> Self {
        Self {
            bind_query: self.bind_query.clone(),
            bind_scalar: self.bind_scalar.clone(),
        }
    }
}

impl BoxedValue {
    /// Creates a new boxed value from any type that can be bound to a query.
    pub fn new<T>(value: T) -> Self
    where
        T: 'static + for<'a> Encode<'a, Postgres> + Type<Postgres> + Send + Sync + Clone,
    {
        let value_for_query = value.clone();
        let value_for_scalar = value;

        Self {
            bind_query: std::sync::Arc::new(move |query| query.bind(value_for_query.clone())),
            bind_scalar: std::sync::Arc::new(move |query| query.bind(value_for_scalar.clone())),
        }
    }

    /// Binds this value to a query.
    pub fn bind<'a>(
        &self,
        query: Query<'a, Postgres, PgArguments>,
    ) -> Query<'a, Postgres, PgArguments> {
        (self.bind_query)(query)
    }

    /// Binds this value to a scalar query.
    pub fn bind_scalar<'a>(
        &self,
        query: sqlx::query::QueryScalar<'a, Postgres, bool, PgArguments>,
    ) -> sqlx::query::QueryScalar<'a, Postgres, bool, PgArguments> {
        (self.bind_scalar)(query)
    }
}

impl From<DeserializableValue> for BoxedValue {
    fn from(value: DeserializableValue) -> Self {
        match value {
            DeserializableValue::String(s) => BoxedValue::new(s),
            DeserializableValue::Uuid(s) => BoxedValue::new(s),
            DeserializableValue::Integer(i) => {
                // Use i32 if it fits, otherwise i64
                if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
                    BoxedValue::new(i as i32)
                } else {
                    BoxedValue::new(i)
                }
            }
            DeserializableValue::Float(f) => BoxedValue::new(f),
            DeserializableValue::Bool(b) => BoxedValue::new(b),
            DeserializableValue::Timestamp(t) => BoxedValue::new(t),
        }
    }
}

impl std::fmt::Debug for BoxedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoxedValue").finish_non_exhaustive()
    }
}
