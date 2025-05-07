// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{database::cast::is_uuid_column, utils::error::LateriteError};

use super::value::BoxedValue;
use serde::Deserialize;
use sqlx::query::Query;
use std::fmt::Write;

/// Represents either a literal value or a column reference in a filter.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterOperand {
    /// A literal value (e.g., "active", 42)
    Value(BoxedValue),
    /// A column reference (e.g., "status", "users.id")
    Column {
        table: Option<String>,
        column: String,
    },
}

impl FilterOperand {
    /// Creates a new operand from a value.
    pub fn from_value<T>(value: T) -> Self
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        FilterOperand::Value(BoxedValue::new(value))
    }

    /// Creates a new operand from a column name.
    pub fn from_column(column: impl Into<String>) -> Self {
        FilterOperand::Column {
            table: None,
            column: column.into(),
        }
    }

    /// Creates a new operand from a table and column name.
    pub fn from_table_column(table: impl Into<String>, column: impl Into<String>) -> Self {
        FilterOperand::Column {
            table: Some(table.into()),
            column: column.into(),
        }
    }

    /// Binds this operand's value to a query if it's a Value variant.
    /// Column variants don't need binding as they're referenced directly in SQL.
    pub fn bind<'a>(
        &self,
        query: Query<'a, sqlx::Postgres, sqlx::postgres::PgArguments>,
    ) -> Query<'a, sqlx::Postgres, sqlx::postgres::PgArguments> {
        match self {
            FilterOperand::Value(boxed_value) => boxed_value.bind(query),
            FilterOperand::Column { .. } => query,
        }
    }

    /// Binds this operand's value to a scalar query if it's a Value variant.
    /// Column variants don't need binding as they're referenced directly in SQL.
    pub fn bind_scalar<'a>(
        &self,
        query: sqlx::query::QueryScalar<'a, sqlx::Postgres, bool, sqlx::postgres::PgArguments>,
    ) -> sqlx::query::QueryScalar<'a, sqlx::Postgres, bool, sqlx::postgres::PgArguments> {
        match self {
            FilterOperand::Value(boxed_value) => boxed_value.bind_scalar(query),
            FilterOperand::Column { .. } => query,
        }
    }
}

/// Represents a filter condition in a SQL WHERE clause.
///
/// # Examples
///
/// ```rust
/// // Simple equality
/// let filter = col("status").eq("active");
///
/// // Comparison
/// let filter = col("age").gt(18);
///
/// // NULL checks
/// let filter = col("deleted_at").is_null();
///
/// // Pattern matching
/// let filter = col("email").like("%@example.com");
///
/// // IN clause
/// let filter = col("id").in_values(&[1, 2, 3]);
/// ```
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Filter {
    pub(crate) table: Option<String>,
    pub(crate) column: String,
    pub(crate) operator: FilterOperator,
    pub(crate) values: Vec<FilterOperand>,
}

/// The comparison operator for a filter.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOperator {
    Equal,
    NotEqual,
    GreaterThan,
    LessThan,
    GreaterThanOrEqual,
    LessThanOrEqual,
    Like,
    #[serde(rename = "ilike")]
    ILike,
    In,
    NotIn,
    IsNull,
    IsNotNull,
    Between,
}

impl FilterOperator {
    /// Returns the SQL representation of this operator.
    pub fn as_sql(&self) -> &str {
        match self {
            FilterOperator::Equal => "=",
            FilterOperator::NotEqual => "!=",
            FilterOperator::GreaterThan => ">",
            FilterOperator::LessThan => "<",
            FilterOperator::GreaterThanOrEqual => ">=",
            FilterOperator::LessThanOrEqual => "<=",
            FilterOperator::Like => "LIKE",
            FilterOperator::ILike => "ILIKE",
            FilterOperator::In => "IN",
            FilterOperator::NotIn => "NOT IN",
            FilterOperator::IsNull => "IS NULL",
            FilterOperator::IsNotNull => "IS NOT NULL",
            FilterOperator::Between => "BETWEEN",
        }
    }
}

/// A builder for creating filter conditions on a specific column.
///
/// This type is returned by the `col()` function and provides methods
/// for building type-safe filter conditions.
pub struct FilterBuilder {
    table: Option<String>,
    column: String,
}

impl FilterBuilder {
    /// Creates a new filter builder for a column.
    pub fn new(column: impl Into<String>) -> Self {
        Self {
            table: None,
            column: column.into(),
        }
    }

    /// Specifies which table this column belongs to.
    ///
    /// This is useful when you have joins and need to disambiguate columns.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("id").table("users").eq(42);
    /// ```
    pub fn table(mut self, table: impl Into<String>) -> Self {
        self.table = Some(table.into());
        self
    }

