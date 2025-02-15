// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::database::query::{Filter, FilterGroup, Join, Order};

#[derive(serde::Deserialize)]
pub struct QueryBody {
    pub columns: Vec<String>,
    pub alias: Option<String>,
    pub joins: Option<Vec<Join>>,
    pub filters: Option<Vec<Filter>>,
    pub filter_groups: Option<Vec<FilterGroup>>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    /// The columns the results are ordered by, in the order they are given.
    /// The ones after the first only break its ties.
    #[serde(default)]
    pub order_by: Vec<String>,
    pub order_by_table: Option<String>,
    pub order: Option<Order>,
    pub collation: Option<String>,
}

#[derive(serde::Deserialize)]
pub struct QueryBodySingle {
    pub columns: Vec<String>,
    pub joins: Option<Vec<Join>>,
}
