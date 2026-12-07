// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Duration, Utc};
use rand::{rngs::OsRng, RngCore};
use ring::digest::{digest, SHA256};

use crate::{
    entities::settings::{get_setting, OrganisationName},
    mail::{email_invitation_url, EmailTemplatePath, MailTemplate, TemplatePart},
    utils::error::LateriteError,
    AppState,
};

/// Returns a random token and its SHA-256 hash; only the hash is stored.
pub(super) fn generate_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let token_hash: String = digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (token, token_hash)
}

pub(super) fn expiry() -> DateTime<Utc> {
    Utc::now() + Duration::hours(48)
}

pub(super) async fn invitation_mail(
    state: &AppState,
    token: &str,
) -> Result<MailTemplate, LateriteError> {
    let subtitle = match get_setting::<OrganisationName>(state).await? {
        Some(name) => format!("You've been invited to join {name} on Laterite."),
        None => "You've been invited to join your team on Laterite.".to_string(),
    };

    let url = email_invitation_url(&state.config.server.app_url, token);
    let body = TemplatePart::new(EmailTemplatePath::EmailInvitation)
        .var("subtitle", &subtitle)
        .part(
            "cta",
            TemplatePart::new(EmailTemplatePath::EmailInvitationCta)
                .var("cta_url", &url)
                .var("cta_label", "Create your account"),
        );

    Ok(MailTemplate::new("You're invited to Laterite", body, &state.config.server.app_url)
        .preheader(&subtitle)
        .footer("")
        .text_block([subtitle])
        .text_block([url])
        .text_block(["This invitation expires in 48 hours. If you weren't expecting this invitation, you can ignore this email."]))
}
