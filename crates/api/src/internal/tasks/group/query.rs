// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::{de::value::StrDeserializer, Deserialize};
use serde_json::Value;
use uuid::Uuid;

use laterite_core::{
    database::{
        query::{col, Join, Order, OrderBy, Select},
        query_v1::JsonRow,
    },
    entities::{fields::FieldType, tasks::get_task_field_values},
    utils::error::LateriteError,
    AppState,
};

use super::{TaskAssociationType, NO_GROUP};

const DEFAULT_GROUP_LIMIT: u32 = 50;
const DEFAULT_TASK_LIMIT: u32 = 10;

/// Pages both the groups (`limit`, `offset`, `order`) and the tasks within
/// each of them (the `task_` fields).
#[derive(Deserialize)]
pub(super) struct GroupsQuery {
    search: Option<String>,
    limit: Option<u32>,
    pub(super) offset: Option<u32>,
    pub(super) order: Option<Order>,
    task_limit: Option<u32>,
    task_offset: Option<u32>,
    task_order_by: Option<TaskOrderings>,
    task_order: Option<Order>,
    task_filter: Option<TaskFilters>,
}

impl GroupsQuery {
    pub(super) fn search_pattern(&self) -> String {
        format!("%{}%", self.search.as_deref().unwrap_or_default())
    }

    pub(super) fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_GROUP_LIMIT)
    }

    pub(super) fn task_limit(&self) -> u32 {
        self.task_limit.unwrap_or(DEFAULT_TASK_LIMIT)
    }

    /// One group's page of `tasks` under the query's `task_` paging and
    /// `task_filter`.
    pub(super) async fn task_page(
        &self,
        state: &AppState,
        tasks: Select<'_>,
        association_type: &TaskAssociationType,
    ) -> Result<Vec<JsonRow>, LateriteError> {
        let tasks = match &self.task_filter {
            Some(filters) => filters.apply(state, tasks, association_type).await?,
            None => tasks,
        };

        let mut tasks = self
            .task_order_by
            .clone()
            .unwrap_or_default()
            .apply(state, tasks, self.task_order)
            .await?
            .limit(self.task_limit())
            .offset(self.task_offset)
            .fetch_all::<JsonRow>()
            .await?;

        attach_field_values(state, &mut tasks).await?;

        Ok(tasks)
    }
}

/// Pages a single group's tasks.
#[derive(Deserialize)]
pub(super) struct TasksQuery {
    search: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    order_by: Option<TaskOrderings>,
    order: Option<Order>,
    filter: Option<TaskFilters>,
}

impl TasksQuery {
    pub(super) fn search_pattern(&self) -> String {
        format!("%{}%", self.search.as_deref().unwrap_or_default())
    }

    pub(super) fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_TASK_LIMIT)
    }

    pub(super) async fn page(
        &self,
        state: &AppState,
        tasks: Select<'_>,
        association_type: &TaskAssociationType,
    ) -> Result<Vec<JsonRow>, LateriteError> {
        let tasks = match &self.filter {
            Some(filters) => filters.apply(state, tasks, association_type).await?,
            None => tasks,
        };

        let mut tasks = self
            .order_by
            .clone()
            .unwrap_or_default()
            .apply(state, tasks, self.order)
            .await?
            .limit(self.limit())
            .offset(self.offset)
            .fetch_all::<JsonRow>()
            .await?;

        attach_field_values(state, &mut tasks).await?;

        Ok(tasks)
    }
}

/// Sets `fields` on every task to its custom field values, keyed by field id.
/// The values hang on the association in `task_association_id`, so a task read
/// through its assignee association has none.
pub(crate) async fn attach_field_values(
    state: &AppState,
    tasks: &mut [JsonRow],
) -> Result<(), LateriteError> {
    let association_ids: Vec<i32> = tasks
        .iter()
        .filter_map(|task| task.0["task_association_id"].as_i64())
        .map(|id| id as i32)
        .collect();

    let mut values = get_task_field_values(state, &association_ids).await?;

    for task in tasks {
        let fields = task.0["task_association_id"]
            .as_i64()
            .and_then(|id| values.remove(&(id as i32)))
            .unwrap_or_default();

        task.0["fields"] = Value::Object(fields);
    }

    Ok(())
}

