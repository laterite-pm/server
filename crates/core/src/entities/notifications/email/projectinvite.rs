// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::mail::{invite_url, EmailTemplatePath, MailTemplate, TemplatePart};

use super::notification::Notification;

pub fn email(n: &Notification, app_url: &str) -> Option<MailTemplate> {
    let project_name = n.text("project_name")?;
    let url = invite_url(app_url, n.text("invite_id")?);
    let title = format!("{} invited you to “{project_name}”", n.person("").name);
    let detail = "Accept the invite to get access to its tasks and files.";

    let body = TemplatePart::new(EmailTemplatePath::Notification)
        .part(
            "header",
            n.header("invited you to join project", project_name)
                .var("detail", detail)
                .var("subject_url", &url),
        )
        .part(
            "cta",
            TemplatePart::new(EmailTemplatePath::NotificationCta)
                .var("cta_url", &url)
                .var("cta_label", "Accept invite"),
        );

    let mail = MailTemplate::new(title, body, app_url)
        .preheader(detail)
        .footer("You are receiving this because you were invited to this project.")
        .text_block([detail])
        .text_block([url]);
    Some(mail)
}
