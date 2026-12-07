// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{database::query_v1::QueryFilterCondition, utils::option::ToOptional};

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct QueryTableJoinColumn {
    pub from: String,
    pub to: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "lowercase")]
pub enum QueryTableJoinMethod {
    Inner,
    Left,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct QueryTableJoin {
    pub table: String,
    pub method: Option<QueryTableJoinMethod>,
    pub join_column: QueryTableJoinColumn,
    pub columns: Option<Vec<String>>,
    pub conditions: Option<Vec<QueryFilterCondition>>,
}

impl QueryTableJoin {
    pub fn new<S: Into<String>>(table: S, from_column: S, to_column: S) -> Self {
        Self {
            table: table.into(),
            method: Some(QueryTableJoinMethod::Left),
            join_column: QueryTableJoinColumn {
                from: from_column.into(),
                to: to_column.into(),
            },
            columns: None,
            conditions: None,
        }
    }

    pub fn column<S: Into<String>>(mut self, column: S) -> Self {
        self.columns
            .get_or_insert_with(Vec::new)
            .push(column.into());
        self
    }

    pub fn method(mut self, method: QueryTableJoinMethod) -> Self {
        self.method = Some(method);
        self
    }

    pub fn columns<S, C>(mut self, columns: C) -> Self
    where
        S: Into<String>,
        C: ToOptional<Vec<S>>,
    {
        self.columns = columns
            .into_option()
            .map(|cols| cols.into_iter().map(Into::into).collect());
        self
    }

    pub fn condition(mut self, condition: QueryFilterCondition) -> Self {
        self.conditions.get_or_insert_with(Vec::new).push(condition);
        self
    }
}
