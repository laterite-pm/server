// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::database::cast::is_jsonb_column;
use crate::utils::error::LateriteError;
use crate::AppState;

use super::filter::{Filter, FilterGroup};
use super::join::Join;
use super::name;
use super::value::BoxedValue;

/// A type-safe builder for creating PostgreSQL UPDATE queries.
///
/// # Examples
///
/// ```rust
/// use query_v2::{Update, col};
///
/// // Simple update
/// Update::new("users", &state)
///     .set("name", "John")
///     .set("email", "john@example.com")
///     .filter(col("id").eq(1))
///     .execute()
///     .await?;
///
/// // Update with multiple filters
/// Update::new("tasks", &state)
///     .set("status", "completed")
///     .filter(col("status").eq("in_progress"))
///     .filter(col("assigned_to").eq(user_id))
///     .execute()
///     .await?;
/// ```
#[derive(Clone)]
pub struct Update<'a> {
    table: &'a str,
    sets: Vec<SetClause>,
    joins: Vec<Join>,
    filters: Vec<Filter>,
    filter_groups: Vec<FilterGroup>,
    app_state: &'a AppState,
}

/// Represents a single SET clause in an UPDATE query.
#[derive(Clone, Debug)]
struct SetClause {
    column: String,
    value: SetValue,
}

/// The right-hand side of a SET clause: either a bound parameter or a raw SQL
/// expression (for things like `column = column + 1` or `column = NOW()`).
#[derive(Clone, Debug)]
enum SetValue {
    Value(BoxedValue),
    Raw(String),
}

impl<'a> Update<'a> {
    /// Creates a new `Update` builder for the specified table.
    ///
    /// # Arguments
    ///
    /// * `table` - The base table name (without prefix)
    /// * `app_state` - Application state containing database configuration and connection pool
    ///
    /// # Examples
    ///
    /// ```rust
    /// let update = Update::new("users", &app_state);
    /// ```
    pub fn new(table: &'a str, app_state: &'a AppState) -> Self {
        Self {
            table,
            sets: Vec::new(),
            joins: Vec::new(),
            filters: Vec::new(),
            filter_groups: Vec::new(),
            app_state,
        }
    }

