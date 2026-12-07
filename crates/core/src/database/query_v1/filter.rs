// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

use super::QueryValue;

/// Represents the comparison method used in a query filter condition.
///
/// This enum defines the various SQL comparison operators that can be applied
/// to filter query results. The enum values are serialized to lowercase strings.
///
/// # Variants
///
/// - `Like`: Performs a pattern matching comparison (SQL LIKE)
/// - `Equal`: Performs an equality comparison (SQL =)
/// - `NotEqual`: Performs an inequality comparison (SQL != or <>)
/// - `GreaterThan`: Performs a greater-than comparison (SQL >)
/// - `LessThan`: Performs a less-than comparison (SQL <)
/// - `IsNull`: Checks if a value is NULL (SQL IS NULL)
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum QueryFilterMethod {
    Like,
    Equal,
    NotEqual,
    GreaterThan,
    LessThan,
    IsNull,
}

/// Represents the logical operator used to combine multiple filter conditions.
///
/// This enum defines how multiple `QueryFilterCondition` instances are combined
/// when building a WHERE clause. The enum values are serialized to UPPERCASE strings.
///
/// # Variants
///
/// - `And`: All conditions must be true (SQL AND)
/// - `Or`: At least one condition must be true (SQL OR)
///
/// # Default
///
/// The default value is `Or`, meaning conditions are combined with OR by default.
#[derive(Deserialize, Serialize, Clone, Default)]
#[serde(rename_all = "lowercase")]
pub enum QueryFilterOperator {
    And,
    #[default]
    Or,
}

/// Specifies which table and columns a filter condition applies to.
///
/// This struct identifies the target table and columns for a filter condition.
/// It is used within `QueryFilterCondition` to specify where the filter should
/// be applied.
///
/// # Fields
///
/// - `table`: The name of the table (without prefix) to filter on
/// - `columns`: A vector of column names to apply the filter to
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct QueryFilterOn {
    pub table: String,
    pub columns: Vec<String>,
}

/// Represents a single filter condition in a query.
///
/// A filter condition consists of a comparison method, the table/columns to
/// apply it to, and optional values to compare against. Multiple conditions
/// can be combined using `QueryFilters` with a logical operator.
///
/// # Fields
///
/// - `method`: The comparison method to use (e.g., Equal, Like, GreaterThan)
/// - `on`: A vector of table/column specifications where the filter applies
/// - `value`: Optional vector of values to compare against (None for IsNull checks)
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct QueryFilterCondition {
    pub method: QueryFilterMethod,
    pub on: Vec<QueryFilterOn>,
    pub value: Option<Vec<QueryValue>>,
    pub lateral_value: Option<Vec<(String, String)>>,
}

/// A builder for constructing query filters with multiple conditions.
///
/// `QueryFilters` provides a fluent interface for building complex WHERE clauses
/// with support for multiple conditions and logical operators. Conditions can be
/// combined using AND or OR operators.
///
/// # Fields
///
/// - `operator`: Optional logical operator to combine conditions (defaults to Or)
/// - `conditions`: Vector of filter conditions to apply
#[derive(Deserialize, Serialize, Clone)]
pub struct QueryFilters {
    pub operator: Option<QueryFilterOperator>,
    pub conditions: Vec<QueryFilterCondition>,
}

impl QueryFilters {
    /// Creates a new `QueryFilters` builder instance.
    ///
    /// # Returns
    ///
    /// A new `QueryFilters` instance with default values:
    /// - Operator set to `Or`
    /// - Empty conditions vector
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filters = QueryFilters::new();
    /// ```
    pub fn new() -> Self {
        Self {
            operator: Some(QueryFilterOperator::Or),
            conditions: Vec::new(),
        }
    }

    /// Sets the logical operator used to combine filter conditions.
    ///
    /// # Arguments
    ///
    /// * `operator` - The logical operator (`QueryFilterOperator::And` or `QueryFilterOperator::Or`)
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let filters = QueryFilters::new()
    ///     .operator(QueryFilterOperator::And);
    /// ```
    pub fn operator(mut self, operator: QueryFilterOperator) -> Self {
        self.operator = Some(operator);
        self
    }

