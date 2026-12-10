// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::postgres::PgRow;
use sqlx::prelude::FromRow;

use crate::database::cast::{is_jsonb_column, is_uuid_column};
use crate::utils::error::LateriteError;
use crate::AppState;

use super::name;
use super::value::BoxedValue;

/// A type-safe builder for creating PostgreSQL INSERT queries.
///
/// # Examples
///
/// ```rust
/// use query_v2::Insert;
///
/// // Simple insert
/// Insert::new("users", &state)
///     .set("user_name", "John")
///     .set("user_email", "john@example.com")
///     .execute()
///     .await?;
///
/// // Insert and return a column value
/// let id: String = Insert::new("users", &state)
///     .set("user_name", "John")
///     .returning("user_id")
///     .fetch_one::<UserRow>()
///     .await?;
/// ```
#[derive(Clone)]
pub struct Insert<'a> {
    table: &'a str,
    columns: Vec<InsertColumn>,
    returning: Option<String>,
    entity_column: Option<String>,
    app_state: &'a AppState,
}

/// Represents a single column/value pair in an INSERT query.
#[derive(Clone, Debug)]
struct InsertColumn {
    column: String,
    value: BoxedValue,
}

impl<'a> Insert<'a> {
    /// Creates a new `Insert` builder for the specified table.
    ///
    /// # Arguments
    ///
    /// * `table` - The base table name (without prefix)
    /// * `app_state` - Application state containing database configuration and connection pool
    ///
    /// # Examples
    ///
    /// ```rust
    /// let insert = Insert::new("users", &app_state);
    /// ```
    pub fn new(table: &'a str, app_state: &'a AppState) -> Self {
        Self {
            table,
            columns: Vec::new(),
            returning: None,
            entity_column: None,
            app_state,
        }
    }

