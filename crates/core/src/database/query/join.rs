// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::utils::error::LateriteError;

use super::filter::Filter;
use super::select::Order;

/// Represents a table join in a SQL query.
///
/// Joins are built using a fluent API that ensures all required
/// information is provided at compile time.
///
/// # Examples
///
/// ```rust
/// // Simple left join
/// let join = Join::left("profiles", "user_id", "id");
///
/// // Inner join with specific columns
/// let join = Join::inner("profiles", "user_id", "id")
///     .select(&["bio", "avatar_url"]);
///
/// // Join with additional filter
/// let join = Join::left("profiles", "user_id", "id")
///     .filter(col("is_public").eq(true));
/// ```
#[derive(Debug, serde::Deserialize, Clone)]
pub struct Join {
    pub(crate) table: String,
    pub(crate) alias: Option<String>,
    pub(crate) join_type: JoinType,
    pub(crate) from_column: String,
    pub(crate) from_table: Option<String>,
    pub(crate) to_column: String,
    pub(crate) to_table: Option<String>,
    pub(crate) columns: Option<Vec<String>>,
    pub(crate) filters: Vec<Filter>,
    order_by_col: Option<String>,
    order_dir: Option<Order>,
    collation: Option<String>,
    limit_val: Option<u32>,
}

/// The type of SQL join to perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinType {
    /// INNER JOIN - only returns rows where the join condition matches
    Inner,
    /// LEFT JOIN - returns all rows from the left table, with NULLs for non-matching right rows
    Left,
    /// LEFT JOIN LATERAL - evaluates a joined subquery for each row from the left table
    LeftLateral,
    /// RIGHT JOIN - returns all rows from the right table, with NULLs for non-matching left rows
    Right,
    /// FULL OUTER JOIN - returns all rows from both tables
    FullOuter,
}

impl JoinType {
    /// Returns the SQL representation of this join type.
    pub fn as_sql(&self) -> &str {
        match self {
            JoinType::Inner => "INNER JOIN",
            JoinType::Left => "LEFT JOIN",
            JoinType::LeftLateral => "LEFT JOIN LATERAL",
            JoinType::Right => "RIGHT JOIN",
            JoinType::FullOuter => "FULL OUTER JOIN",
        }
    }
}

