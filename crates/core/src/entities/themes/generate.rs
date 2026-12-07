// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::{Map, Value};

use crate::utils::error::LateriteError;

/// Generates a complete CSS theme structure from a theme definition.
///
/// This function processes theme definitions and generates CSS variable strings
/// for each theme variant, creating a structured theme object with defaults and variants.
///
/// # Arguments
///
/// * `theme_id` - The unique identifier for the theme
/// * `theme_definition` - A JSON value containing the theme configuration with
///   "default" (required) and optional "variants" sections
///
/// # Returns
///
/// * `Ok(Value)` - A JSON object containing the structured theme with CSS definitions
/// * `Err(LateriteError)` - If the theme definition is missing required fields
///
/// # Errors
///
/// Returns an error if:
/// * The theme definition does not contain a "default" section
/// * Any variant does not contain a "config" section
///
pub fn generate_css(theme_id: &String, theme_definition: Value) -> Result<Value, LateriteError> {
    let mut theme = Map::new();

    match theme_definition.get("default") {
        Some(default) => theme.insert("default".to_string(), default.clone()),
        None => {
            return Err(LateriteError {
                message: format!(
                    "Theme with id '{theme_id}' does not contain the required defaults"
                ),
                error: "theme-missing-defaults".to_string(),
            })
        }
    };

    if let Some(variants) = theme_definition.get("variants").and_then(Value::as_object) {
        for (variant, variant_content) in variants {
            let mut variant_data = Map::new();

            match variant_content.get("config") {
                Some(config) => variant_data.insert("config".to_string(), config.clone()),
                None => {
                    return Err(LateriteError {
                        message: format!(
                            "Variant '{variant}' in theme with id '{theme_id}' does not contain the required config"
                        ),
                        error: "theme-variant-missing-config".to_string(),
                    })
                }
            };

            let css = generate_css_variables(variant_content);
            variant_data.insert("definition".to_string(), Value::String(css));

            theme.insert(variant.clone(), Value::Object(variant_data));
        }
    }

    Ok(Value::Object(theme))
}

/// Generates CSS variable strings from a theme variant's color definitions.
///
/// This function extracts color categories and shades from a theme variant and
/// generates CSS custom property declarations in the format `--category-shade:color;`.
///
/// # Arguments
///
/// * `theme_variant` - A JSON value containing color categories and their shades
///
/// # Returns
///
/// A CSS string containing variable declarations, e.g., "--primary-100:#fff;--primary-200:#000;"
///
/// # Notes
///
/// * The "config" category is skipped (reserved for theme configuration)
/// * Only string color values are processed
///
fn generate_css_variables(theme_variant: &Value) -> String {
    let mut css = String::new();

    if let Some(categories) = theme_variant.as_object() {
        for (category, shades) in categories {
            if category == "config" {
                continue;
            }

            if category == "shadow" {
                if let Some(shadow) = shades.as_str() {
                    css.push_str(&format!("--shadow:{shadow};"));
                }

                continue;
            }

            if let Some(shade_values) = shades.as_object() {
                for (shade, color) in shade_values {
                    if let Some(color_str) = color.as_str() {
                        css.push_str(&format!("--{}-{}:{};", category, shade, color_str));
                    }
                }
            }
        }
    }
    css
}

/// CSS variable declarations of the theme's default variant for `theme_type`
/// ("light" or "dark"), for previewing a theme without loading its full
/// definition.
pub fn generate_preview_css(theme_definition: &Value, theme_type: &str) -> Option<String> {
    let default_variant = theme_definition["default"][theme_type].as_str()?;
    let variant = theme_definition["variants"].get(default_variant)?;

    Some(generate_css_variables(variant))
}
