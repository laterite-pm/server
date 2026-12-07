// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::themes::get_theme,
    utils::error::LateriteError,
    AppState,
};

/// A setting's key and the type of its value. The JSON shape follows from
/// `Value`'s serde impl, so parsing doubles as shape validation.
pub trait Setting {
    const KEY: &'static str;
    /// Required settings reject null, so they can never be unset once seeded.
    const REQUIRED: bool = false;
    type Value: Serialize + DeserializeOwned + Send + Sync;

    /// Checks what the type alone can't express, such as a referenced row existing.
    fn validate(
        _state: &AppState,
        _value: &Self::Value,
    ) -> impl Future<Output = Result<(), LateriteError>> + Send {
        async { Ok(()) }
    }

    /// Parses a raw JSON value into `Value` and runs `validate`. Null means "unset"
    /// and passes unless the setting is required.
    fn validate_json(
        state: &AppState,
        value: &Value,
    ) -> impl Future<Output = Result<(), LateriteError>> + Send {
        async move {
            if value.is_null() {
                if Self::REQUIRED {
                    return Err(LateriteError {
                        message: format!("Setting '{}' cannot be unset", Self::KEY),
                        error: "invalid-setting-value".to_string(),
                    });
                }

                return Ok(());
            }

            let parsed: Self::Value = serde_json::from_value(value.clone()).map_err(|e| LateriteError {
                message: format!("Invalid value for setting '{}': {}", Self::KEY, e),
                error: "invalid-setting-value".to_string(),
            })?;
            Self::validate(state, &parsed).await
        }
    }
}

/// Project-type role granted to a user, scoped to the project, when they create one.
pub struct ProjectCreatorRole;

impl Setting for ProjectCreatorRole {
    const KEY: &'static str = "project-creator-role";
    const REQUIRED: bool = true;
    type Value = Uuid;

    async fn validate(state: &AppState, role_id: &Uuid) -> Result<(), LateriteError> {
        // A role tied to one specific project can't be the default for every new one.
        let is_project_role = Select::new("roles", state)
            .filter(col("role_id").eq(*role_id))
            .filter(col("role_association_type").eq("project"))
            .filter(col("role_associated_id").is_null())
            .exists()
            .await?;

        if !is_project_role {
            return Err(LateriteError {
                message: format!(
                    "Invalid value for setting '{}': role does not exist or is not a project role without a specific project",
                    Self::KEY
                ),
                error: "invalid-setting-value".to_string(),
            });
        }

        Ok(())
    }
}

pub struct OrganisationName;

impl Setting for OrganisationName {
    const KEY: &'static str = "organisation-name";
    type Value = String;
}

/// File id of the organisation logo. Set through the organisation endpoint, which
/// creates the image and deletes the file it replaces.
pub struct OrganisationLogo;

impl Setting for OrganisationLogo {
    const KEY: &'static str = "organisation-logo";
    type Value = Uuid;
}

/// File id of the logo variant for dark themes. Set like [`OrganisationLogo`].
pub struct OrganisationLogoDark;

impl Setting for OrganisationLogoDark {
    const KEY: &'static str = "organisation-logo-dark";
    type Value = Uuid;
}

/// File id of the organisation favicon. Set like [`OrganisationLogo`].
pub struct OrganisationFavicon;

impl Setting for OrganisationFavicon {
    const KEY: &'static str = "organisation-favicon";
    type Value = Uuid;
}

/// Id of the theme stored as the `theme` setting of every newly created user.
pub struct OrganisationDefaultTheme;

impl Setting for OrganisationDefaultTheme {
    const KEY: &'static str = "organisation-default-theme";
    type Value = String;

    async fn validate(state: &AppState, theme_id: &String) -> Result<(), LateriteError> {
        match get_theme(state, theme_id).await {
            Ok(_) => Ok(()),
            Err(e) if matches!(e.error.as_str(), "core-theme-not-found" | "custom-theme-not-found") => {
                Err(LateriteError {
                    message: format!("Invalid value for setting '{}': theme does not exist", Self::KEY),
                    error: "invalid-setting-value".to_string(),
                })
            }
            Err(e) => Err(e),
        }
    }
}

/// File ids of the photos the auth pages pick from. Set through the organisation
/// endpoint, which creates the images and deletes the files of removed ones.
pub struct OrganisationAuthPhotos;

impl Setting for OrganisationAuthPhotos {
    const KEY: &'static str = "organisation-auth-photos";
    type Value = Vec<Uuid>;
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskListDisplayStyleValue {
    Sheet,
    Boxed,
    Open,
}

/// User setting: how the user's task lists are drawn.
pub struct TaskListDisplayStyle;

impl Setting for TaskListDisplayStyle {
    const KEY: &'static str = "task-list-display-style";
    type Value = TaskListDisplayStyleValue;
}

/// User setting: whether task lists hide the description line of their tasks.
pub struct TaskListCompact;

impl Setting for TaskListCompact {
    const KEY: &'static str = "task-list-compact";
    type Value = bool;
}

/// User setting: whether task lists show a checkbox to close each task.
pub struct TaskListShowCheckboxes;

impl Setting for TaskListShowCheckboxes {
    const KEY: &'static str = "task-list-show-checkboxes";
    type Value = bool;
}

/// User setting: id of the theme the user picked.
pub struct Theme;

impl Setting for Theme {
    const KEY: &'static str = "theme";
    type Value = String;
}

/// User setting: name of the variant of the theme the user picked.
pub struct ThemeVariant;

impl Setting for ThemeVariant {
    const KEY: &'static str = "theme-variant";
    type Value = String;
}

/// User setting: whether the sidebar and topbar always use the dark variant.
/// Unset follows the default of the theme.
pub struct ThemeDarkChrome;

impl Setting for ThemeDarkChrome {
    const KEY: &'static str = "theme-dark-chrome";
    type Value = bool;
}
