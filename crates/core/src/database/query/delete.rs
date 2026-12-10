// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::utils::error::LateriteError;
use crate::AppState;

use super::filter::{Filter, FilterGroup};
use super::name;

/// A builder for PostgreSQL DELETE queries. It refuses to run without a WHERE
/// clause, so it can never empty a table.
///
/// # Examples
///
/// ```rust
/// use query_v2::{Delete, col, or};
///
/// let deleted = Delete::new("pins", &state)
///     .filter(col("pin_id").eq(pin_id))
///     .filter(col("pin_user_id").eq(user_id))
///     .execute()
///     .await?;
///
/// Delete::new("sessions", &state)
///     .filter(col("session_user_id").eq(user_id))
///     .filter_group(or(&[
///         col("session_last_used").lt(idle_cutoff),
///         col("session_created").lt(max_cutoff),
///     ]))
///     .execute()
///     .await?;
/// ```
#[derive(Clone)]
pub struct Delete<'a> {
    table: &'a str,
    filters: Vec<Filter>,
    filter_groups: Vec<FilterGroup>,
    app_state: &'a AppState,
}

impl<'a> Delete<'a> {
    /// `table` is the base table name, without prefix.
    pub fn new(table: &'a str, app_state: &'a AppState) -> Self {
        Self {
            table,
            filters: Vec::new(),
            filter_groups: Vec::new(),
            app_state,
        }
    }

    /// Filters are combined with AND.
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    pub fn filters(mut self, filters: Option<Vec<Filter>>) -> Self {
        if let Some(filters) = filters {
            self.filters.extend(filters);
        }
        self
    }

    /// Adds a filter group (for complex AND/OR logic).
    pub fn filter_group(mut self, group: FilterGroup) -> Self {
        self.filter_groups.push(group);
        self
    }

    pub fn filter_groups(mut self, filter_groups: Option<Vec<FilterGroup>>) -> Self {
        if let Some(filter_groups) = filter_groups {
            self.filter_groups.extend(filter_groups);
        }
        self
    }

    fn build_query(&self) -> Result<String, LateriteError> {
        name::ensure_name(self.table)?;

        let prefix = &self.app_state.config.database.table_prefix;
        let mut param_index = 1i32;
        let mut where_parts = Vec::new();

        for filter in &self.filters {
            where_parts.push(filter.build_sql(&mut param_index, prefix)?);
        }

        for group in &self.filter_groups {
            // An empty group would drop out of the WHERE clause and widen the
            // delete to rows it was meant to exclude.
            if group.filters.is_empty() {
                return Err(LateriteError {
                    message: "A filter group of a delete query cannot be empty".to_string(),
                    error: "empty-delete-filter-group".to_string(),
                });
            }

            let mut group_parts = Vec::new();
            for filter in &group.filters {
                group_parts.push(filter.build_sql(&mut param_index, prefix)?);
            }

            where_parts.push(format!(
                "({})",
                group_parts.join(&format!(" {} ", group.operator.as_sql()))
            ));
        }

        if where_parts.is_empty() {
            return Err(LateriteError {
                message: "To prevent accidental dataloss, every delete query is required to have at least one filter.".to_string(),
                error: "missing-delete-filter".to_string(),
            });
        }

        Ok(format!(
            "DELETE FROM {prefix}_{} WHERE {}",
            self.table,
            where_parts.join(" AND ")
        ))
    }

    /// Returns the number of deleted rows.
    pub async fn execute(&self) -> Result<u64, LateriteError> {
        self.execute_with(&self.app_state.db_pool).await
    }

    /// Like [`execute`](Self::execute), but runs against the provided executor
    /// (e.g. `&mut *tx`) so the delete can participate in a transaction.
    pub async fn execute_with<'e, E>(&self, executor: E) -> Result<u64, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        let sql = self.build_query()?;
        let mut query = sqlx::query(&sql);

        for filter in &self.filters {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for group in &self.filter_groups {
            for filter in &group.filters {
                for value in &filter.values {
                    query = value.bind(query);
                }
            }
        }

        let result = query.execute(executor).await.map_err(|e| LateriteError {
            message: e.to_string(),
            error: "postgres-delete-error".to_string(),
        })?;

        Ok(result.rows_affected())
    }
}