impl Join {
    /// Creates a new LEFT JOIN.
    ///
    /// # Arguments
    ///
    /// * `table` - The table to join (without prefix)
    /// * `from_column` - The column in the base table
    /// * `to_column` - The column in the joined table
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("profiles", "user_id", "id");
    /// ```
    pub fn left(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            join_type: JoinType::Left,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            to_table: None,
            columns: None,
            filters: Vec::new(),
            order_by_col: None,
            order_dir: None,
            collation: None,
            limit_val: None,
        }
    }

    /// Creates a correlated LEFT JOIN LATERAL.
    pub fn left_lateral(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            join_type: JoinType::LeftLateral,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            to_table: None,
            columns: None,
            filters: Vec::new(),
            order_by_col: None,
            order_dir: None,
            collation: None,
            limit_val: None,
        }
    }

    /// Creates a new INNER JOIN.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::inner("profiles", "user_id", "id");
    /// ```
    pub fn inner(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            join_type: JoinType::Inner,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            to_table: None,
            columns: None,
            filters: Vec::new(),
            order_by_col: None,
            order_dir: None,
            collation: None,
            limit_val: None,
        }
    }

    /// Creates a new RIGHT JOIN.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::right("profiles", "user_id", "id");
    /// ```
    pub fn right(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            join_type: JoinType::Right,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            to_table: None,
            columns: None,
            filters: Vec::new(),
            order_by_col: None,
            order_dir: None,
            collation: None,
            limit_val: None,
        }
    }

    /// Creates a new FULL OUTER JOIN.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::full_outer("profiles", "user_id", "id");
    /// ```
    pub fn full_outer(
        table: impl Into<String>,
        from_column: impl Into<String>,
        to_column: impl Into<String>,
    ) -> Self {
        Self {
            table: table.into(),
            alias: None,
            join_type: JoinType::FullOuter,
            from_column: from_column.into(),
            from_table: None,
            to_column: to_column.into(),
            to_table: None,
            columns: None,
            filters: Vec::new(),
            order_by_col: None,
            order_dir: None,
            collation: None,
            limit_val: None,
        }
    }

    /// Specifies which columns to select from the joined table.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("profiles", "user_id", "id")
    ///     .select(&["bio", "avatar_url", "location"]);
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

    /// Specifies which table the `from_column` belongs to.
    ///
    /// If not specified, the base table is used.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("users", "extern_id", "id")
    ///     .from_table("items");
    /// ```
    pub fn from_table(mut self, table: impl Into<String>) -> Self {
        self.from_table = Some(table.into());
        self
    }

    /// Specifies which table the `to_column` belongs to.
    ///
    /// If not specified, the joined table (or its alias) is used.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("users", "extern_id", "id")
    ///     .to_table("accounts");
    /// ```
    pub fn to_table(mut self, table: impl Into<String>) -> Self {
        self.to_table = Some(table.into());
        self
    }

    /// Gives the joined table an SQL alias.
    ///
    /// The alias is used for selected columns and the joined side of the ON clause.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("task_associations", "task_id", "task_association_task_id")
    ///     .alias("user_assoc");
    /// ```
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Adds a filter condition to the join.
    ///
    /// This adds an additional condition to the ON clause of the join.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("profiles", "user_id", "id")
    ///     .filter(col("is_public").eq(true));
    /// ```
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Adds multiple filter conditions to the join.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let join = Join::left("profiles", "user_id", "id")
    ///     .filters(vec![
    ///         col("is_public").eq(true),
    ///         col("is_verified").eq(true),
    ///     ]);
    /// ```
    pub fn filters(mut self, filters: Option<Vec<Filter>>) -> Self {
        if let Some(filters) = filters {
            self.filters.extend(filters);
        }
        self
    }

    /// Orders rows inside a lateral join subquery.
    pub fn order_by(mut self, column: impl Into<String>) -> Self {
        self.order_by_col = Some(column.into());
        self
    }

    /// Sets the ordering direction inside a lateral join subquery.
    pub fn order(mut self, order: Order) -> Self {
        self.order_dir = Some(order);
        self
    }

    /// Sets the collation used by a lateral join's ORDER BY clause.
    pub fn collate(mut self, collation: impl Into<String>) -> Self {
        self.collation = Some(collation.into());
        self
    }

    /// Limits rows returned by a lateral join subquery.
    pub fn limit(mut self, limit: u32) -> Self {
        self.limit_val = Some(limit);
        self
    }

    /// The joined table as the rest of the query refers to it: its alias when
    /// it has one, prefixed.
    pub(crate) fn table_ref(&self, prefix: &str) -> String {
        let table = self.alias.as_deref().unwrap_or(&self.table);
        if table.starts_with(&format!("{prefix}_")) {
            table.to_string()
        } else {
            format!("{prefix}_{table}")
        }
    }

    /// Builds the SQL column selection for this join.
    ///
    /// Returns the column list part (e.g., "table.col1, table.col2")
    pub(crate) fn build_column_sql(&self, prefix: &str) -> String {
        let column_table = self.table_ref(prefix);

        if let Some(ref cols) = self.columns {
            cols.iter()
                .map(|col| format!("{}.{}", column_table, col))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            String::new()
        }
    }

    /// Builds the `FROM` item and `WHERE` condition for joining this table into an
    /// `UPDATE ... FROM` query. The join type is ignored; it always behaves as an inner join.
    pub(crate) fn build_update_from_sql(
        &self,
        base_table: &str,
        prefix: &str,
        param_index: &mut i32,
    ) -> Result<(String, String), LateriteError> {
        let (join_table, _, from_table, to_table) = self.resolve_tables(base_table, prefix);

        let mut condition = format!(
            "{}.{} = {}.{}",
            from_table, self.from_column, to_table, self.to_column
        );

        for filter in &self.filters {
            condition.push_str(" AND ");
            condition.push_str(&filter.build_sql(param_index, prefix)?);
        }

        Ok((join_table, condition))
    }

    fn resolve_tables(&self, base_table: &str, prefix: &str) -> (String, String, String, String) {
        let table_name = if self.table.starts_with(&format!("{prefix}_")) {
            self.table.clone()
        } else {
            format!("{prefix}_{}", self.table)
        };
        let join_table = if let Some(ref alias) = self.alias {
            let alias = if alias.starts_with(&format!("{prefix}_")) {
                alias.clone()
            } else {
                format!("{prefix}_{alias}")
            };
            format!("{table_name} AS {alias}")
        } else {
            table_name.clone()
        };
        let joined_table_ref = if let Some(ref alias) = self.alias {
            if alias.starts_with(&format!("{prefix}_")) {
                alias.clone()
            } else {
                format!("{prefix}_{alias}")
            }
        } else {
            table_name.clone()
        };

        let from_table = if let Some(ref t) = self.from_table {
            if t.starts_with(&format!("{prefix}_")) {
                t.clone()
            } else {
                format!("{prefix}_{t}")
            }
        } else {
            base_table.to_string()
        };

        let to_table = if let Some(ref t) = self.to_table {
            if t.starts_with(&format!("{prefix}_")) {
                t.clone()
            } else {
                format!("{prefix}_{t}")
            }
        } else {
            joined_table_ref.clone()
        };

        (join_table, joined_table_ref, from_table, to_table)
    }

    /// Builds the SQL JOIN clause for this join.
    ///
    /// Returns the JOIN clause (e.g., "LEFT JOIN table ON base.col = table.col").
    pub(crate) fn build_join_sql(
        &self,
        base_table: &str,
        prefix: &str,
        param_index: &mut i32,
    ) -> Result<String, LateriteError> {
        let (join_table, joined_table_ref, from_table, to_table) =
            self.resolve_tables(base_table, prefix);

        if self.join_type == JoinType::LeftLateral {
            let mut sql = format!(
                "LEFT JOIN LATERAL (SELECT {joined_table_ref}.* FROM {join_table} WHERE {to_table}.{} = {from_table}.{}",
                self.to_column, self.from_column
            );

            for filter in &self.filters {
                sql.push_str(" AND ");
                sql.push_str(&filter.build_sql(param_index, prefix)?);
            }

            if let Some(ref order_col) = self.order_by_col {
                let collation_sql = self
                    .collation
                    .as_ref()
                    .map(|collation| format!(" COLLATE \"{collation}\""))
                    .unwrap_or_default();
                let order_dir = match self.order_dir.unwrap_or(Order::Asc) {
                    Order::Asc => "ASC",
                    Order::Desc => "DESC",
                };
                sql.push_str(&format!(
                    " ORDER BY {joined_table_ref}.{order_col}{collation_sql} {order_dir}"
                ));
            }

            if let Some(limit) = self.limit_val {
                sql.push_str(&format!(" LIMIT {limit}"));
            }

            sql.push_str(&format!(") AS {joined_table_ref} ON true"));
            return Ok(sql);
        }

        let mut sql = format!(
            "{} {} ON {}.{} = {}.{}",
            self.join_type.as_sql(),
            join_table,
            from_table,
            self.from_column,
            to_table,
            self.to_column
        );

        // Add any additional filter conditions to the ON clause
        for filter in &self.filters {
            sql.push_str(" AND ");
            sql.push_str(&filter.build_sql(param_index, prefix)?);
        }

        Ok(sql)
    }
}