/// Ordering is picked by name so no caller-supplied column reaches the SQL.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum TaskOrderBy {
    OrderKey,
    Name,
    DueStart,
    DueEnd,
    Status,
    Assignee,
}

impl TaskOrderBy {
    fn order_by(&self, order: Order) -> OrderBy {
        let (table, column, collation) = match self {
            TaskOrderBy::OrderKey => {
                ("task_associations", "task_association_order_key", Some("C"))
            }
            TaskOrderBy::Name => ("tasks", "task_name", None),
            TaskOrderBy::DueStart => ("tasks", "task_due_start", None),
            TaskOrderBy::DueEnd => ("tasks", "task_due_end", None),
            TaskOrderBy::Status => ("status", "status_name", None),
            TaskOrderBy::Assignee => ("users", "first_name", None),
        };

        OrderBy {
            column: column.to_string(),
            table: Some(table.to_string()),
            order,
            collation: collation.map(str::to_string),
        }
    }
}

#[derive(Clone, Copy)]
enum TaskOrderColumn {
    Column(TaskOrderBy),
    /// The value the tasks hold for a custom field.
    Field(Uuid),
}

#[derive(Clone, Copy)]
struct TaskOrdering {
    by: TaskOrderColumn,
    order: Option<Order>,
}

/// Deserialized from a comma-separated list of [`TaskOrderBy`] names or
/// `field.<field id>` entries, each optionally followed by `:asc` or `:desc`
/// (e.g. `due_start:desc,name`).
#[derive(Clone)]
struct TaskOrderings(Vec<TaskOrdering>);

impl Default for TaskOrderings {
    fn default() -> Self {
        TaskOrderings(vec![TaskOrdering {
            by: TaskOrderColumn::Column(TaskOrderBy::OrderKey),
            order: None,
        }])
    }
}

impl<'de> Deserialize<'de> for TaskOrderings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        raw.split(',')
            .map(|entry| {
                let (by, order) = match entry.split_once(':') {
                    Some((by, order)) => (by, Some(order)),
                    None => (entry, None),
                };

                let by = match by.strip_prefix("field.") {
                    Some(field_id) => TaskOrderColumn::Field(
                        Uuid::parse_str(field_id).map_err(serde::de::Error::custom)?,
                    ),
                    None => {
                        TaskOrderColumn::Column(TaskOrderBy::deserialize(StrDeserializer::new(by))?)
                    }
                };

                Ok(TaskOrdering {
                    by,
                    order: order
                        .map(|order| Order::deserialize(StrDeserializer::new(order)))
                        .transpose()?,
                })
            })
            .collect::<Result<Vec<_>, D::Error>>()
            .map(TaskOrderings)
    }
}