    /// Sets a column value to insert.
    ///
    /// # Examples
    ///
    /// ```rust
    /// insert.set("user_name", "John");
    /// insert.set("user_age", 25_i32);
    /// insert.set("active", true);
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
        self.columns.push(InsertColumn {
            column: column.into(),
            value: BoxedValue::new(value),
        });
        self
    }

    /// Sets a column to NULL in the INSERT query.
    ///
    /// Use turbofish syntax to specify the column type.
    ///
    /// # Examples
    ///
    /// ```rust
    /// insert.set_null::<String>("deleted_at");
    /// insert.set_null::<i32>("count");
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
        self.columns.push(InsertColumn {
            column: column.into(),
            value: BoxedValue::new(None::<T>),
        });
        self
    }

    /// Sets the column that should receive the generated resource_id from lt_resources.
    ///
    /// When set, this will generate a CTE that first inserts into lt_resources,
    /// then uses the generated resource_id as the value for the specified column.
    ///
    /// # Examples
    ///
    /// ```rust
    /// Insert::new("projects", &state)
    ///     .entity_column("project_id")
    ///     .set("project_name", "My Project")
    ///     .execute()
    ///     .await?;
    /// ```
    pub fn entity_column(mut self, column: impl Into<String>) -> Self {
        self.entity_column = Some(column.into());
        self
    }

    /// Specifies a column to return after the insert (RETURNING clause).
    ///
    /// # Examples
    ///
    /// ```rust
    /// insert.returning("user_id");
    /// ```
    pub fn returning(mut self, column: impl Into<String>) -> Self {
        self.returning = Some(column.into());
        self
    }

    /// Builds the SQL INSERT query and returns a QueryBuilder ready for execution.
    ///
    /// This is an internal method used by `execute` and `fetch_one`.
    fn build_query(&self) -> Result<QueryBuilder, LateriteError> {
        name::ensure_name(self.table)?;
        name::ensure_names(
            self.columns
                .iter()
                .map(|column| &column.column)
                .chain(&self.entity_column)
                .chain(&self.returning),
        )?;

        let prefix = &self.app_state.config.database.table_prefix;
        let base_table = format!("{}_{}", prefix, self.table);
        let resource_table = format!("{}_resources", prefix);

        if self.columns.is_empty() {
            return Err(LateriteError {
                message: "The request was made without any data to insert".to_string(),
                error: "no-data-to-insert".to_string(),
            });
        }

        let resource_type = match self.table {
            "projects" => Some("project"),
            "planner_events" => Some("planner_event"),
            "comments" => Some("comment"),
            "tasks" => Some("task"),
            "users" => Some("user"),
            "task_sections" => Some("task_section"),
            "files" => Some("file"),
            "directories" => Some("directory"),
            _ => None,
        };

        let mut param_index = 1i32;
        let mut column_names: Vec<String> = Vec::new();
        let mut value_placeholders: Vec<String> = Vec::new();
        let mut query_columns = self.columns.clone();

        // If resource_column is set, add it to the columns list
        if let Some(ref entity_col) = self.entity_column {
            column_names.push(entity_col.clone());
            value_placeholders.push("(SELECT resource_id FROM new_entity)".to_string());

            // Resource type is required when using entity_column
            let rt = resource_type.ok_or_else(|| LateriteError {
                message: format!("Unknown resource type for table: {}", self.table),
                error: "unknown-resource-type".to_string(),
            })?;

            // Prepend resource_type to the query columns so it gets bound first
            query_columns.insert(
                0,
                InsertColumn {
                    column: "resource_type".to_string(),
                    value: BoxedValue::new(rt.to_string()),
                },
            );

            // $1 is used for resource_type in the CTE, so start other params from $2
            param_index = 2;
        }

        for col in &self.columns {
            // The entity_column is already processed
            if self.entity_column.as_deref() == Some(col.column.as_str()) {
                continue;
            }

            column_names.push(col.column.clone());

            let placeholder = if is_uuid_column(&col.column) {
                format!("${}::uuid", param_index)
            } else if is_jsonb_column(&col.column) {
                format!("${}::jsonb", param_index)
            } else {
                format!("${}", param_index)
            };

            value_placeholders.push(placeholder);
            param_index += 1;
        }

        let mut sql = if self.entity_column.is_some() {
            format!(
                "WITH new_entity AS (INSERT INTO {} (resource_type) VALUES ($1) RETURNING resource_id) INSERT INTO {} ({}) VALUES ({})",
                resource_table,
                base_table,
                column_names.join(", "),
                value_placeholders.join(", ")
            )
        } else {
            format!(
                "INSERT INTO {} ({}) VALUES ({})",
                base_table,
                column_names.join(", "),
                value_placeholders.join(", ")
            )
        };

        if let Some(ref col) = self.returning {
            sql.push_str(&format!(" RETURNING {}", col));
        }

        Ok(QueryBuilder {
            sql,
            columns: query_columns,
        })
    }

    /// Executes the INSERT query without returning any rows.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` on success, or a `LateriteError` on failure.
    ///
    /// # Examples
    ///
    /// ```rust
    /// Insert::new("users", &state)
    ///     .set("user_name", "John")
    ///     .execute()
    ///     .await?;
    /// ```
    pub async fn execute(&self) -> Result<(), LateriteError> {
        self.execute_with(&self.app_state.db_pool).await
    }

    /// Like [`execute`](Self::execute), but runs against the provided executor
    /// (e.g. `&mut *tx`) so the insert can participate in a transaction.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let mut tx = state.db_pool.begin().await?;
    /// Insert::new("users", &state)
    ///     .set("user_name", "John")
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

        for col in &query_builder.columns {
            query = col.value.bind(query);
        }

        query.execute(executor).await.map_err(map_insert_error)?;

        Ok(())
    }

    /// Executes the INSERT query and fetches the returned row.
    ///
    /// Requires `.returning(column)` to be set before calling.
    ///
    /// # Type Parameters
    ///
    /// * `T` - The type to deserialize the returned row into. Must implement `FromRow<PgRow>`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let row: UserRow = Insert::new("users", &state)
    ///     .set("user_name", "John")
    ///     .returning("user_id")
    ///     .fetch_one::<UserRow>()
    ///     .await?;
    /// ```
    pub async fn fetch_one<T>(&self) -> Result<T, LateriteError>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        self.fetch_one_with(&self.app_state.db_pool).await
    }

    /// Like [`fetch_one`](Self::fetch_one), but runs against the provided
    /// executor (e.g. `&mut *tx`) so the insert can participate in a transaction.
    pub async fn fetch_one_with<'e, E, T>(&self, executor: E) -> Result<T, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let query_builder = self.build_query()?;
        let mut query = sqlx::query(&query_builder.sql);

        for col in &query_builder.columns {
            query = col.value.bind(query);
        }

        match query.fetch_one(executor).await {
            Ok(row) => T::from_row(&row).map_err(|e| LateriteError {
                message: e.to_string(),
                error: "postgres-insert-error".to_string(),
            }),
            Err(e) => Err(map_insert_error(e)),
        }
    }
}

fn map_insert_error(e: sqlx::Error) -> LateriteError {
    if let Some(db_err) = e.as_database_error() {
        if db_err.code().as_deref() == Some("23505") {
            let constraint_name = db_err.constraint().unwrap_or("unknown");
            return LateriteError {
                message: format!(
                    "A record with this association already exists (constraint: {})",
                    constraint_name
                ),
                error: "duplicate-association".to_string(),
            };
        }

        if db_err.code().as_deref() == Some("23503") {
            return LateriteError {
                message: "Referenced record does not exist".to_string(),
                error: "foreign-key-violation".to_string(),
            };
        }
    }

    LateriteError {
        message: e.to_string(),
        error: "postgres-insert-error".to_string(),
    }
}

#[derive(Debug)]
struct QueryBuilder {
    sql: String,
    columns: Vec<InsertColumn>,
}