#[cfg(test)]
mod tests {
    use crate::database::query::filter::col;

    use super::*;

    #[test]
    fn test_left_join() {
        let join = Join::left("profiles", "user_id", "id");
        assert_eq!(join.table, "profiles");
        assert_eq!(join.join_type, JoinType::Left);
        assert_eq!(join.from_column, "user_id");
        assert_eq!(join.to_column, "id");
    }

    #[test]
    fn test_inner_join() {
        let join = Join::inner("profiles", "user_id", "id");
        assert_eq!(join.join_type, JoinType::Inner);
    }

    #[test]
    fn test_join_with_columns() {
        let join = Join::left("profiles", "user_id", "id").columns(["bio", "avatar_url"]);
        assert_eq!(
            join.columns,
            Some(vec!["bio".to_string(), "avatar_url".to_string()])
        );
    }

    #[test]
    fn test_join_type_sql() {
        assert_eq!(JoinType::Left.as_sql(), "LEFT JOIN");
        assert_eq!(JoinType::LeftLateral.as_sql(), "LEFT JOIN LATERAL");
        assert_eq!(JoinType::Inner.as_sql(), "INNER JOIN");
        assert_eq!(JoinType::Right.as_sql(), "RIGHT JOIN");
        assert_eq!(JoinType::FullOuter.as_sql(), "FULL OUTER JOIN");
    }

