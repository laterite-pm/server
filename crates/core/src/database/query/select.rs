// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::any::Any;

use serde::Deserialize;
use sqlx::postgres::PgRow;
use sqlx::prelude::FromRow;

use crate::database::query_v1::JsonRow;
use crate::database::transform::apply_transformers;
use crate::utils::error::LateriteError;
use crate::AppState;

use super::filter::{Filter, FilterGroup};
use super::join::Join;
use super::name;
use super::subquery::Subquery;

/// A type-safe builder for creating PostgreSQL SELECT queries.
///
/// # Examples
///
/// ```rust
/// use query_v2::{Select, col};
///
/// // Simple query
/// let users = Select::new("users", &state)
///     .columns(&["id", "name", "email"])
///     .filter(col("status").eq("active"))
///     .limit(10)
///     .fetch_all::<User>()
///     .await?;
///
/// // Complex query with joins and multiple filters
/// let results = Select::new("tasks", &state)
///     .columns(&["task_id", "task_name"])
///     .join(Join::left("users", "task_owner_id", "user_id")
///         .select(&["user_name", "user_email"]))
///     .filter(col("task_status").eq("in_progress"))
///     .filter(col("task_priority").gt(3))
///     .order_by(vec!["created_at".to_string()])
///     .order(Order::Desc)
///     .limit(20)
///     .offset(0)
///     .fetch_all::<JsonRow>()
///     .await?;
/// ```
#[derive(Clone)]
pub struct Select<'a> {
    table: &'a str,
    alias: Option<String>,
    columns: Option<Vec<String>>,
    expressions: Vec<(String, String)>,
    subqueries: Vec<(Subquery, String)>,
    joins: Vec<Join>,
    filters: Vec<Filter>,
    filter_expressions: Vec<String>,
    filter_groups: Vec<FilterGroup>,
    order_by_cols: Vec<String>,
    order_by_table: Option<String>,
    order_dir: Order,
    collation: Option<String>,
    order_bys: Vec<OrderBy>,
    limit_val: Option<u32>,
    // Tells a limit that was asked for from the default one, which a side of
    // a union loses.
    limit_set: bool,
    offset_val: Option<u32>,
    destinct: bool,
    for_update: bool,
    union_all: Option<Box<Select<'a>>>,
    app_state: &'a AppState,
}

/// Sort order for ORDER BY clauses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Asc,
    Desc,
}

impl Order {
    fn as_sql(&self) -> &str {
        match self {
            Order::Asc => "ASC",
            Order::Desc => "DESC",
        }
    }
}

pub trait OrderByColumns {
    fn into_columns(self) -> Vec<String>;
}

impl OrderByColumns for Vec<String> {
    fn into_columns(self) -> Vec<String> {
        self
    }
}

#[derive(Clone)]
pub struct OrderBy {
    pub column: String,
    /// The table (or alias) the column lives on; the base table if `None`.
    pub table: Option<String>,
    pub order: Order,
    pub collation: Option<String>,
}

impl<'a> Select<'a> {
    /// Creates a new `Select` builder for the specified table.
    ///
    /// # Arguments
    ///
    /// * `table` - The base table name (without prefix)
    /// * `app_state` - Application state containing database configuration and connection pool
    ///
    /// # Examples
    ///
    /// ```rust
    /// let select = Select::new("users", &app_state);
    /// ```
    pub fn new(table: &'a str, app_state: &'a AppState) -> Self {
        Self {
            table,
            alias: None,
            columns: None,
            expressions: Vec::new(),
            subqueries: Vec::new(),
            joins: Vec::new(),
            filters: Vec::new(),
            filter_expressions: Vec::new(),
            filter_groups: Vec::new(),
            order_by_cols: Vec::new(),
            order_by_table: None,
            order_dir: Order::Asc,
            collation: None,
            order_bys: Vec::new(),
            limit_val: Some(10),
            limit_set: false,
            offset_val: None,
            destinct: false,
            for_update: false,
            union_all: None,
            app_state,
        }
    }

    /// Locks selected rows until the transaction ends; use with a transactional executor.
    pub fn for_update(mut self) -> Self {
        self.for_update = true;
        self
    }