impl TaskOrderings {
    /// None of the columns tasks are ordered by hold a value unique to a task,
    /// and pages of tied rows aren't stable, so the association id closes the
    /// list as a tie-break.
    ///
    /// A field is ordered on the column its type stores its value in, a select
    /// field on its options in the order the field's config asks for. An entry
    /// for a field that no longer exists, or a tags field, is left out: a task
    /// holds any number of tags, which gives no single value to order on.
    async fn apply<'a>(
        &self,
        state: &AppState,
        mut select: Select<'a>,
        default_order: Option<Order>,
    ) -> Result<Select<'a>, LateriteError> {
        let default_order = default_order.unwrap_or(Order::Asc);

        let field_ids: Vec<Uuid> = self
            .0
            .iter()
            .filter_map(|ordering| match ordering.by {
                TaskOrderColumn::Field(field_id) => Some(field_id),
                TaskOrderColumn::Column(_) => None,
            })
            .collect();

        let fields = if field_ids.is_empty() {
            Vec::new()
        } else {
            Select::new("fields", state)
                .columns(["field_id", "field_type", "field_config"])
                .filter(col("field_id").in_values(&field_ids))
                .limit(field_ids.len() as u32)
                .fetch_all::<(Uuid, String, Option<Value>)>()
                .await?
        };

        let mut order_bys: Vec<OrderBy> = Vec::new();

        for (i, ordering) in self.0.iter().enumerate() {
            let order = ordering.order.unwrap_or(default_order);

            let field_id = match ordering.by {
                TaskOrderColumn::Column(by) => {
                    order_bys.push(by.order_by(order));

                    // Assignees sharing a first name are told apart by their last name.
                    if matches!(by, TaskOrderBy::Assignee) {
                        order_bys.push(OrderBy {
                            column: "last_name".to_string(),
                            table: Some("users".to_string()),
                            order,
                            collation: None,
                        });
                    }

                    continue;
                }
                TaskOrderColumn::Field(field_id) => field_id,
            };

            let Some((_, field_type, field_config)) =
                fields.iter().find(|(id, _, _)| *id == field_id)
            else {
                continue;
            };

            let value = format!("order_value_{i}");
            let option = format!("order_option_{i}");

            let (table, column, collation) = match FieldType::try_from(field_type.clone()) {
                Ok(FieldType::Text | FieldType::Url) => (&value, "field_value_text", None),
                Ok(FieldType::Number) => (&value, "field_value_number", None),
                Ok(FieldType::Date) => (&value, "field_value_date", None),
                Ok(FieldType::Checkbox) => (&value, "field_value_boolean", None),
                Ok(FieldType::Select) => {
                    let alphabetical = field_config
                        .as_ref()
                        .is_some_and(|config| config["option_order"] == "alphabetical");

                    if alphabetical {
                        (&option, "option_name", None)
                    } else {
                        (&option, "option_order_key", Some("C"))
                    }
                }
                Ok(FieldType::Tags) | Err(_) => continue,
            };

            select = select
                .join(Some(
                    Join::left(
                        "field_values",
                        "task_association_id",
                        "field_value_task_association_id",
                    )
                    .alias(&value)
                    .columns(Vec::<&str>::new())
                    .filter(col("field_value_field_id").table(&value).eq(field_id)),
                ))
                .join(Some(
                    Join::left("field_options", "field_value_option_id", "option_id")
                        .from_table(&value)
                        .alias(&option)
                        .columns(Vec::<&str>::new()),
                ));

            order_bys.push(OrderBy {
                column: column.to_string(),
                table: Some(table.clone()),
                order,
                collation: collation.map(str::to_string),
            });
        }

        order_bys.push(OrderBy {
            column: "task_association_id".to_string(),
            table: Some("task_associations".to_string()),
            order: default_order,
            collation: None,
        });

        Ok(select.order_bys(order_bys))
    }
}

type DateRange = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

#[derive(Clone)]
enum TaskFilter {
    Status(Option<Uuid>),
    Assignee(Option<Uuid>),
    Closed(bool),
    DueStart(DateRange),
    DueEnd(DateRange),
    /// The value is kept as given. How it reads depends on the type of the
    /// field.
    Field(Uuid, String),
}

/// Deserialized from a comma-separated list of `name:value` entries, combined
/// with AND (e.g. `status:none,closed:false,due_start:..2026-09-01T00:00:00Z`).
///
/// A custom field is filtered on with `field.<field id>:value`. The value
/// depends on the type of the field:
/// - text and url: the text to contain, which can't hold a comma
/// - number: a `from..to` range, either side optional, both inclusive
/// - date: a `from..to` range like the one of `due_start`
/// - checkbox: `true` or `false`
/// - select and tags: option ids and/or `none`, joined by `|`. A task matches
///   when it holds any of them.
#[derive(Clone)]
struct TaskFilters(Vec<TaskFilter>);