    #[test]
    fn test_join_with_from_table() {
        let join = Join::left("users", "extern_id", "id").from_table("items");
        assert_eq!(join.from_table, Some("items".to_string()));
    }

    #[test]
    fn test_join_with_to_table() {
        let join = Join::left("users", "extern_id", "id").to_table("accounts");
        assert_eq!(join.to_table, Some("accounts".to_string()));
    }

    #[test]
    fn test_join_with_alias() {
        let join = Join::left("task_associations", "task_id", "task_association_task_id")
            .alias("user_assoc");
        assert_eq!(join.alias, Some("user_assoc".to_string()));
    }

    #[test]
    fn test_build_join_sql_with_from_table() {
        let join = Join::left("users", "extern_id", "id").from_table("items");
        let mut param_index = 1;
        let sql = join
            .build_join_sql("app_base", "app", &mut param_index)
            .unwrap();
        assert_eq!(
            sql,
            "LEFT JOIN app_users ON app_items.extern_id = app_users.id"
        );
    }

    #[test]
    fn test_build_join_sql_with_to_table() {
        let join = Join::left("users", "extern_id", "id").to_table("accounts");
        let mut param_index = 1;
        let sql = join
            .build_join_sql("app_base", "app", &mut param_index)
            .unwrap();
        assert_eq!(
            sql,
            "LEFT JOIN app_users ON app_base.extern_id = app_accounts.id"
        );
    }

    #[test]
    fn test_build_join_sql_default_tables() {
        let join = Join::left("users", "user_id", "id");
        let mut param_index = 1;
        let sql = join
            .build_join_sql("app_base", "app", &mut param_index)
            .unwrap();
        assert_eq!(
            sql,
            "LEFT JOIN app_users ON app_base.user_id = app_users.id"
        );
    }

    #[test]
    fn test_build_join_sql_with_alias() {
        let join = Join::left("task_associations", "task_id", "task_association_task_id")
            .alias("user_assoc")
            .filter(col("task_association_type").table("user_assoc").eq("user"));
        let mut param_index = 1;
        let sql = join
            .build_join_sql("lt_tasks", "lt", &mut param_index)
            .unwrap();
        assert_eq!(
            sql,
            "LEFT JOIN lt_task_associations AS lt_user_assoc ON lt_tasks.task_id = lt_user_assoc.task_association_task_id AND lt_user_assoc.task_association_type = $1"
        );
    }

    #[test]
    fn test_build_left_lateral_join_sql() {
        let join = Join::left_lateral(
            "task_associations",
            "task_id",
            "task_association_task_id",
        )
        .alias("extra_assoc")
        .filter(
            col("task_association_type")
                .table("extra_assoc")
                .eq("extra"),
        )
        .filter(
            col("task_association_associated_id")
                .table("extra_assoc")
                .eq("47c8f63f-c193-4c32-8a8c-f182b49dce17"),
        )
        .order_by("task_association_order_key")
        .collate("C")
        .limit(1);
        let mut param_index = 5;
        let sql = join
            .build_join_sql("lt_t", "lt", &mut param_index)
            .unwrap();

        assert_eq!(
            sql,
            "LEFT JOIN LATERAL (SELECT lt_extra_assoc.* FROM lt_task_associations AS lt_extra_assoc WHERE lt_extra_assoc.task_association_task_id = lt_t.task_id AND lt_extra_assoc.task_association_type = $5 AND lt_extra_assoc.task_association_associated_id = $6::uuid ORDER BY lt_extra_assoc.task_association_order_key COLLATE \"C\" ASC LIMIT 1) AS lt_extra_assoc ON true"
        );
        assert_eq!(param_index, 7);
    }

    #[test]
    fn test_build_column_sql_without_columns() {
        let join = Join::left("profiles", "user_id", "id");
        assert_eq!(join.build_column_sql("lt"), "");
    }

    #[test]
    fn test_build_column_sql_with_alias() {
        let join = Join::left("task_associations", "task_id", "task_association_task_id")
            .alias("user_assoc")
            .columns(["task_association_type"]);
        assert_eq!(
            join.build_column_sql("lt"),
            "lt_user_assoc.task_association_type"
        );
    }
}
