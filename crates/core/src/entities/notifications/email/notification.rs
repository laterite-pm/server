// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;

use crate::{
    editor::{get_editor_paragraphs, parse_editor_state},
    mail::{avatar_colors, escape_html, notification_url, EmailTemplatePath, TemplatePart},
    entities::users::{display_name, initials},
};

/// Read-only view over the joined delivery row produced by `dispatch_notification`.
pub struct Notification<'a>(pub &'a Value);

pub struct Person {
    pub name: String,
    pub initials: String,
}

impl Notification<'_> {
    /// Non-empty string column.
    pub fn text(&self, column: &str) -> Option<&str> {
        self.0.get(column)?.as_str().filter(|s| !s.is_empty())
    }

    /// The `meta` object stored in the notification payload, if any.
    pub fn meta(&self) -> Option<&Value> {
        self.0.get("notification_payload")?.get("meta")
    }

    /// Non-empty string at `keys` inside the payload meta.
    pub fn meta_text(&self, keys: &[&str]) -> Option<&str> {
        let mut value = self.meta()?;
        for key in keys {
            value = value.get(*key)?;
        }
        value.as_str().filter(|s| !s.is_empty())
    }

    /// "from → to" badges for a status/priority change, styled like the UI badges.
    /// Takes the meta keys holding the display name and hex color, e.g. `status_name`/`status_color`.
    pub fn change_badges(&self, name_key: &str, color_key: &str) -> Option<String> {
        let meta = self.meta()?;
        let to_name = meta
            .get("to")?
            .get(name_key)?
            .as_str()
            .filter(|s| !s.is_empty())?;
        let to_color = meta
            .get("to")
            .and_then(|to| to.get(color_key))
            .and_then(Value::as_str)
            .unwrap_or("#6b7280");

        let mut badges = String::new();
        if let Some(from_name) = meta
            .get("from")
            .and_then(|from| from.get(name_key))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let from_color = meta
                .get("from")
                .and_then(|from| from.get(color_key))
                .and_then(Value::as_str)
                .unwrap_or("#6b7280");
            badges.push_str(&badge(from_name, from_color));
            badges.push_str(
                "<span style=\"display:inline-block;margin:0 6px;color:#505662;\">→</span>",
            );
        }
        badges.push_str(&badge(to_name, to_color));

        Some(badges)
    }

    /// Paragraphs of an editor-state column, whether stored as JSON or as a JSON string.
    pub fn paragraphs(&self, column: &str) -> Vec<String> {
        self.0
            .get(column)
            .and_then(parse_editor_state)
            .map(|state| get_editor_paragraphs(&state))
            .unwrap_or_default()
    }

    /// The user in the `first_name` and `last_name` columns under `prefix`:
    /// `""` for the actor, `"parent_"` for the author of the parent comment.
    pub fn person(&self, prefix: &str) -> Person {
        let first_name = self.text(&format!("{prefix}first_name"));
        let last_name = self.text(&format!("{prefix}last_name"));
        Person {
            name: display_name(first_name, last_name)
                .unwrap_or_else(|| "Someone".to_string()),
            initials: initials(first_name, last_name),
        }
    }

    /// Link to the notification itself (`/n/<delivery_id>`).
    pub fn delivery_url(&self, app_url: &str) -> Option<String> {
        self.text("delivery_id")
            .map(|delivery_id| notification_url(app_url, delivery_id))
    }

    /// The actor's avatar followed by "<actor> <action> <subject>".
    pub fn header(&self, action: &str, subject: &str) -> TemplatePart {
        let actor = self.person("");
        let (avatar_bg, avatar_fg) = avatar_colors(self.text("notification_actor_id").unwrap_or_default());

        TemplatePart::new(EmailTemplatePath::NotificationHeader)
            .var("actor_name", &actor.name)
            .var("actor_initials", &actor.initials)
            .raw("avatar_bg", avatar_bg)
            .raw("avatar_fg", avatar_fg)
            .var("action", action)
            .var("subject", subject)
    }
}

/// A badge in the style of the UI `Badge` with a custom color (light theme):
/// lightened background and border with darkened text, gray on invalid colors.
fn badge(name: &str, color: &str) -> String {
    let rgb = parse_hex(color).unwrap_or((0x6b, 0x72, 0x80));
    let border = mix(rgb, (255, 255, 255), 0.6);
    let background = mix(rgb, (255, 255, 255), 0.8);
    let text = mix(rgb, (0, 0, 0), 0.1);

    format!(
        "<span style=\"display:inline-block;padding:2px 8px;border:1px solid {border};border-radius:6px;background-color:{background};color:{text};font-size:12px;line-height:18px;font-weight:500;white-space:nowrap;\">{}</span>",
        escape_html(name)
    )
}

fn parse_hex(color: &str) -> Option<(u8, u8, u8)> {
    let hex = color.strip_prefix('#')?;
    let expanded = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return None,
    };
    if !expanded.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&expanded[i..i + 2], 16).ok();
    Some((channel(0)?, channel(2)?, channel(4)?))
}

/// Blends a color towards a target, like `lightenColor`/`darkenColor` do.
fn mix(color: (u8, u8, u8), target: (u8, u8, u8), amount: f64) -> String {
    let blend = |c: u8, t: u8| (c as f64 + (t as f64 - c as f64) * amount).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        blend(color.0, target.0),
        blend(color.1, target.1),
        blend(color.2, target.2)
    )
}