    /// Creates an equality filter (=).
    pub fn eq<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Equal,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates an equality filter comparing two columns (=).
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("price").eq_col("retail_price");
    /// // Generates: price = retail_price
    ///
    /// let filter = col("a.id").table("orders").eq_col("order_id").table("items");
    /// // Generates: orders_a.id = items.order_id
    /// ```
    pub fn eq_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Equal,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a not-equal filter (!=).
    pub fn ne<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::NotEqual,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates a not-equal filter comparing two columns (!=).
    pub fn ne_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::NotEqual,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a greater-than filter (>).
    pub fn gt<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::GreaterThan,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates a greater-than filter comparing two columns (>).
    pub fn gt_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::GreaterThan,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a less-than filter (<).
    pub fn lt<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::LessThan,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates a less-than filter comparing two columns (<).
    pub fn lt_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::LessThan,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a greater-than-or-equal filter (>=).
    pub fn gte<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::GreaterThanOrEqual,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates a greater-than-or-equal filter comparing two columns (>=).
    pub fn gte_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::GreaterThanOrEqual,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a less-than-or-equal filter (<=).
    pub fn lte<T>(self, value: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::LessThanOrEqual,
            values: vec![FilterOperand::from_value(value)],
        }
    }

    /// Creates a less-than-or-equal filter comparing two columns (<=).
    pub fn lte_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::LessThanOrEqual,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates a LIKE pattern matching filter.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("email").like("%@example.com");
    /// ```
    pub fn like(self, pattern: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Like,
            values: vec![FilterOperand::from_value(pattern.into())],
        }
    }

    /// Creates a LIKE filter comparing a column to another column.
    pub fn like_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Like,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates an ILIKE pattern matching filter (case-insensitive).
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("name").ilike("%john%");
    /// ```
    pub fn ilike(self, pattern: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::ILike,
            values: vec![FilterOperand::from_value(pattern.into())],
        }
    }

    /// Creates an ILIKE filter comparing a column to another column.
    pub fn ilike_col(self, other_column: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::ILike,
            values: vec![FilterOperand::from_column(other_column)],
        }
    }

    /// Creates an IN filter for multiple values.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("status").in_values(&["active", "pending"]);
    /// let filter = col("id").in_values(&[1, 2, 3, 4, 5]);
    /// ```
    pub fn in_values<T>(self, values: &[T]) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::In,
            values: values
                .iter()
                .map(|v| FilterOperand::from_value(v.clone()))
                .collect(),
        }
    }

    /// Creates an IN filter comparing a column to multiple columns.
    pub fn in_cols(self, columns: &[&str]) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::In,
            values: columns
                .iter()
                .map(|&c| FilterOperand::from_column(c))
                .collect(),
        }
    }

    /// Creates a NOT IN filter for multiple values.
    pub fn not_in<T>(self, values: &[T]) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::NotIn,
            values: values
                .iter()
                .map(|v| FilterOperand::from_value(v.clone()))
                .collect(),
        }
    }

    /// Creates a NOT IN filter comparing a column to multiple columns.
    pub fn not_in_cols(self, columns: &[&str]) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::NotIn,
            values: columns
                .iter()
                .map(|&c| FilterOperand::from_column(c))
                .collect(),
        }
    }

    /// Creates an IS NULL filter.
    pub fn is_null(self) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::IsNull,
            values: vec![],
        }
    }

    /// Creates an IS NOT NULL filter.
    pub fn is_not_null(self) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::IsNotNull,
            values: vec![],
        }
    }

    /// Creates a BETWEEN filter.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filter = col("age").between(18, 65);
    /// let filter = col("created_at").between(start_date, end_date);
    /// ```
    pub fn between<T>(self, min: T, max: T) -> Filter
    where
        T: 'static
            + for<'a> sqlx::Encode<'a, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Between,
            values: vec![
                FilterOperand::from_value(min),
                FilterOperand::from_value(max),
            ],
        }
    }

    /// Creates a BETWEEN filter comparing a column to two other columns.
    pub fn between_cols(self, min_col: impl Into<String>, max_col: impl Into<String>) -> Filter {
        Filter {
            table: self.table,
            column: self.column,
            operator: FilterOperator::Between,
            values: vec![
                FilterOperand::from_column(min_col),
                FilterOperand::from_column(max_col),
            ],
        }
    }
}

/// Creates a filter builder for a column.
///
/// This is the main entry point for creating filters.
///
/// # Examples
///
/// ```rust
/// let filter = col("status").eq("active");
/// let filter = col("age").gt(18);
/// let filter = col("email").like("%@example.com");
/// ```
pub fn col(column: impl Into<String>) -> FilterBuilder {
    FilterBuilder::new(column)
}