    /// Returns every table involved in this query — the base table followed by
    /// each joined table (in join order, without prefix or alias).
    pub fn tables(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::with_capacity(1 + self.joins.len());
        out.push(self.table);
        for join in &self.joins {
            out.push(join.table.as_str());
        }
        if let Some(other) = &self.union_all {
            out.extend(other.tables());
        }
        out
    }

    /// Specifies which columns to select from the base table.
    ///
    /// If not called, all columns (*) will be selected.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.columns(&["id", "name", "email"]);
    /// ```
    pub fn columns<I, S>(mut self, columns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.columns = Some(
            columns
                .into_iter()
                .map(|s| s.as_ref().to_string())
                .collect(),
        );
        self
    }

    /// Adds a single column to the select list.
    ///
    /// If no columns were specified before, this initializes the list.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.column("id").column("name");
    /// ```
    pub fn column<S>(mut self, column: S) -> Self
    where
        S: AsRef<str>,
    {
        match &mut self.columns {
            Some(columns) => columns.push(column.as_ref().to_string()),
            None => {
                self.columns = Some(vec![column.as_ref().to_string()]);
            }
        }

        self
    }

    /// Appends a raw SQL expression to the SELECT list, aliased as `alias`.
    ///
    /// The expression is emitted verbatim as `<expr> AS <alias>` — it is not
    /// prefixed with the base table and cannot reference bound parameters.
    /// This is an escape hatch for things the structured builder can't express
    /// (correlated subqueries, COALESCE wrappers, CASE expressions). Callers
    /// are responsible for ensuring the SQL is trusted — NEVER pass user input.
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// select.expression(
    ///     "(SELECT COUNT(*) FROM lt_comments \
    ///       WHERE lt_comments.comment_associated_id = lt_tasks.task_id)",
    ///     "comment_count",
    /// );
    /// ```
    pub fn expression(mut self, expr: impl Into<String>, alias: impl Into<String>) -> Self {
        self.expressions.push((expr.into(), alias.into()));
        self
    }

    /// Selects a correlated [`Subquery`] as the column `alias`. Its filter
    /// values are bound like any other.
    pub fn subquery(mut self, subquery: Subquery, alias: impl Into<String>) -> Self {
        self.subqueries.push((subquery, alias.into()));
        self
    }

    /// Gives the base table in the FROM clause an SQL alias.
    ///
    /// The alias is used for base table selections, joins from the base table,
    /// and ordering.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let select = Select::new("task_associations", &app_state)
    ///     .alias("section_assoc");
    /// ```
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Adds a table join to the query.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.join(Join::left("profiles", "user_id", "id"));
    /// ```
    pub fn join(mut self, join: Option<Join>) -> Self {
        if let Some(join) = join {
            self.joins.push(join);
        }
        self
    }

    /// Adds multiple table joins to the query.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.joins(vec![
    ///     Join::left("profiles", "user_id", "id"),
    ///     Join::left("settings", "user_id", "id"),
    /// ]);
    /// ```
    pub fn joins(mut self, joins: Option<Vec<Join>>) -> Self {
        if let Some(joins) = joins {
            self.joins.extend(joins);
        }
        self
    }

    /// Adds a filter condition to the WHERE clause.
    ///
    /// Multiple filters are combined with AND logic by default.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select
    ///     .filter(col("status").eq("active"))
    ///     .filter(col("age").gt(18));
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
    /// select.filters(vec![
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

    /// Adds a raw SQL predicate to the WHERE clause, combined with the other
    /// filters using AND.
    ///
    /// The predicate is emitted verbatim and cannot bind parameters, so any
    /// value in it has to be inlined. This is an escape hatch for conditions
    /// the structured filters can't express, such as one over a COALESCE of two
    /// columns. Callers are responsible for ensuring the SQL is trusted —
    /// NEVER pass user input.
    pub fn filter_expression(mut self, expression: impl Into<String>) -> Self {
        self.filter_expressions.push(expression.into());
        self
    }

    /// Adds a filter group (for complex AND/OR logic).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use query_v2::{or, col};
    ///
    /// select.filter_group(or(&[
    ///     col("status").eq("active"),
    ///     col("status").eq("pending"),
    /// ]));
    /// ```
    pub fn filter_group(mut self, group: FilterGroup) -> Self {
        self.filter_groups.push(group);
        self
    }

