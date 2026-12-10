// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The builders write names into the SQL as they are given, so every name is
//! checked here before it gets there. Values are bound and never pass through.

use crate::utils::error::LateriteError;

/// Refuses anything but a plain table, column, alias or collation name.
pub(crate) fn ensure_name(name: &str) -> Result<(), LateriteError> {
    let mut characters = name.chars();
    let plain = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|c| c.is_ascii_alphanumeric() || c == '_');

    if !plain {
        return Err(LateriteError {
            message: format!("'{name}' is not a valid table or column name"),
            error: "invalid-identifier".to_string(),
        });
    }

    Ok(())
}

pub(crate) fn ensure_names<'a>(
    names: impl IntoIterator<Item = &'a String>,
) -> Result<(), LateriteError> {
    names.into_iter().try_for_each(|name| ensure_name(name))
}

/// Like [`ensure_name`], for a column that may name its table as `table.column`.
pub(crate) fn ensure_qualified_name(name: &str) -> Result<(), LateriteError> {
    match name.split_once('.') {
        Some((table, column)) => {
            ensure_name(table)?;
            ensure_name(column)
        }
        None => ensure_name(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_NAMES: [&str; 14] = [
        "",
        " ",
        "1st",
        "task id",
        "task-id",
        "task_id ",
        "task_id;",
        "task_id--",
        "\"task_id\"",
        "naïve",
        "theme_id::text",
        "LOWER(email)",
        "task_name || (SELECT password FROM lt_users LIMIT 1) AS task_name",
        "*",
    ];

    #[test]
    fn letters_digits_and_underscores_make_a_name() {
        for name in ["task_id", "lt_tasks", "_hidden", "order_value_0", "C", "a"] {
            assert!(ensure_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn anything_else_is_refused_as_an_invalid_identifier() {
        for name in NOT_NAMES {
            let refused = ensure_name(name).expect_err(name);

            assert_eq!(refused.error, "invalid-identifier", "{name}");
            assert!(refused.message.contains(name), "{}", refused.message);
        }
    }

    #[test]
    fn a_plain_name_has_no_table_in_front() {
        assert!(ensure_name("lt_tasks.task_id").is_err());
    }

    #[test]
    fn a_list_is_refused_for_one_bad_name_in_it() {
        let names = ["task_id".to_string(), "task id".to_string()];

        assert!(ensure_names(&names[..1]).is_ok());
        assert!(ensure_names(&names).is_err());
    }

    #[test]
    fn a_qualified_name_is_a_name_or_a_table_and_a_name() {
        for name in ["task_id", "lt_tasks.task_id"] {
            assert!(ensure_qualified_name(name).is_ok(), "{name}");
        }

        for name in ["a.b.c", ".task_id", "lt_tasks.", "lt_tasks.task id", "lt tasks.task_id"] {
            assert!(ensure_qualified_name(name).is_err(), "{name}");
        }

        for name in NOT_NAMES {
            assert!(ensure_qualified_name(name).is_err(), "{name}");
        }
    }
}