impl Filter {
    /// Builds the SQL WHERE clause fragment for this filter.
    ///
    /// Returns the SQL string and updates the parameter index.
    pub(crate) fn build_sql(
        &self,
        param_index: &mut i32,
        prefix: &str,
    ) -> Result<String, LateriteError> {
        let column_name = if let Some(ref table) = self.table {
            format!("{prefix}_{}.{}", table, self.column)
        } else {
            self.column.clone()
        };

        match self.operator {
            FilterOperator::IsNull | FilterOperator::IsNotNull => {
                Ok(format!("{} {}", column_name, self.operator.as_sql()))
            }
            FilterOperator::In | FilterOperator::NotIn => {
                let mut placeholders = String::new();
                for (i, value) in self.values.iter().enumerate() {
                    if i > 0 {
                        placeholders.push_str(", ");
                    }
                    match value {
                        FilterOperand::Value(_) => {
                            write!(&mut placeholders, "${}", param_index).unwrap();
                            *param_index += 1;
                        }
                        FilterOperand::Column { table, column } => {
                            let col_ref = if let Some(ref t) = table {
                                format!("{prefix}_{t}.{column}")
                            } else {
                                column.clone()
                            };
                            placeholders.push_str(&col_ref);
                        }
                    }
                }
                Ok(format!(
                    "{} {} ({})",
                    column_name,
                    self.operator.as_sql(),
                    placeholders
                ))
            }
            FilterOperator::Between => {
                if self.values.len() != 2 {
                    return Err(LateriteError {
                        error: "build-sql-erro".to_string(),
                        message: "BETWEEN operator requires exactly 2 values".to_string(),
                    });
                }

                let mut parts = vec![];
                for value in &self.values {
                    match value {
                        FilterOperand::Value(_) => {
                            parts.push(format!("${}", param_index));
                            *param_index += 1;
                        }
                        FilterOperand::Column { table, column } => {
                            let col_ref = if let Some(ref t) = table {
                                format!("{prefix}_{t}.{column}")
                            } else {
                                column.clone()
                            };
                            parts.push(col_ref);
                        }
                    }
                }
                Ok(format!(
                    "{} {} {} AND {}",
                    column_name,
                    self.operator.as_sql(),
                    parts[0],
                    parts[1]
                ))
            }
            _ => {
                if let Some(value) = self.values.first() {
                    match value {
                        FilterOperand::Value(_) => {
                            let mut result = format!(
                                "{} {} ${}",
                                column_name,
                                self.operator.as_sql(),
                                param_index
                            );

                            if is_uuid_column(&self.column) {
                                result.push_str("::uuid");
                            }
                            *param_index += 1;
                            Ok(result)
                        }
                        FilterOperand::Column { table, column } => {
                            let col_ref = if let Some(ref t) = table {
                                format!("{prefix}_{t}.{column}")
                            } else {
                                column.clone()
                            };
                            Ok(format!(
                                "{} {} {}",
                                column_name,
                                self.operator.as_sql(),
                                col_ref
                            ))
                        }
                    }
                } else {
                    Err(LateriteError {
                        error: "build-sql-error".to_string(),
                        message: format!(
                            "Filter operator {:?} requires at least 1 value",
                            self.operator
                        ),
                    })
                }
            }
        }
    }
}

/// Combines multiple filters with AND logic.
///
/// # Examples
///
/// ```rust
/// let filters = and(&[
///     col("status").eq("active"),
///     col("age").gt(18),
/// ]);
/// ```
pub fn and(filters: &[Filter]) -> FilterGroup {
    FilterGroup {
        operator: LogicalOperator::And,
        filters: filters.to_vec(),
    }
}

/// Combines multiple filters with OR logic.
///
/// # Examples
///
/// ```rust
/// let filters = or(&[
///     col("status").eq("active"),
///     col("status").eq("pending"),
/// ]);
/// ```
pub fn or(filters: &[Filter]) -> FilterGroup {
    FilterGroup {
        operator: LogicalOperator::Or,
        filters: filters.to_vec(),
    }
}

/// A group of filters combined with a logical operator.
#[derive(Debug, Clone, Deserialize)]
pub struct FilterGroup {
    pub(crate) operator: LogicalOperator,
    pub(crate) filters: Vec<Filter>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LogicalOperator {
    And,
    Or,
}

impl LogicalOperator {
    pub fn as_sql(&self) -> &str {
        match self {
            LogicalOperator::And => "AND",
            LogicalOperator::Or => "OR",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filter_builder() {
        let filter = col("status").eq("active");
        assert_eq!(filter.column, "status");
        assert_eq!(filter.operator, FilterOperator::Equal);
    }

    #[test]
    fn test_filter_with_table() {
        let filter = col("id").table("users").eq(42);
        assert_eq!(filter.table, Some("users".to_string()));
        assert_eq!(filter.column, "id");
    }

    #[test]
    fn test_comparison_filters() {
        let _f1 = col("age").gt(18);
        let _f2 = col("age").lt(65);
        let _f3 = col("age").gte(18);
        let _f4 = col("age").lte(65);
        let _f5 = col("status").ne("deleted");
    }

    #[test]
    fn test_null_filters() {
        let filter = col("deleted_at").is_null();
        assert_eq!(filter.operator, FilterOperator::IsNull);
        assert!(filter.values.is_empty());
    }

    #[test]
    fn test_in_filter() {
        let filter = col("status").in_values(&["active", "pending", "completed"]);
        assert_eq!(filter.operator, FilterOperator::In);
        assert_eq!(filter.values.len(), 3);
    }

    #[test]
    fn test_between_filter() {
        let filter = col("age").between(18, 65);
        assert_eq!(filter.operator, FilterOperator::Between);
        assert_eq!(filter.values.len(), 2);
    }
}