impl<'de> Deserialize<'de> for TaskFilters {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        raw.split(',')
            .map(|entry| {
                let (name, value) = entry
                    .split_once(':')
                    .ok_or_else(|| format!("'{entry}' is not a name:value filter"))?;

                if let Some(field_id) = name.strip_prefix("field.") {
                    return Uuid::parse_str(field_id)
                        .map(|field_id| TaskFilter::Field(field_id, value.to_string()))
                        .map_err(|_| format!("'{field_id}' is not a field id"));
                }

                match name {
                    "status" => id_or_none(value).map(TaskFilter::Status),
                    "assignee" => id_or_none(value).map(TaskFilter::Assignee),
                    "closed" => value
                        .parse()
                        .map(TaskFilter::Closed)
                        .map_err(|_| format!("'{value}' is not true or false")),
                    "due_start" => date_range(value).map(TaskFilter::DueStart),
                    "due_end" => date_range(value).map(TaskFilter::DueEnd),
                    _ => Err(format!("'{name}' is not a task filter")),
                }
            })
            .collect::<Result<Vec<_>, String>>()
            .map(TaskFilters)
            .map_err(serde::de::Error::custom)
    }
}

fn id_or_none(value: &str) -> Result<Option<Uuid>, String> {
    if value == NO_GROUP {
        return Ok(None);
    }

    Uuid::parse_str(value)
        .map(Some)
        .map_err(|_| format!("'{value}' is not an id, nor '{NO_GROUP}'"))
}

/// A `from..to` range, either side optional. `from` is inclusive, `to` is not.
fn date_range(value: &str) -> Result<DateRange, String> {
    let (from, to) = value
        .split_once("..")
        .ok_or_else(|| format!("'{value}' is not a from..to range"))?;
    let parse = |bound: &str| {
        if bound.is_empty() {
            return Ok(None);
        }

        bound
            .parse::<DateTime<Utc>>()
            .map(Some)
            .map_err(|_| format!("'{bound}' is not an RFC 3339 timestamp"))
    };

    Ok((parse(from)?, parse(to)?))
}

