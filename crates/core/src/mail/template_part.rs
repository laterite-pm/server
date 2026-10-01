// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailTemplatePath {
    Layout,
    EmailInvitation,
    EmailInvitationCta,
    Notification,
    NotificationHeader,
    NotificationComment,
    NotificationCta,
}

impl EmailTemplatePath {
    pub const fn content(self) -> &'static str {
        match self {
            Self::Layout => include_str!("../resources/mail/layout.html"),
            Self::EmailInvitation => include_str!("../resources/mail/email-invitation.html"),
            Self::EmailInvitationCta => {
                include_str!("../resources/mail/email-invitation-cta.html")
            }
            Self::Notification => {
                include_str!("../resources/mail/notification/notification.html")
            }
            Self::NotificationHeader => {
                include_str!("../resources/mail/notification/parts/header.html")
            }
            Self::NotificationComment => {
                include_str!("../resources/mail/notification/parts/comment.html")
            }
            Self::NotificationCta => {
                include_str!("../resources/mail/notification/parts/cta.html")
            }
        }
    }
}
