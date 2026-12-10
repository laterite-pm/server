// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use std::str::FromStr;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        database::query::{col, Select},
        entities::themes::{generate_css, generate_preview_css},
    },
};

static CORE_THEMES: &[(&'static str, &'static str)] = &[
    ("berry", include_str!("../../resources/themes/berry.json")),
    (
        "default",
        include_str!("../../resources/themes/default.json"),
    ),
    ("dusk", include_str!("../../resources/themes/dusk.json")),
    ("forest", include_str!("../../resources/themes/forest.json")),
    (
        "high-contrast",
        include_str!("../../resources/themes/high-contrast.json"),
    ),
    (
        "monochrome",
        include_str!("../../resources/themes/monochrome.json"),
    ),
    ("ocean", include_str!("../../resources/themes/ocean.json")),
    ("polar", include_str!("../../resources/themes/polar.json")),
    (
        "catppuccin",
        include_str!("../../resources/themes/catppuccin.json"),
    ),
    (
        "undertone",
        include_str!("../../resources/themes/undertone.json"),
    ),
];

#[derive(Serialize)]
pub struct Theme {
    theme_id: String,
    theme_name: String,
    theme_preview_light: Option<String>,
    theme_preview_dark: Option<String>,
}

#[derive(FromRow)]
struct CustomTheme {
    theme_id: String,
    theme_name: String,
    theme_definition: Value,
}

#[derive(Serialize, FromRow, Debug)]
pub struct ThemeDefinition {
    theme_id: String,
    theme_definition: Value,
}

#[derive(Serialize)]
pub struct Themes {
    core: Vec<Theme>,
    custom: Vec<Theme>,
}

pub async fn get_themes(state: &AppState) -> Result<Themes, LateriteError> {
    let mut core_themes: Vec<Theme> = Vec::new();

    for theme in CORE_THEMES {
        let json = serde_json::Value::from_str(theme.1)?;

        match json["name"].as_str() {
            Some(name) => core_themes.push(Theme {
                theme_id: theme.0.to_string(),
                theme_name: name.to_string(),
                theme_preview_light: generate_preview_css(&json, "light"),
                theme_preview_dark: generate_preview_css(&json, "dark"),
            }),
            None => (),
        }
    }

    let custom_themes = Select::new("themes", state)
        .columns(["theme_name", "theme_definition"])
        .expression("theme_id::text", "theme_id")
        .fetch_all::<CustomTheme>()
        .await?
        .into_iter()
        .map(|theme| Theme {
            theme_preview_light: generate_preview_css(&theme.theme_definition, "light"),
            theme_preview_dark: generate_preview_css(&theme.theme_definition, "dark"),
            theme_id: theme.theme_id,
            theme_name: theme.theme_name,
        })
        .collect();

    return Ok(Themes {
        core: core_themes,
        custom: custom_themes,
    });
}

pub async fn get_theme(state: &AppState, theme_id: &String) -> Result<Value, LateriteError> {
    // Core themes to not have UUID id's, its just a string
    let Ok(custom_theme_id) = Uuid::from_str(theme_id) else {
        let theme_definition = CORE_THEMES
            .iter()
            .find(|(id, _)| *id == theme_id)
            .map(|(_, content)| *content)
            .ok_or_else(|| LateriteError {
                message: format!("Unknown core theme id '{theme_id}'"),
                error: "core-theme-not-found".to_string(),
            })?;

        let theme_json = serde_json::Value::from_str(theme_definition)?;

        return Ok(generate_css(theme_id, theme_json)?);
    };

    let custom_theme = match Select::new("themes", state)
        .columns(["theme_definition"])
        .expression("theme_id::text", "theme_id")
        .filter(col("theme_id").eq(custom_theme_id))
        .fetch_one::<ThemeDefinition>()
        .await
    {
        Ok(t) => t,
        Err(e) => {
            if e.error == "row-not-found" {
                return Err(LateriteError {
                    message: format!("Unknown custom theme id '{theme_id}'"),
                    error: "custom-theme-not-found".to_string(),
                });
            }

            return Err(e);
        }
    };

    return Ok(generate_css(theme_id, custom_theme.theme_definition)?);
}