    /// Adds a filter condition to the filters.
    ///
    /// # Arguments
    ///
    /// * `condition` - A `QueryFilterCondition` to add to the filters
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal)
    ///     .on("users", vec!["id"])
    ///     .value("1");
    ///
    /// let filters = QueryFilters::new()
    ///     .condition(condition);
    /// ```
    pub fn condition(mut self, condition: QueryFilterCondition) -> Self {
        self.conditions.push(condition);
        self
    }
}

impl QueryFilterCondition {
    /// Creates a new `QueryFilterCondition` builder instance.
    ///
    /// # Arguments
    ///
    /// * `method` - The comparison method to use for this condition
    ///
    /// # Returns
    ///
    /// A new `QueryFilterCondition` instance with:
    /// - The specified comparison method
    /// - Empty `on` vector
    /// - No value set (None)
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal);
    /// ```
    pub fn new(method: QueryFilterMethod) -> Self {
        Self {
            method: method,
            on: Vec::new(),
            value: None,
            lateral_value: None,
        }
    }

    /// Sets the comparison method for this condition.
    ///
    /// # Arguments
    ///
    /// * `method` - The comparison method to use (e.g., `QueryFilterMethod::Equal`)
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal)
    ///     .method(QueryFilterMethod::Like);
    /// ```
    pub fn method(mut self, method: QueryFilterMethod) -> Self {
        self.method = method;
        self
    }

    /// Adds a table and columns specification to the condition.
    ///
    /// This method specifies which table and columns the filter condition
    /// should apply to. Can be called multiple times to add multiple
    /// table/column combinations.
    ///
    /// # Arguments
    ///
    /// * `table` - The table name (without prefix) to filter on
    /// * `columns` - A vector of column names to apply the filter to
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal)
    ///     .on("users", vec!["id", "email"]);
    /// ```
    pub fn on<S: Into<String>>(mut self, table: S, columns: Vec<S>) -> Self {
        self.on.push(QueryFilterOn {
            table: table.into(),
            columns: columns.into_iter().map(Into::into).collect(),
        });
        self
    }

    /// Adds a value to compare against in this condition.
    ///
    /// This method adds a value to the condition's value vector. Can be called
    /// multiple times to add multiple values. The value is only used for
    /// comparison methods that require it (not for `IsNull`).
    ///
    /// # Arguments
    ///
    /// * `value` - The value to compare against (any type that implements `Into<QueryValue>`)
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal)
    ///     .on("users", vec!["id"])
    ///     .value("1")
    ///     .value("2");
    /// ```
    pub fn value<V: Into<QueryValue>>(mut self, value: V) -> Self {
        self.value.get_or_insert_with(Vec::new).push(value.into());
        self
    }

    pub fn lateral_value<T: Into<String>>(mut self, value: (T, T)) -> Self {
        self.lateral_value
            .get_or_insert_with(Vec::new)
            .push((value.0.into(), value.1.into()));
        self
    }

    /// Sets multiple values to compare against in this condition.
    ///
    /// This method replaces any existing values with the provided collection.
    /// Unlike `value()`, which appends values, this method sets the entire
    /// value vector at once. Useful when you have a collection of values
    /// to use in a single operation.
    ///
    /// # Arguments
    ///
    /// * `values` - An iterator of values to compare against. Each item must
    ///   implement `Into<QueryValue>`
    ///
    /// # Returns
    ///
    /// Returns `Self` for method chaining.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let condition = QueryFilterCondition::new(QueryFilterMethod::Equal)
    ///     .on("users", vec!["id"])
    ///     .values(vec!["1", "2", "3"]);
    /// ```
    pub fn values<I, V>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Into<QueryValue>,
    {
        self.value = Some(values.into_iter().map(Into::into).collect());
        self
    }
}
