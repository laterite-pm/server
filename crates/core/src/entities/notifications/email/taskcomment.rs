// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::mail::{excerpt, paragraphs_html, EmailTemplatePath, MailTemplate, TemplatePart};

use super::notification::Notification;

pub fn email(n: &Notification, app_url: &str) -> Option<MailTemplate> {
    let title = format!("{} commented on “{}”", n.person("").name, n.text("task_name")?);
    let footer = "You are receiving this because you are involved in this task.";
    comment_email(n, "commented on task", title, footer, app_url)
}

pub fn mention_email(n: &Notification, app_url: &str) -> Option<MailTemplate> {
    let title = format!("{} mentioned you in “{}”", n.person("").name, n.text("task_name")?);
    let footer = "You are receiving this because you were mentioned in this task.";
    comment_email(n, "mentioned you in task", title, footer, app_url)
}

/// The comment, prefixed with an excerpt of the parent when it is a reply, linking to the notification.
fn comment_email(
    n: &Notification,
    action: &str,
    title: String,
    footer: &str,
    app_url: &str,
) -> Option<MailTemplate> {
    let task_name = n.text("task_name")?;
    let url = n.delivery_url(app_url)?;
    let paragraphs = n.paragraphs("comment_body");
    let parent_paragraphs = n.paragraphs("parent_comment_body");
    let parent = (!parent_paragraphs.is_empty())
        .then(|| (n.person("parent_").name, excerpt(&parent_paragraphs.join(" "), 100)));

    let mut comment = TemplatePart::new(EmailTemplatePath::NotificationComment)
        .raw("comment_html", paragraphs_html(&paragraphs));
    if let Some((author, text)) = &parent {
        comment = comment.var("parent_author", author).var("parent_excerpt", text);
    }

    let body = TemplatePart::new(EmailTemplatePath::Notification)
        .part("header", n.header(action, task_name).var("subject_url", &url))
        .part("comment", comment)
        .part(
            "cta",
            TemplatePart::new(EmailTemplatePath::NotificationCta)
                .var("cta_url", &url)
                .var("cta_label", "Reply in Laterite"),
        );

    let mail = MailTemplate::new(title, body, app_url)
        .preheader(excerpt(&paragraphs.join(" "), 140))
        .footer(footer)
        .text_block(parent.map(|(author, text)| format!("In reply to {author}: {text}")))
        .text_block(&paragraphs)
        .text_block([url]);
    Some(mail)
}