    /// Sets a column value in the UPDATE query.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.set("name", "John");
    /// update.set("age", 25);
    /// update.set("active", true);
    /// ```
    pub fn set<T>(mut self, column: impl Into<String>, value: T) -> Self
    where
        T: 'static
            + for<'r> sqlx::Encode<'r, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        self.sets.push(SetClause {
            column: column.into(),
            value: SetValue::Value(BoxedValue::new(value)),
        });
        self
    }

    /// Sets a column to NULL in the UPDATE query.
    ///
    /// Use turbofish syntax to specify the column type.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.set_null::<String>("deleted_at");
    /// update.set_null::<i32>("count");
    /// update.set_null::<chrono::DateTime<chrono::Utc>>("archived_at");
    /// ```
    pub fn set_null<T>(mut self, column: impl Into<String>) -> Self
    where
        T: 'static
            + for<'r> sqlx::Encode<'r, sqlx::Postgres>
            + sqlx::Type<sqlx::Postgres>
            + Send
            + Sync
            + Clone,
    {
        self.sets.push(SetClause {
            column: column.into(),
            value: SetValue::Value(BoxedValue::new(None::<T>)),
        });
        self
    }

    /// Sets a column to a raw SQL expression. The expression is inlined into
    /// the query verbatim, so it must be a trusted literal — never accept
    /// untrusted input here.
    ///
    /// Use for self-referential updates or built-in functions that the value
    /// builder can't express.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.set_raw("job_attempts", "job_attempts + 1");
    /// update.set_raw("updated_at", "NOW()");
    /// ```
    pub fn set_raw(mut self, column: impl Into<String>, expr: impl Into<String>) -> Self {
        self.sets.push(SetClause {
            column: column.into(),
            value: SetValue::Raw(expr.into()),
        });
        self
    }

    /// Joins another table via `UPDATE ... FROM`, so filters can reference its columns.
    /// Always behaves as an inner join: only rows with a match are updated.
    pub fn join(mut self, join: Join) -> Self {
        self.joins.push(join);
        self
    }

    /// Adds a filter condition to the WHERE clause.
    ///
    /// Multiple filters are combined with AND logic by default.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.filter(col("id").eq(1));
    /// update.filter(col("status").eq("active"));
    /// ```
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Adds multiple filter conditions.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.filters(vec![
    ///     col("status").eq("active"),
    ///     col("age").gt(18),
    /// ]);
    /// ```
    pub fn filters(mut self, filters: Option<Vec<Filter>>) -> Self {
        if let Some(filters) = filters {
            self.filters.extend(filters);
        }
        self
    }

    /// Adds a filter group (for complex AND/OR logic).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use query_v2::{or, col};
    ///
    /// update.filter_group(or(&[
    ///     col("status").eq("active"),
    ///     col("status").eq("pending"),
    /// ]));
    /// ```
    pub fn filter_group(mut self, group: FilterGroup) -> Self {
        self.filter_groups.push(group);
        self
    }

    /// Adds multiple filter groups.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.filter_groups(vec![or(&[
    ///     col("status").eq("active"),
    ///     col("status").eq("pending"),
    /// ])]);
    /// ```
    pub fn filter_groups(mut self, filter_groups: Option<Vec<FilterGroup>>) -> Self {
        if let Some(filter_groups) = filter_groups {
            self.filter_groups.extend(filter_groups);
        }
        self
    }

    /// Builds the SQL UPDATE query and returns a QueryBuilder ready for execution.
    ///
    /// This is an internal method used by `execute`.
    fn build_query(&self) -> Result<QueryBuilder, LateriteError> {
        name::ensure_name(self.table)?;
        name::ensure_names(self.sets.iter().map(|set| &set.column))?;

        if self.filters.is_empty() {
            return Err(LateriteError {
                message: "To prevent accidental dataloss, every update query is required to have at least one filter.".to_string(),
                error: "missing-update-filter".to_string(),
            });
        }

        let prefix = &self.app_state.config.database.table_prefix;
        let base_table = format!("{}_{}", prefix, self.table);

        if self.sets.is_empty() {
            return Err(LateriteError {
                message: "The request was made without any data to update".to_string(),
                error: "no-data-to-update".to_string(),
            });
        }

        let mut sql = format!("UPDATE {} SET ", base_table);
        let mut param_index = 1i32;
        let mut set_parts = Vec::new();

        for set in &self.sets {
            let part = match &set.value {
                SetValue::Value(_) => {
                    let mut part = format!("{} = ${}", set.column, param_index);
                    if is_jsonb_column(&set.column) {
                        part.push_str("::jsonb");
                    }
                    param_index += 1;
                    part
                }
                SetValue::Raw(expr) => format!("{} = {}", set.column, expr),
            };
            set_parts.push(part);
        }

        sql.push_str(&set_parts.join(", "));

        let mut where_parts = Vec::new();

        if !self.joins.is_empty() {
            let mut from_parts = Vec::new();
            for join in &self.joins {
                let (from_item, condition) =
                    join.build_update_from_sql(&base_table, prefix, &mut param_index)?;
                from_parts.push(from_item);
                where_parts.push(condition);
            }
            sql.push_str(" FROM ");
            sql.push_str(&from_parts.join(", "));
        }

        // Build WHERE clause
        if !self.filters.is_empty() || !self.filter_groups.is_empty() {
            sql.push_str(" WHERE ");

            for filter in &self.filters {
                where_parts.push(filter.build_sql(&mut param_index, prefix)?);
            }

            for group in &self.filter_groups {
                let mut group_parts = Vec::new();
                for filter in &group.filters {
                    group_parts.push(filter.build_sql(&mut param_index, prefix)?);
                }
                if !group_parts.is_empty() {
                    where_parts.push(format!(
                        "({})",
                        group_parts.join(&format!(" {} ", group.operator.as_sql()))
                    ));
                }
            }

            sql.push_str(&where_parts.join(" AND "));
        }

        Ok(QueryBuilder {
            sql,
            sets: self.sets.clone(),
            join_filters: self.joins.iter().flat_map(|j| j.filters.clone()).collect(),
            filters: self.filters.clone(),
            filter_groups: self.filter_groups.clone(),
        })
    }

    /// Executes the UPDATE query against the database.
    ///
    /// # Returns
    ///
    /// Returns a `Result` containing:
    /// - `Ok(())` if the query executes successfully
    /// - An error if query construction or execution fails
    ///
    /// # Errors
    ///
    /// Returns `LateriteError` if query execution fails.
    ///
    /// # Examples
    ///
    /// ```rust
    /// update.execute().await?;
    /// ```
    pub async fn execute(&self) -> Result<(), LateriteError> {
        self.execute_with(&self.app_state.db_pool).await
    }

    /// Like [`execute`](Self::execute), but runs against the provided executor
    /// (e.g. `&mut *tx`) so the update can participate in a transaction.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let mut tx = state.db_pool.begin().await?;
    /// Update::new("jobs", &state)
    ///     .set("job_status", "running".to_string())
    ///     .filter(col("job_id").eq(job_id))
    ///     .execute_with(&mut *tx)
    ///     .await?;
    /// tx.commit().await?;
    /// ```
    pub async fn execute_with<'e, E>(&self, executor: E) -> Result<(), LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let query_builder = self.build_query()?;
        let mut query = sqlx::query(&query_builder.sql);

        // Bind SET clause values (raw expressions are inlined, nothing to bind)
        for set in &query_builder.sets {
            if let SetValue::Value(v) = &set.value {
                query = v.bind(query);
            }
        }

        for filter in query_builder.join_filters.iter().chain(&query_builder.filters) {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for group in &query_builder.filter_groups {
            for filter in &group.filters {
                for value in &filter.values {
                    query = value.bind(query);
                }
            }
        }

        query.execute(executor).await.map_err(|e| LateriteError {
            message: e.to_string(),
            error: "postgres-update-error".to_string(),
        })?;

        Ok(())
    }
}

/// Internal helper for building queries with bound values.
#[derive(Debug)]
struct QueryBuilder {
    sql: String,
    sets: Vec<SetClause>,
    join_filters: Vec<Filter>,
    filters: Vec<Filter>,
    filter_groups: Vec<FilterGroup>,
}