    /// Adds multiple filter groups (for complex AND/OR logic).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use query_v2::{or, col};
    ///
    /// select.filter_group(vec![or(&[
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

    /// Sets the columns to order results by, in the order they are given.
    ///
    /// Ordering on more than one column is what keeps a paged query stable:
    /// rows the leading column holds the same value for come back in no
    /// particular order, so a tied row may show up on two pages and another on
    /// none. Follow the leading column with something unique to break the tie.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.order_by(vec!["created_at".to_string()]);
    /// select.order_by(vec![
    ///     "task_association_order_key".to_string(),
    ///     "task_association_id".to_string(),
    /// ]);
    /// ```
    pub fn order_by(mut self, columns: impl OrderByColumns) -> Self {
        self.order_by_cols = columns.into_columns();
        self
    }

    /// When non-empty, takes the place of [`order_by`](Self::order_by),
    /// [`order_by_table`](Self::order_by_table), [`order`](Self::order), and
    /// [`collate`](Self::collate).
    pub fn order_bys(mut self, order_bys: Vec<OrderBy>) -> Self {
        self.order_bys = order_bys;
        self
    }

    /// Sets the table (or alias) whose column the results are ordered by.
    ///
    /// If not specified, the order column is qualified with the base table.
    /// Use this to order by a column from a joined table.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select
    ///     .join(Join::left("users", "task_owner_id", "user_id"))
    ///     .order_by(vec!["user_name".to_string()])
    ///     .order_by_table("users");
    /// ```
    pub fn order_by_table(mut self, table: impl Into<Option<String>>) -> Self {
        self.order_by_table = table.into();
        self
    }

    /// Sets the direction to order results in.
    ///
    /// If not specified, the default order direction is "Asc".
    ///
    /// # Examples
    ///
    /// ```rust
    /// // Uses the default ordering (Asc)
    /// select.order(None);
    ///
    /// // Explicit ordering
    /// select.order(Order::Desc);
    /// select.order(Some(Order::Asc));
    /// ```
    pub fn order<O>(mut self, order: O) -> Self
    where
        O: Into<Option<Order>>,
    {
        if let Some(order) = order.into() {
            self.order_dir = order
        }
        self
    }

    /// Sets the collation the results are ordered by (e.g., "C" for
    /// case-sensitive).
    ///
    /// The collation applies to the leading order column, the one the rows are
    /// actually sorted by; the columns after it only break its ties and are
    /// typically ids, which carry no collation at all.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.order_by(vec!["name".to_string()]).collate("C");
    /// ```
    pub fn collate(mut self, collation: impl Into<Option<String>>) -> Self {
        self.collation = collation.into();
        self
    }

    /// Controls whether the query uses `SELECT DISTINCT`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.destinct(true);
    /// ```
    pub fn destinct(mut self, destinct: bool) -> Self {
        self.destinct = destinct;
        self
    }

    /// Sets the maximum number of rows to return.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.limit(50);
    /// select.limit(None::<u32>);
    /// ```
    pub fn limit<I: Into<Option<u32>>>(mut self, limit: I) -> Self {
        if let Some(limit) = limit.into() {
            self.limit_val = Some(limit);
            self.limit_set = true;
        }
        self
    }

    /// Sets the number of rows to skip before returning results.
    ///
    /// # Examples
    ///
    /// ```rust
    /// select.offset(20);
    /// select.offset(None::<u32>);
    /// ```
    pub fn offset<I: Into<Option<u32>>>(mut self, offset: I) -> Self {
        if let Some(offset) = offset.into() {
            self.offset_val = Some(offset);
        }
        self
    }

    /// Combines this select with `other` using `UNION ALL`.
    ///
    /// Both sides need explicit `columns`. The result has every column of both
    /// sides under its own name, and a side gets NULL for the columns it
    /// doesn't have. Filters apply to their own side; order, limit, offset
    /// and expressions of this select apply to the combined rows, so order
    /// columns must be columns of either side. Running the query fails with
    /// `invalid-union` when `other` has any of those four or a union of its
    /// own, when this select is ordered with `order_bys` or `order_by_table`,
    /// or when either side has a join or a subquery.
    pub fn union_all(mut self, other: Select<'a>) -> Self {
        self.union_all = Some(Box::new(other));
        self
    }

