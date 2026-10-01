// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use crate::mail::{escape_html, notification_settings_url, EmailTemplatePath, Mail};

/// One HTML template file plus the values to fill it with.
///
/// `{{name}}` and `{{{name}}}` insert a value (empty when unset), and
/// `{{#name}}…{{/name}}` is kept only when `name` has a non-empty value.
/// Escaping is decided when a value is added: `var` escapes, `raw` and `part` don't.
pub struct TemplatePart {
    path: EmailTemplatePath,
    values: HashMap<&'static str, String>,
}

impl TemplatePart {
    pub fn new(path: EmailTemplatePath) -> Self {
        Self {
            path,
            values: HashMap::new(),
        }
    }

    pub fn var(mut self, name: &'static str, value: impl AsRef<str>) -> Self {
        self.values.insert(name, escape_html(value.as_ref()));
        self
    }

    pub fn raw(mut self, name: &'static str, html: impl Into<String>) -> Self {
        self.values.insert(name, html.into());
        self
    }

    /// Renders a nested part under `name`; `None` leaves it unset.
    pub fn part(self, name: &'static str, part: impl Into<Option<TemplatePart>>) -> Self {
        match part.into() {
            Some(part) => self.raw(name, part.render()),
            None => self,
        }
    }

    pub fn render(&self) -> String {
        render(self.path.content(), &self.values)
    }
}

enum Tag<'a> {
    Value(&'a str),
    Section(&'a str),
    Close,
}

/// Splits a `{{…}}` or `{{{…}}}` tag off the front of `input`.
fn read_tag(input: &str) -> Option<(Tag<'_>, &str)> {
    let (open, close) = if input.starts_with("{{{") {
        ("{{{", "}}}")
    } else {
        ("{{", "}}")
    };
    let end = input[open.len()..].find(close)? + open.len();
    let inner = input[open.len()..end].trim();
    let rest = &input[end + close.len()..];

    let tag = if let Some(name) = inner.strip_prefix('#') {
        Tag::Section(name)
    } else if inner.starts_with('/') {
        Tag::Close
    } else {
        Tag::Value(inner)
    };
    Some((tag, rest))
}

fn render(template: &str, values: &HashMap<&'static str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        rest = &rest[start..];

        let Some((tag, after)) = read_tag(rest) else {
            break;
        };
        rest = after;

        match tag {
            Tag::Value(name) => {
                if let Some(value) = values.get(name) {
                    out.push_str(value);
                }
            }
            Tag::Section(name) => {
                let close = format!("{{{{/{name}}}}}");
                let Some(end) = rest.find(&close) else {
                    continue;
                };
                if values.get(name).is_some_and(|v| !v.is_empty()) {
                    out.push_str(&render(&rest[..end], values));
                }
                rest = &rest[end + close.len()..];
            }
            Tag::Close => {}
        }
    }

    out.push_str(rest);
    out
}

/// Logo image URL plus the size it is displayed at.
pub struct MailLogo {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

/// A complete email: the shared layout around a body part, plus a plain-text
/// alternative made of blocks separated by blank lines.
pub struct MailTemplate {
    sender_name: Option<String>,
    organisation_name: String,
    organisation_logo: Option<MailLogo>,
    title: String,
    preheader: String,
    footer: String,
    body: TemplatePart,
    text: Vec<String>,
    app_url: String,
}

impl MailTemplate {
    pub fn new(
        title: impl Into<String>,
        body: TemplatePart,
        app_url: impl Into<String>,
    ) -> Self {
        let title = title.into();
        Self {
            sender_name: None,
            organisation_name: String::new(),
            organisation_logo: None,
            text: vec![title.clone()],
            title,
            preheader: String::new(),
            footer: "You are receiving this because of your notification settings.".to_string(),
            body,
            app_url: app_url.into(),
        }
    }

    pub fn sender_name(mut self, sender_name: impl Into<String>) -> Self {
        self.sender_name = Some(sender_name.into());
        self
    }

    pub(crate) fn organisation(
        mut self,
        name: Option<String>,
        logo: Option<MailLogo>,
    ) -> Self {
        self.organisation_name = name.unwrap_or_default();
        self.organisation_logo = logo;
        self
    }

    /// Hidden inbox preview text.
    pub fn preheader(mut self, preheader: impl Into<String>) -> Self {
        self.preheader = preheader.into();
        self
    }

    pub fn footer(mut self, footer: impl Into<String>) -> Self {
        self.footer = footer.into();
        self
    }

    /// Appends a paragraph to the plain-text version. Empty input adds nothing,
    /// so optional content can be passed straight through.
    pub fn text_block(mut self, lines: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let lines: Vec<String> = lines.into_iter().map(Into::into).collect();
        if lines.is_empty() {
            return self;
        }
        if !self.text.is_empty() {
            self.text.push(String::new());
        }
        self.text.extend(lines);
        self
    }

    pub fn render(&self) -> String {
        let mut layout = TemplatePart::new(EmailTemplatePath::Layout)
            .var("title", &self.title)
            .var("preheader", &self.preheader)
            .var("footer", &self.footer)
            .var("organisation_name", &self.organisation_name)
            .var("settings_url", notification_settings_url(&self.app_url))
            .raw("body", self.body.render());
        if let Some(logo) = &self.organisation_logo {
            layout = layout
                .var("organisation_logo", &logo.url)
                .var("organisation_logo_width", logo.width.to_string())
                .var("organisation_logo_height", logo.height.to_string());
        }
        layout.render()
    }

    pub fn to(self, address: impl Into<String>) -> Mail {
        Mail {
            to: address.into(),
            sender_name: self.sender_name.clone(),
            subject: self.title.clone(),
            html: Some(self.render()),
            text: self.text.join("\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&'static str, &str)]) -> HashMap<&'static str, String> {
        pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn sections_follow_value_presence() {
        let template = "a{{#x}}[{{x}}]{{/x}}b{{#y}}[{{y}}]{{/y}}c{{#z}}[z]{{/z}}d";
        let out = render(template, &values(&[("x", "1"), ("y", "")]));
        assert_eq!(out, "a[1]bcd");
    }

    #[test]
    fn unset_values_and_stray_tags_render_empty() {
        let out = render("<{{missing}}><{{{missing}}}><{{/stray}}><{{#open}}", &values(&[]));
        assert_eq!(out, "<><><><");
    }

    #[test]
    fn values_are_not_rescanned() {
        let out = render("{{x}}", &values(&[("x", "{{y}}"), ("y", "no")]));
        assert_eq!(out, "{{y}}");
    }

    #[test]
    fn parts_toggle_their_sections() {
        let cta = TemplatePart::new(EmailTemplatePath::NotificationCta).var("cta_label", "A <b>");
        let html = TemplatePart::new(EmailTemplatePath::Notification)
            .part("cta", cta)
            .part("comment", None)
            .render();

        assert!(html.contains("A &lt;b&gt;"));
        assert!(!html.contains("{{"));
    }

    #[test]
    fn mail_carries_subject_html_and_text_blocks() {
        let body = TemplatePart::new(EmailTemplatePath::Notification);
        let mail = MailTemplate::new("Hello", body, "https://app.example.com")
            .preheader("")
            .text_block(None::<String>)
            .text_block(["line one", "line two"])
            .to("a@b.c");

        assert_eq!(mail.subject, "Hello");
        assert_eq!(mail.text, "Hello\n\nline one\nline two");
        let html = mail.html.unwrap();
        assert!(html.contains("<title>Hello</title>"));
        assert!(!html.contains("display: none"));
    }
}