impl TaskFilters {
    /// An entry for a field that no longer exists, or with a value that
    /// doesn't fit the type of the field, is left out.
    async fn apply<'a>(
        &self,
        state: &AppState,
        mut select: Select<'a>,
        association_type: &TaskAssociationType,
    ) -> Result<Select<'a>, LateriteError> {
        let source = association_type.association_source();
        let prefix = &state.config.database.table_prefix;

        let field_ids: Vec<Uuid> = self
            .0
            .iter()
            .filter_map(|filter| match filter {
                TaskFilter::Field(field_id, _) => Some(*field_id),
                _ => None,
            })
            .collect();

        let fields = if field_ids.is_empty() {
            Vec::new()
        } else {
            Select::new("fields", state)
                .columns(["field_id", "field_type", "field_config"])
                .filter(col("field_id").in_values(&field_ids))
                .limit(field_ids.len() as u32)
                .fetch_all::<(Uuid, String, Option<Value>)>()
                .await?
        };

        for (i, filter) in self.0.iter().enumerate() {
            select = match filter {
                TaskFilter::Status(id) => {
                    let status = col("task_association_status").table(source);
                    match id {
                        Some(id) => select.filter(status.eq(*id)),
                        None => select.filter(status.is_null()),
                    }
                }
                TaskFilter::Assignee(id) => {
                    let assignee = col("task_association_associated_id").table("user_assoc");
                    match id {
                        Some(id) => select.filter(assignee.eq(*id)),
                        None => select.filter(assignee.is_null()),
                    }
                }
                TaskFilter::Closed(closed) => {
                    let task_closed = col("task_closed").table("tasks");
                    select.filter(if *closed {
                        task_closed.is_not_null()
                    } else {
                        task_closed.is_null()
                    })
                }
                TaskFilter::DueStart(range) => due_bounds(select, "task_due_start", *range),
                TaskFilter::DueEnd(range) => due_bounds(select, "task_due_end", *range),
                TaskFilter::Field(field_id, raw) => {
                    let Some((_, field_type, field_config)) =
                        fields.iter().find(|(id, _, _)| id == field_id)
                    else {
                        continue;
                    };

                    // Only the types holding a single value per task join it.
                    // A task without a value has no row to join.
                    let value = format!("filter_value_{i}");
                    let value_join = Join::left(
                        "field_values",
                        "task_association_id",
                        "field_value_task_association_id",
                    )
                    .alias(&value)
                    .columns(Vec::<&str>::new())
                    .filter(col("field_value_field_id").table(&value).eq(*field_id));

                    match FieldType::try_from(field_type.clone()) {
                        Ok(FieldType::Text | FieldType::Url) => select.join(Some(value_join)).filter(
                            col("field_value_text")
                                .table(&value)
                                .ilike(format!("%{raw}%")),
                        ),
                        Ok(FieldType::Number) => {
                            let Some((from, to)) = raw.split_once("..") else {
                                continue;
                            };

                            let select = select.join(Some(value_join));
                            let select = match from.parse::<f64>() {
                                Ok(from) => select
                                    .filter(col("field_value_number").table(&value).gte(from)),
                                Err(_) => select,
                            };

                            match to.parse::<f64>() {
                                Ok(to) => select
                                    .filter(col("field_value_number").table(&value).lte(to)),
                                Err(_) => select,
                            }
                        }
                        Ok(FieldType::Date) => {
                            let Ok((from, to)) = date_range(raw) else {
                                continue;
                            };

                            // Like a task's due date, a range counts as the day it ends.
                            let date = if field_config
                                .as_ref()
                                .is_some_and(|config| config["range"] == true)
                            {
                                format!(
                                    "COALESCE({prefix}_{value}.field_value_date_end, {prefix}_{value}.field_value_date)"
                                )
                            } else {
                                format!("{prefix}_{value}.field_value_date")
                            };

                            let select = select.join(Some(value_join));
                            let select = match from {
                                Some(from) => select
                                    .filter_expression(format!("{date} >= '{}'", from.to_rfc3339())),
                                None => select,
                            };

                            match to {
                                Some(to) => select
                                    .filter_expression(format!("{date} < '{}'", to.to_rfc3339())),
                                None => select,
                            }
                        }
                        Ok(FieldType::Checkbox) => {
                            let Ok(checked) = raw.parse::<bool>() else {
                                continue;
                            };

                            // Unchecked is stored as no row
                            let boolean = col("field_value_boolean").table(&value);
                            select.join(Some(value_join)).filter(if checked {
                                boolean.eq(true)
                            } else {
                                boolean.is_null()
                            })
                        }
                        Ok(FieldType::Select | FieldType::Tags) => {
                            let Ok(options) = raw
                                .split('|')
                                .map(id_or_none)
                                .collect::<Result<Vec<Option<Uuid>>, String>>()
                            else {
                                continue;
                            };

                            // A join would return a task once for each of the
                            // tags it matches on.
                            let values = format!(
                                "SELECT 1 FROM {prefix}_field_values \
                                 WHERE field_value_task_association_id = {prefix}_task_associations.task_association_id \
                                 AND field_value_field_id = '{field_id}'"
                            );
                            let option_ids: Vec<String> = options
                                .iter()
                                .flatten()
                                .map(|option_id| format!("'{option_id}'"))
                                .collect();
                            let holds_option = format!(
                                "EXISTS ({values} AND field_value_option_id = ANY(ARRAY[{}]::uuid[]))",
                                option_ids.join(", ")
                            );

                            select.filter_expression(if options.contains(&None) {
                                format!("{holds_option} OR NOT EXISTS ({values})")
                            } else {
                                holds_option
                            })
                        }
                        Err(_) => continue,
                    }
                }
            };
        }

        Ok(select)
    }
}

