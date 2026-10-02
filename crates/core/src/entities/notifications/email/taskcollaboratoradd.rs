// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::mail::{EmailTemplatePath, MailTemplate, TemplatePart};

use super::notification::Notification;

pub fn email(n: &Notification, app_url: &str) -> Option<MailTemplate> {
    let task_name = n.text("task_name")?;
    let url = n.delivery_url(app_url)?;
    let title = format!("{} added you as a collaborator on “{task_name}”", n.person("").name);

    let body = TemplatePart::new(EmailTemplatePath::Notification)
        .part(
            "header",
            n.header("added you as a collaborator on", task_name).var("subject_url", &url),
        )
        .part(
            "cta",
            TemplatePart::new(EmailTemplatePath::NotificationCta)
                .var("cta_url", &url)
                .var("cta_label", "View in Laterite"),
        );

    let mail = MailTemplate::new(title, body, app_url)
        .footer("You are receiving this because you were added to this task.")
        .text_block([url]);
    Some(mail)
}