    /// Joins, filters and subqueries check their own names when they are built.
    fn ensure_names(&self) -> Result<(), LateriteError> {
        name::ensure_name(self.table)?;
        name::ensure_names(
            self.alias
                .iter()
                .chain(self.columns.iter().flatten())
                .chain(&self.order_by_cols)
                .chain(&self.order_by_table)
                .chain(&self.collation)
                .chain(self.expressions.iter().map(|(_, alias)| alias))
                .chain(self.subqueries.iter().map(|(_, alias)| alias)),
        )?;

        for order_by in &self.order_bys {
            name::ensure_name(&order_by.column)?;
            name::ensure_names(order_by.table.iter().chain(&order_by.collation))?;
        }

        Ok(())
    }

    /// Refuses everything a union would otherwise leave out without a word.
    fn ensure_union(&self, other: &Select<'a>) -> Result<(), LateriteError> {
        other.ensure_names()?;

        if self.columns.is_none() || other.columns.is_none() {
            return Err(LateriteError {
                message: "Both sides of a union need explicit columns".to_string(),
                error: "invalid-union".to_string(),
            });
        }

        if !self.joins.is_empty()
            || !other.joins.is_empty()
            || !self.subqueries.is_empty()
            || !other.subqueries.is_empty()
        {
            return Err(LateriteError {
                message: "Joins and subqueries are not supported in a union".to_string(),
                error: "invalid-union".to_string(),
            });
        }

        if !self.order_bys.is_empty() || self.order_by_table.is_some() {
            return Err(LateriteError {
                message: "A union is ordered with order_by only".to_string(),
                error: "invalid-union".to_string(),
            });
        }

        if other.limit_set
            || other.offset_val.is_some()
            || !other.order_by_cols.is_empty()
            || !other.order_bys.is_empty()
            || !other.expressions.is_empty()
        {
            return Err(LateriteError {
                message: "Order, limit, offset and expressions belong on the first select of a union"
                    .to_string(),
                error: "invalid-union".to_string(),
            });
        }

        if other.union_all.is_some() {
            return Err(LateriteError {
                message: "A union has two sides".to_string(),
                error: "invalid-union".to_string(),
            });
        }

        Ok(())
    }

    fn build_query(&self) -> Result<QueryBuilder, LateriteError> {
        self.ensure_names()?;

        let Some(other) = &self.union_all else {
            return self.build_select(1);
        };

        self.ensure_union(other)?;

        // ensure_union refused a side without columns
        let left_columns = self.columns.as_deref().unwrap_or_default();
        let right_columns = other.columns.as_deref().unwrap_or_default();

        let mut combined_columns = left_columns.to_vec();
        for column in right_columns {
            if !combined_columns.contains(column) {
                combined_columns.push(column.clone());
            }
        }

        let union_side = |select: &Select<'a>, own_columns: &[String]| {
            let mut side = select.clone();
            side.columns = Some(Vec::new());
            side.expressions = combined_columns
                .iter()
                .map(|column| {
                    let value = if own_columns.contains(column) { column } else { "NULL" };
                    (value.to_string(), column.clone())
                })
                .collect();
            side.union_all = None;
            side.order_by_cols.clear();
            side.order_bys.clear();
            side.limit_val = None;
            side.offset_val = None;
            side.for_update = false;
            side
        };

        let left = union_side(self, left_columns).build_select(1)?;
        let right = union_side(other, right_columns).build_select(left.next_param_index)?;

        let mut sql = String::from("SELECT *");
        for (expr, alias) in &self.expressions {
            sql.push_str(&format!(", {expr} AS {alias}"));
        }
        sql.push_str(&format!(
            " FROM ({} UNION ALL {}) AS combined",
            left.sql, right.sql
        ));

        if !self.order_by_cols.is_empty() {
            let order_parts: Vec<String> = self
                .order_by_cols
                .iter()
                .enumerate()
                .map(|(i, column)| {
                    let collation = match (&self.collation, i) {
                        (Some(collation), 0) => format!(" COLLATE \"{collation}\""),
                        _ => String::new(),
                    };
                    format!("combined.{column}{collation} {}", self.order_dir.as_sql())
                })
                .collect();
            sql.push_str(&format!(" ORDER BY {}", order_parts.join(", ")));
        }

        if let Some(limit) = self.limit_val {
            sql.push_str(&format!(" LIMIT {limit}"));
        }

