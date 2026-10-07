// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::mail::{EmailTemplatePath, MailTemplate, TemplatePart};

use super::notification::Notification;

pub fn email(n: &Notification, app_url: &str) -> Option<MailTemplate> {
    let task_name = n.text("task_name")?;
    let url = n.delivery_url(app_url)?;
    let to = n.meta_text(&["to", "priority_name"])?;
    let from = n.meta_text(&["from", "priority_name"]);
    let badges = n.change_badges("priority_name", "priority_color")?;

    let (title, detail) = match from {
        Some(from) => (
            format!(
                "{} changed the priority of “{task_name}” from {from} to {to}",
                n.person("").name
            ),
            format!("from {from} to {to}"),
        ),
        None => (
            format!(
                "{} set the priority of “{task_name}” to {to}",
                n.person("").name
            ),
            format!("to {to}"),
        ),
    };

    let body = TemplatePart::new(EmailTemplatePath::Notification)
        .part(
            "header",
            n.header("updated the priority of task", task_name)
                .raw("detail", badges)
                .var("subject_url", &url),
        )
        .part(
            "cta",
            TemplatePart::new(EmailTemplatePath::NotificationCta)
                .var("cta_url", &url)
                .var("cta_label", "View in Laterite"),
        );

    let mail = MailTemplate::new(title, body, app_url)
        .preheader(&detail)
        .footer("You are receiving this because you are involved in this task.")
        .text_block([detail])
        .text_block([url]);
    Some(mail)
}
