// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::utils::error::LateriteError;

use super::filter::Filter;
use super::join::Join;
use super::name;

#[derive(Debug, Clone)]
enum Aggregate {
    Count,
    JsonAgg,
}

/// A correlated subquery selected as one column, aggregated to a single value.
///
/// Like [`Join`], `from_column` lives on the outer query (the base table unless
/// [`from_table`](Self::from_table) says otherwise) and `to_column` on the
/// subquery's own table.
///
/// # Examples
///
/// ```rust,ignore
/// select
///     .subquery(
///         Subquery::count("comments", "task_id", "comment_associated_id").from_table("tasks"),
///         "comment_count",
///     )
///     .subquery(
///         Subquery::json_agg("task_associations", "task_id", "task_association_task_id")
///             .alias("collab_assoc")
///             .from_table("tasks")
///             .filter(col("task_association_type").table("collab_assoc").eq("user"))
///             .join(
///                 Join::inner("users", "task_association_associated_id", "user_id")
///                     .columns(["user_id", "first_name", "last_name"]),
///             ),
///         "collaborators",
///     );
/// ```
#[derive(Debug, Clone)]
pub struct Subquery {
    table: String,
    alias: Option<String>,
    from_column: String,
    from_table: Option<String>,
    to_column: String,
    columns: Vec<String>,
    joins: Vec<Join>,
    filters: Vec<Filter>,
    order_by_col: Option<String>,
    order_by_expression: Option<String>,
    collation: Option<String>,
    aggregate: Aggregate,
}

impl Subquery {
    /// `COUNT(*)` of the matching rows.
    pub fn count(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self::new(table, from_column, to_column, Aggregate::Count)
    }

    /// The matching rows as a JSON array of objects keyed by column name, `[]`
    /// when there are none. Each object holds the subquery's
    /// [`columns`](Self::columns) plus the columns of its joins.
    pub fn json_agg(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self::new(table, from_column, to_column, Aggregate::JsonAgg)
    }

    fn new(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
        aggregate: Aggregate,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            columns: Vec::new(),
            joins: Vec::new(),
            filters: Vec::new(),
            order_by_col: None,
            order_by_expression: None,
            collation: None,
            aggregate,
        }
    }

    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    pub fn from_table(mut self, table: impl Into<String>) -> Self {
        self.from_table = Some(table.into());
        self
    }

    pub fn columns<I, S>(mut self, columns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.columns = columns
            .into_iter()
            .map(|s| s.as_ref().to_string())
            .collect();
        self
    }

    pub fn join(mut self, join: Join) -> Self {
        self.joins.push(join);
        self
    }

    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Orders the objects of a [`json_agg`](Self::json_agg) array by a column
    /// of the subquery's own table. Without it the array has no fixed order.
    pub fn order_by(mut self, column: impl Into<String>) -> Self {
        self.order_by_col = Some(column.into());
        self
    }

    /// Orders the objects of a [`json_agg`](Self::json_agg) array by a raw SQL
    /// expression, for an order [`order_by`](Self::order_by) can't express,
    /// such as one that depends on the outer row. It takes the place of
    /// `order_by` and its collation. Callers are responsible for ensuring the
    /// SQL is trusted — NEVER pass user input.
    pub fn order_by_expression(mut self, expression: impl Into<String>) -> Self {
        self.order_by_expression = Some(expression.into());
        self
    }

    /// Sets the collation used by [`order_by`](Self::order_by).
    pub fn collate(mut self, collation: impl Into<String>) -> Self {
        self.collation = Some(collation.into());
        self
    }

    /// The filters with placeholders, in the order they appear in the SQL.
    pub(crate) fn bound_filters(&self) -> Vec<Filter> {
        self.joins
            .iter()
            .flat_map(|join| join.filters.clone())
            .chain(self.filters.clone())
            .collect()
    }

    pub(crate) fn build_sql(
        &self,
        base_table_ref: &str,
        prefix: &str,
        param_index: &mut i32,
    ) -> Result<String, LateriteError> {
        name::ensure_name(&self.table)?;
        name::ensure_name(&self.from_column)?;
        name::ensure_name(&self.to_column)?;
        name::ensure_names(
            self.alias
                .iter()
                .chain(&self.from_table)
                .chain(&self.order_by_col)
                .chain(&self.collation)
                .chain(&self.columns),
        )?;

        let table = prefixed(prefix, &self.table);
        let table_ref = match &self.alias {
            Some(alias) => prefixed(prefix, alias),
            None => table.clone(),
        };
        let from_table = match &self.from_table {
            Some(from_table) => prefixed(prefix, from_table),
            None => base_table_ref.to_string(),
        };

        let aggregate = match self.aggregate {
            Aggregate::Count => "COUNT(*)".to_string(),
            Aggregate::JsonAgg => {
                let mut pairs: Vec<String> = self
                    .columns
                    .iter()
                    .map(|column| format!("'{column}', {table_ref}.{column}"))
                    .collect();
                for join in &self.joins {
                    let join_ref = join.table_ref(prefix);
                    for column in join.columns.iter().flatten() {
                        pairs.push(format!("'{column}', {join_ref}.{column}"));
                    }
                }
                let order_sql = match (&self.order_by_expression, &self.order_by_col) {
                    (Some(expression), _) => format!(" ORDER BY {expression}"),
                    (None, Some(order_col)) => {
                        let collation_sql = self
                            .collation
                            .as_ref()
                            .map(|collation| format!(" COLLATE \"{collation}\""))
                            .unwrap_or_default();
                        format!(" ORDER BY {table_ref}.{order_col}{collation_sql}")
                    }
                    (None, None) => String::new(),
                };
                format!(
                    "COALESCE(jsonb_agg(jsonb_build_object({}){order_sql}), '[]'::jsonb)",
                    pairs.join(", ")
                )
            }
        };

        let mut sql = format!("SELECT {aggregate} FROM {table}");
        if self.alias.is_some() {
            sql.push_str(&format!(" AS {table_ref}"));
        }

        for join in &self.joins {
            sql.push(' ');
            sql.push_str(&join.build_join_sql(&table_ref, prefix, param_index)?);
        }

        sql.push_str(&format!(
            " WHERE {table_ref}.{} = {from_table}.{}",
            self.to_column, self.from_column
        ));

        for filter in &self.filters {
            sql.push_str(" AND ");
            sql.push_str(&filter.build_sql(param_index, prefix)?);
        }

        Ok(sql)
    }
}

fn prefixed(prefix: &str, name: &str) -> String {
    if name.starts_with(&format!("{prefix}_")) {
        name.to_string()
    } else {
        format!("{prefix}_{name}")
    }
}