        if let Some(offset) = self.offset_val {
            sql.push_str(&format!(" OFFSET {offset}"));
        }

        // Flattened in placeholder order so the bind loops stay correct
        let next_param_index = right.next_param_index;
        let mut filters = Vec::new();
        for side in [left, right] {
            filters.extend(side.filters);
            for group in side.filter_groups {
                filters.extend(group.filters);
            }
        }

        Ok(QueryBuilder {
            sql,
            filters,
            filter_groups: Vec::new(),
            subqueries: Vec::new(),
            joins: Vec::new(),
            next_param_index,
        })
    }

    /// Builds the SQL query and returns a QueryBuilder ready for execution.
    ///
    /// This is an internal method used by fetch_all and fetch_one.
    fn build_select(&self, first_param_index: i32) -> Result<QueryBuilder, LateriteError> {
        let prefix = &self.app_state.config.database.table_prefix;
        let base_table = if self.table.starts_with(&format!("{prefix}_")) {
            self.table.to_string()
        } else {
            format!("{prefix}_{}", self.table)
        };
        let base_table_ref = if let Some(ref alias) = self.alias {
            if alias.starts_with(&format!("{prefix}_")) {
                alias.clone()
            } else {
                format!("{prefix}_{alias}")
            }
        } else {
            base_table.clone()
        };
        let mut sql = String::from("SELECT ");
        let mut param_index = first_param_index;
        let mut column_parts = Vec::new();

        if self.destinct {
            sql.push_str("DISTINCT ");
        }

        if let Some(ref cols) = self.columns {
            for col in cols {
                column_parts.push(format!("{}.{}", base_table_ref, col));
            }
        } else {
            column_parts.push(format!("{}.*", base_table_ref));
        }

        for join in &self.joins {
            // Joins with an explicitly empty column list contribute no columns
            let join_columns = join.build_column_sql(prefix);
            if !join_columns.is_empty() {
                column_parts.push(join_columns);
            }
        }

        for (expr, alias) in &self.expressions {
            column_parts.push(format!("{expr} AS {alias}"));
        }

        for (subquery, alias) in &self.subqueries {
            let sql = subquery.build_sql(&base_table_ref, prefix, &mut param_index)?;
            column_parts.push(format!("({sql}) AS {alias}"));
        }

        sql.push_str(&column_parts.join(", "));
        if let Some(ref alias) = self.alias {
            let alias = if alias.starts_with(&format!("{prefix}_")) {
                alias.clone()
            } else {
                format!("{prefix}_{alias}")
            };
            sql.push_str(&format!(" FROM {} AS {}", base_table, alias));
        } else {
            sql.push_str(&format!(" FROM {}", base_table));
        }

        for join in &self.joins {
            sql.push(' ');
            sql.push_str(&join.build_join_sql(&base_table_ref, prefix, &mut param_index)?);
        }

        if !self.filters.is_empty()
            || !self.filter_groups.is_empty()
            || !self.filter_expressions.is_empty()
        {
            sql.push_str(" WHERE ");
            let mut where_parts = Vec::new();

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

            for expression in &self.filter_expressions {
                where_parts.push(format!("({expression})"));
            }

            sql.push_str(&where_parts.join(" AND "));
        }

        let order_bys: Vec<OrderBy> = if !self.order_bys.is_empty() {
            self.order_bys.clone()
        } else {
            self.order_by_cols
                .iter()
                .enumerate()
                .map(|(i, order_col)| OrderBy {
                    column: order_col.clone(),
                    table: self.order_by_table.clone(),
                    order: self.order_dir,
                    // Only the leading column sorts the rows, the ones after it
                    // break its ties and are collated by their own type
                    collation: if i == 0 { self.collation.clone() } else { None },
                })
                .collect()
        };

        if !order_bys.is_empty() {
            let order_parts: Vec<String> = order_bys
                .iter()
                .map(|order_by| {
                    let order_table_ref = match &order_by.table {
                        Some(table) if table.starts_with(&format!("{prefix}_")) => table.clone(),
                        Some(table) => format!("{prefix}_{table}"),
                        None => base_table_ref.clone(),
                    };
                    let collation = order_by
                        .collation
                        .as_ref()
                        .map(|c| format!(" COLLATE \"{}\"", c))
                        .unwrap_or_default();

                    format!(
                        "{}.{}{} {}",
                        order_table_ref,
                        order_by.column,
                        collation,
                        order_by.order.as_sql()
                    )
                })
                .collect();

            sql.push_str(&format!(" ORDER BY {}", order_parts.join(", ")));
        }

        if let Some(limit) = self.limit_val {
            sql.push_str(&format!(" LIMIT {}", limit));
        }

        if let Some(offset) = self.offset_val {
            sql.push_str(&format!(" OFFSET {}", offset));
        }

        if self.for_update {
            sql.push_str(" FOR UPDATE");
        }

        Ok(QueryBuilder {
            sql,
            filters: self.filters.clone(),
            filter_groups: self.filter_groups.clone(),
            subqueries: self
                .subqueries
                .iter()
                .flat_map(|(subquery, _)| subquery.bound_filters())
                .collect(),
            joins: self.joins.iter().flat_map(|j| j.filters.clone()).collect(),
            next_param_index: param_index,
        })
    }

    /// Executes the query and fetches all matching rows.
    ///
    /// # Type Parameters
    ///
    /// * `T` - The type to deserialize each row into. Must implement `FromRow<PgRow>`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let users: Vec<User> = select.fetch_all().await?;
    /// let rows: Vec<JsonRow> = select.fetch_all().await?;
    /// ```
    pub async fn fetch_all<T>(&self) -> Result<Vec<T>, LateriteError>
    where
        T: 'static + for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        self.fetch_all_with(&self.app_state.db_pool).await
    }

    /// Runs the query against the provided executor, allowing transactional reads.
    pub async fn fetch_all_with<'e, E, T>(&self, executor: E) -> Result<Vec<T>, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
        T: 'static + for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let query_builder = self.build_query()?;
        let mut query = sqlx::query(&query_builder.sql);

        for filter in &query_builder.subqueries {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for filter in &query_builder.joins {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for filter in &query_builder.filters {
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

        let mut data: Vec<T> = match query.fetch_all(executor).await {
            Ok(rows) => rows
                .iter()
                .map(|row| T::from_row(row))
                .collect::<Result<Vec<T>, sqlx::Error>>()
                .map_err(|e| LateriteError {
                    message: e.to_string(),
                    error: "postgres-fetch-error".to_string(),
                })?,
            Err(e) => {
                return Err(LateriteError {
                    message: e.to_string(),
                    error: "postgres-fetch-error".to_string(),
                });
            }
        };

        {
            let any: &mut dyn Any = &mut data;
            if let Some(json_rows) = any.downcast_mut::<Vec<JsonRow>>() {
                let tables = self.tables();
                apply_transformers(&tables, json_rows, self.app_state).await?;
            }
        }

        Ok(data)
    }

    /// Executes the query and fetches exactly one row.
    ///
    /// # Type Parameters
    ///
    /// * `T` - The type to deserialize the row into. Must implement `FromRow<PgRow>`.
    ///
    /// # Errors
    ///
    /// Returns an error if no rows are found or if more than one row is returned.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let user: User = select.fetch_one().await?;
    /// ```
    pub async fn fetch_one<T>(&self) -> Result<T, LateriteError>
    where
        T: 'static + for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        self.fetch_one_with(&self.app_state.db_pool).await
    }

    /// Runs the query against the provided executor, allowing transactional reads and locks.
    pub async fn fetch_one_with<'e, E, T>(&self, executor: E) -> Result<T, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
        T: 'static + for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let query_builder = self.build_query()?;
        let mut query = sqlx::query(&query_builder.sql);

        // Bind in the placeholder order of build_query: subqueries, joins, filters
        for filter in &query_builder.subqueries {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for filter in &query_builder.joins {
            for value in &filter.values {
                query = value.bind(query);
            }
        }

        for filter in &query_builder.filters {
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

        let mut data: T = match query.fetch_one(executor).await {
            Ok(row) => T::from_row(&row).map_err(|e| LateriteError {
                message: e.to_string(),
                error: "postgres-fetch-error".to_string(),
            })?,
            Err(e) => {
                if let sqlx::Error::RowNotFound = e {
                    return Err(LateriteError {
                        message: "No rows found".to_string(),
                        error: "row-not-found".to_string(),
                    });
                }
                return Err(LateriteError {
                    message: e.to_string(),
                    error: "postgres-fetch-error".to_string(),
                });
            }
        };

        {
            let any: &mut dyn Any = &mut data;
            if let Some(json_row) = any.downcast_mut::<JsonRow>() {
                let tables = self.tables();
                apply_transformers(&tables, std::slice::from_mut(json_row), self.app_state).await?;
            }
        }

        Ok(data)
    }

    /// Checks if any rows exist matching the query conditions. For a union,
    /// whether either side has such a row.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let exists: bool = select.exists().await?;
    /// ```
    pub async fn exists(&self) -> Result<bool, LateriteError> {
        self.exists_with(&self.app_state.db_pool).await
    }

    /// Runs the query against the provided executor, allowing transactional reads.
    pub async fn exists_with<'e, E>(&self, executor: E) -> Result<bool, LateriteError>
    where
        E: sqlx::Executor<'e, Database = sqlx::Postgres>,
    {
        self.ensure_names()?;

        let mut sides = vec![self];
        if let Some(other) = &self.union_all {
            self.ensure_union(other)?;
            sides.push(other);
        }

        let mut param_index = 1i32;
        let mut exists_parts = Vec::new();
        for side in &sides {
            exists_parts.push(side.build_exists(&mut param_index)?);
        }
        let sql = format!("SELECT {}", exists_parts.join(" OR "));

        let mut query = sqlx::query_scalar::<_, bool>(&sql);

        // Bind in the placeholder order of build_exists, one side after the other
        for side in &sides {
            for join in &side.joins {
                for filter in &join.filters {
                    for value in &filter.values {
                        query = value.bind_scalar(query);
                    }
                }
            }

            for filter in &side.filters {
                for value in &filter.values {
                    query = value.bind_scalar(query);
                }
            }

            for group in &side.filter_groups {
                for filter in &group.filters {
                    for value in &filter.values {
                        query = value.bind_scalar(query);
                    }
                }
            }
        }

        query
            .fetch_one(executor)
            .await
            .map_err(|e| LateriteError {
                message: e.to_string(),
                error: "postgres-fetch-error".to_string(),
            })
    }

    fn build_exists(&self, param_index: &mut i32) -> Result<String, LateriteError> {
        let prefix = &self.app_state.config.database.table_prefix;
        let base_table = if self.table.starts_with(&format!("{prefix}_")) {
            self.table.to_string()
        } else {
            format!("{prefix}_{}", self.table)
        };
        let base_table_ref = if let Some(ref alias) = self.alias {
            if alias.starts_with(&format!("{prefix}_")) {
                alias.clone()
            } else {
                format!("{prefix}_{alias}")
            }
        } else {
            base_table.clone()
        };
        let mut sql = if self.alias.is_some() {
            format!("EXISTS (SELECT 1 FROM {} AS {}", base_table, base_table_ref)
        } else {
            format!("EXISTS (SELECT 1 FROM {}", base_table)
        };

        for join in &self.joins {
            sql.push(' ');
            sql.push_str(&join.build_join_sql(&base_table_ref, prefix, param_index)?);
        }

        if !self.filters.is_empty()
            || !self.filter_groups.is_empty()
            || !self.filter_expressions.is_empty()
        {
            sql.push_str(" WHERE ");
            let mut where_parts = Vec::new();

            for filter in &self.filters {
                where_parts.push(filter.build_sql(param_index, prefix)?);
            }

            for group in &self.filter_groups {
                let mut group_parts = Vec::new();
                for filter in &group.filters {
                    group_parts.push(filter.build_sql(param_index, prefix)?);
                }
                if !group_parts.is_empty() {
                    where_parts.push(format!(
                        "({})",
                        group_parts.join(&format!(" {} ", group.operator.as_sql()))
                    ));
                }
            }

            for expression in &self.filter_expressions {
                where_parts.push(format!("({expression})"));
            }

            sql.push_str(&where_parts.join(" AND "));
        }

        sql.push(')');

        Ok(sql)
    }
}

/// Internal helper for building queries with bound values.
#[derive(Debug)]
struct QueryBuilder {
    sql: String,
    filters: Vec<Filter>,
    filter_groups: Vec<FilterGroup>,
    subqueries: Vec<Filter>,
    joins: Vec<Filter>,
    next_param_index: i32,
}
