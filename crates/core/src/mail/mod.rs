// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod connect;
mod format;
mod html;
mod links;
mod send;
mod template;
mod template_part;

pub use connect::connect;
pub use format::{avatar_colors, excerpt};
pub use html::{escape_html, paragraphs_html};
pub use links::{
    app_url, email_invitation_url, invite_url, notification_settings_url, notification_url,
    organisation_image_url,
};
pub use send::{send_email, Mail, Recipient};
pub use template::{MailTemplate, TemplatePart};
pub use template_part::EmailTemplatePath;

use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, Tokio1Executor};

#[derive(Clone)]
pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Option<Mailbox>,
}