fn due_bounds<'a>(select: Select<'a>, column: &str, (from, to): DateRange) -> Select<'a> {
    let select = match from {
        Some(from) => select.filter(col(column).table("tasks").gte(from)),
        None => select,
    };

    match to {
        Some(to) => select.filter(col(column).table("tasks").lt(to)),
        None => select,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::web;

    const FIELD_ID: &str = "3f2504e0-4f89-41d3-9a0c-0305e82c3301";

    /// Parses like a handler does, with actix's prefix taken off the message.
    fn query(query_string: &str) -> Result<TasksQuery, String> {
        web::Query::<TasksQuery>::from_query(query_string)
            .map(|query| query.into_inner())
            .map_err(|e| {
                let message = e.to_string();

                message
                    .strip_prefix("Query deserialize error: ")
                    .unwrap_or(&message)
                    .to_string()
            })
    }

    /// The number of ordering entries, or the message a client gets back.
    fn ordering_count(order_by: &str) -> Result<usize, String> {
        query(&format!("order_by={order_by}"))
            .map(|query| orderings(&query).len())
    }

    /// The message a client gets back for a filter, or `None` when it parses.
    fn filter_error(filter: &str) -> Option<String> {
        query(&format!("filter={filter}")).err()
    }

    fn orderings(query: &TasksQuery) -> Vec<TaskOrdering> {
        match &query.order_by {
            Some(TaskOrderings(orderings)) => orderings.clone(),
            None => Vec::new(),
        }
    }

    fn filters(query: &TasksQuery) -> Vec<TaskFilter> {
        match &query.filter {
            Some(TaskFilters(filters)) => filters.clone(),
            None => Vec::new(),
        }
    }

    fn moment(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().unwrap()
    }

    #[test]
    fn orders_by_each_named_column_in_either_direction() {
        for column in [
            "order_key",
            "name",
            "due_start",
            "due_end",
            "status",
            "assignee",
        ] {
            for direction in ["", ":asc", ":desc"] {
                assert_eq!(
                    ordering_count(&format!("{column}{direction}")),
                    Ok(1),
                    "{column}{direction}"
                );
            }
        }
    }

    #[test]
    fn orders_by_a_field_in_either_direction() {
        for direction in ["", ":asc", ":desc"] {
            assert_eq!(
                ordering_count(&format!("field.{FIELD_ID}{direction}")),
                Ok(1)
            );
        }
    }

    #[test]
    fn keeps_several_ordering_entries_in_their_given_order() {
        let query = query(&format!(
            "order_by=name:desc,field.{FIELD_ID},due_start:asc,assignee,status:desc"
        ))
        .unwrap();

        let fields: Vec<Option<Uuid>> = orderings(&query)
            .iter()
            .map(|ordering| match ordering.by {
                TaskOrderColumn::Column(_) => None,
                TaskOrderColumn::Field(field_id) => Some(field_id),
            })
            .collect();

        assert_eq!(
            fields,
            vec![None, Some(FIELD_ID.parse().unwrap()), None, None, None]
        );
    }

    #[test]
    fn rejects_ordering_it_cannot_parse() {
        let unknown_column = "unknown variant `nam`, expected one of `order_key`, `name`, \
                              `due_start`, `due_end`, `status`, `assignee`";
        let empty_column = "unknown variant ``, expected one of `order_key`, `name`, \
                           `due_start`, `due_end`, `status`, `assignee`";
        let unknown_direction = "unknown variant `up`, expected `asc` or `desc`";

        let cases = [
            ("nam", unknown_column),
            ("", empty_column),
            (",name", empty_column),
            ("name:up", unknown_direction),
            ("name:ASC", "unknown variant `ASC`, expected `asc` or `desc`"),
            ("name:", "unknown variant ``, expected `asc` or `desc`"),
            ("name:asc:desc", "unknown variant `asc:desc`, expected `asc` or `desc`"),
            ("field.no", "invalid character: found `n` at 0"),
        ];

        for (order_by, expected) in cases {
            assert_eq!(ordering_count(order_by), Err(expected.to_string()), "{order_by}");
        }
    }

    #[test]
    fn filters_on_each_named_filter() {
        let field_id: Uuid = FIELD_ID.parse().unwrap();

        assert!(matches!(
            filters(&query(&format!("filter=status:{FIELD_ID}")).unwrap()).as_slice(),
            [TaskFilter::Status(Some(id))] if *id == field_id
        ));
        assert!(matches!(
            filters(&query(&format!("filter=assignee:{FIELD_ID}")).unwrap()).as_slice(),
            [TaskFilter::Assignee(Some(id))] if *id == field_id
        ));
        assert!(matches!(
            filters(&query("filter=closed:true").unwrap()).as_slice(),
            [TaskFilter::Closed(true)]
        ));
        assert!(matches!(
            filters(&query("filter=closed:false").unwrap()).as_slice(),
            [TaskFilter::Closed(false)]
        ));
    }

    #[test]
    fn none_is_a_value_for_status_and_assignee() {
        assert!(matches!(
            filters(&query("filter=status:none").unwrap()).as_slice(),
            [TaskFilter::Status(None)]
        ));
        assert!(matches!(
            filters(&query("filter=assignee:none").unwrap()).as_slice(),
            [TaskFilter::Assignee(None)]
        ));
    }

    #[test]
    fn reads_a_date_range_with_either_side_open() {
        let from = moment("2026-09-01T00:00:00Z");
        let to = moment("2026-10-01T00:00:00Z");

        let cases = [
            (
                "2026-09-01T00:00:00Z..2026-10-01T00:00:00Z",
                (Some(from), Some(to)),
            ),
            ("..2026-10-01T00:00:00Z", (None, Some(to))),
            ("2026-09-01T00:00:00Z..", (Some(from), None)),
            ("..", (None, None)),
        ];

        for (range, (expected_from, expected_to)) in cases {
            assert!(matches!(
                filters(&query(&format!("filter=due_start:{range}")).unwrap()).as_slice(),
                [TaskFilter::DueStart((from, to))] if (*from, *to) == (expected_from, expected_to)
            ), "due_start:{range}");
            assert!(matches!(
                filters(&query(&format!("filter=due_end:{range}")).unwrap()).as_slice(),
                [TaskFilter::DueEnd((from, to))] if (*from, *to) == (expected_from, expected_to)
            ), "due_end:{range}");
        }
    }

    #[test]
    fn keeps_a_field_filter_as_given() {
        let field_id: Uuid = FIELD_ID.parse().unwrap();

        for value in ["3..5", "none", "todo", &format!("none|{FIELD_ID}")] {
            let query = query(&format!("filter=field.{FIELD_ID}:{value}")).unwrap();

            assert!(
                matches!(
                    filters(&query).as_slice(),
                    [TaskFilter::Field(id, raw)] if *id == field_id && raw == value
                ),
                "{value}"
            );
        }
    }

    #[test]
    fn combines_every_kind_of_filter() {
        let query = query(&format!(
            "filter=status:none,closed:false,due_start:..2026-09-01T00:00:00Z,\
             due_end:2026-10-01T00:00:00Z..,assignee:{FIELD_ID},field.{FIELD_ID}:todo"
        ))
        .unwrap();

        assert!(matches!(
            filters(&query).as_slice(),
            [
                TaskFilter::Status(None),
                TaskFilter::Closed(false),
                TaskFilter::DueStart((None, Some(_))),
                TaskFilter::DueEnd((Some(_), None)),
                TaskFilter::Assignee(Some(_)),
                TaskFilter::Field(_, _)
            ]
        ));
    }

    #[test]
    fn rejects_filter_it_cannot_parse() {
        let cases = [
            ("status", "'status' is not a name:value filter"),
            ("stat:abc", "'stat' is not a task filter"),
            ("status:abc", "'abc' is not an id, nor 'none'"),
            ("assignee:None", "'None' is not an id, nor 'none'"),
            ("closed:yes", "'yes' is not true or false"),
            ("closed:TRUE", "'TRUE' is not true or false"),
            ("due_start:2026-09-01", "'2026-09-01' is not a from..to range"),
            (
                "due_start:2026-09-01..2026-10-01",
                "'2026-09-01' is not an RFC 3339 timestamp",
            ),
            ("field.no:x", "'no' is not a field id"),
        ];

        for (filter, expected) in cases {
            assert_eq!(filter_error(filter), Some(expected.to_string()), "{filter}");
        }
    }
}
