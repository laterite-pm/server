// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::Insert,
    entities::themes::{get_theme, get_themes},
};
use laterite_testing::{error_code, TestApp};
use serde_json::json;
use uuid::Uuid;

/// A custom theme with a single variant that holds a single colour.
async fn theme(app: &TestApp, name: &str, colour: &str) -> Uuid {
    let theme_id = Uuid::new_v4();
    let definition = json!({
        "name": name,
        "default": { "light": "day", "dark": "day" },
        "variants": { "day": { "config": {}, "primary": { "100": colour } } },
    });

    Insert::new("themes", &app.state)
        .set("theme_id", theme_id)
        .set("theme_name", name.to_string())
        .set("theme_definition", definition)
        .execute()
        .await
        .expect("a theme row");

    theme_id
}

#[tokio::test]
async fn a_custom_theme_is_listed_and_read_by_its_id() {
    let app = TestApp::new().await;
    let dawn = theme(&app, "Dawn", "#111111").await;
    let dusk = theme(&app, "Dusk", "#222222").await;

    let themes = serde_json::to_value(get_themes(&app.state).await.unwrap()).unwrap();
    let mut custom: Vec<(&str, &str)> = themes["custom"]
        .as_array()
        .unwrap()
        .iter()
        .map(|theme| {
            (
                theme["theme_name"].as_str().unwrap(),
                theme["theme_id"].as_str().unwrap(),
            )
        })
        .collect();
    custom.sort();

    let (dawn, dusk) = (dawn.to_string(), dusk.to_string());
    assert_eq!(custom, [("Dawn", dawn.as_str()), ("Dusk", dusk.as_str())]);

    for (theme_id, colour) in [(&dawn, "#111111"), (&dusk, "#222222")] {
        let css = get_theme(&app.state, theme_id).await.unwrap();

        assert_eq!(css["day"]["definition"], format!("--primary-100:{colour};"));
    }

    let unknown = get_theme(&app.state, &Uuid::new_v4().to_string()).await;
    assert_eq!(error_code(unknown), "custom-theme-not-found");
}

#[tokio::test]
async fn a_core_theme_is_read_by_its_name() {
    let app = TestApp::new().await;

    let css = get_theme(&app.state, &"default".to_string()).await.unwrap();
    assert!(css["default"].is_object());

    let unknown = get_theme(&app.state, &"no-such-theme".to_string()).await;
    assert_eq!(error_code(unknown), "core-theme-not-found");
}
