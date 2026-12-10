// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::utils::error::LateriteError;

/// A query-parameter value holding a comma-separated list, e.g.
/// `?exclude_ids=<project id>,<project id>`.
///
/// Deserializes transparently from the raw query string, and can be split
/// into a `Vec<String>` with [`CommaSeparated::to_vec`].
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(transparent)]
pub struct CommaSeparated(String);

impl CommaSeparated {
    /// Splits the raw value on commas, trimming whitespace and dropping empty
    /// entries.
    pub fn to_vec(&self) -> Vec<String> {
        self.0
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}

/// Column names from a request: `?columns=first_name,last_name` in a query
/// string, or a list of names in a JSON body.
///
/// They can only be read through [`Columns::checked`], so a route has to say
/// which columns it accepts before a name from a request reaches a query.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(from = "RequestedColumns")]
pub struct Columns(Vec<String>);

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum RequestedColumns {
    List(Vec<String>),
    CommaSeparated(CommaSeparated),
}

impl From<RequestedColumns> for Columns {
    fn from(requested: RequestedColumns) -> Self {
        match requested {
            RequestedColumns::List(names) => Columns(names),
            RequestedColumns::CommaSeparated(names) => Columns(names.to_vec()),
        }
    }
}

impl Columns {
    /// The names, or an `invalid-column` error for the first one not in `allowed`.
    pub fn checked(&self, allowed: &[&str]) -> Result<Vec<String>, LateriteError> {
        if let Some(column) = self.0.iter().find(|column| !allowed.contains(&column.as_str())) {
            return Err(LateriteError {
                message: format!(
                    "Column '{}' is not available, allowed columns are: {}",
                    column,
                    allowed.join(", ")
                ),
                error: "invalid-column".to_string(),
            });
        }

        Ok(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALLOWED: [&str; 3] = ["user_id", "first_name", "last_name"];

    fn columns(requested: serde_json::Value) -> Columns {
        serde_json::from_value(requested).expect("columns")
    }

    #[test]
    fn a_comma_separated_value_and_a_list_name_the_same_columns() {
        let expected = ["first_name", "last_name"];

        for requested in [
            json!("first_name,last_name"),
            json!(" first_name , ,last_name,"),
            json!(["first_name", "last_name"]),
        ] {
            assert_eq!(
                columns(requested.clone()).checked(&ALLOWED).unwrap(),
                expected,
                "{requested}"
            );
        }
    }

    #[test]
    fn a_column_the_route_does_not_allow_is_refused_by_name() {
        for requested in [json!("first_name,password"), json!(["first_name", "password"])] {
            let refused = columns(requested).checked(&ALLOWED).unwrap_err();

            assert_eq!(refused.error, "invalid-column");
            assert_eq!(
                refused.message,
                "Column 'password' is not available, allowed columns are: user_id, first_name, last_name"
            );
        }
    }

    #[test]
    fn text_that_is_not_a_column_name_is_refused_like_any_other_column() {
        for requested in [
            json!("first_name || (SELECT password FROM lt_users LIMIT 1) AS first_name"),
            json!(["first_name AS x FROM lt_users --"]),
            json!("*"),
            json!("First_Name"),
        ] {
            let refused = columns(requested.clone()).checked(&ALLOWED).unwrap_err();

            assert_eq!(refused.error, "invalid-column", "{requested}");
        }
    }

    #[test]
    fn no_columns_is_not_an_error() {
        assert!(Columns::default().checked(&ALLOWED).unwrap().is_empty());
        assert!(columns(json!("")).checked(&ALLOWED).unwrap().is_empty());
        assert!(columns(json!([])).checked(&[]).unwrap().is_empty());
    }

    #[test]
    fn anything_but_text_or_a_list_of_text_is_not_a_set_of_columns() {
        for requested in [json!(1), json!({ "columns": "first_name" }), json!([1, 2])] {
            assert!(serde_json::from_value::<Columns>(requested.clone()).is_err(), "{requested}");
        }
    }
}
