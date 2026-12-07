// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::{AsyncTransport, Message};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::database::query::{col, Select};
use crate::entities::settings::{
    get_organisation_image_variant, get_setting, OrganisationLogo, OrganisationName,
};
use crate::mail::template::MailLogo;
use crate::mail::{organisation_image_url, MailTemplate};
use crate::utils::error::LateriteError;
use crate::AppState;

use super::Mailer;

/// Display size of the organisation logo in the email header, in CSS pixels.
const LOGO_HEIGHT: u32 = 32;
const LOGO_MAX_WIDTH: u32 = 200;
/// The stored variant is at most 480px, so it stays sharp at 2x of the display size.
const LOGO_VARIANT: &str = "sm";

pub struct Mail {
    pub to: String,
    pub sender_name: Option<String>,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
}

pub enum Recipient {
    User(Uuid),
    Address(String),
}

impl From<Uuid> for Recipient {
    fn from(user_id: Uuid) -> Self {
        Self::User(user_id)
    }
}

impl From<String> for Recipient {
    fn from(address: String) -> Self {
        Self::Address(address)
    }
}

impl From<&str> for Recipient {
    fn from(address: &str) -> Self {
        Self::Address(address.to_string())
    }
}

#[derive(FromRow)]
struct UserEmail {
    email: String,
}

/// Fails with `mail-disabled` when no mailer is configured.
pub async fn send_email(
    state: &AppState,
    to: impl Into<Recipient>,
    mail: MailTemplate,
) -> Result<(), LateriteError> {
    let Some(mailer) = &state.mailer else {
        return Err(LateriteError {
            error: "mail-disabled".to_string(),
            message: "Mail is not configured".to_string(),
        });
    };

    let address = match to.into() {
        Recipient::Address(address) => address,
        Recipient::User(user_id) => {
            Select::new("users", state)
                .columns(["email"])
                .filter(col("user_id").eq(user_id))
                .fetch_one::<UserEmail>()
                .await?
                .email
        }
    };

    let name = get_setting::<OrganisationName>(state).await?;
    let logo = match get_setting::<OrganisationLogo>(state).await? {
        Some(file_id) => get_organisation_image_variant(state, file_id, LOGO_VARIANT)
            .await?
            .map(|variant| {
                // Mail clients ignore max-width/max-height, so the display size is
                // computed here and written into the img attributes.
                let (width, height) = fit(
                    variant.variant_width.max(1) as u32,
                    variant.variant_height.max(1) as u32,
                );
                MailLogo {
                    url: organisation_image_url(state.config.server.server_url(), "logo", LOGO_VARIANT),
                    width,
                    height,
                }
            }),
        None => None,
    };

    mailer.send(mail.organisation(name, logo).to(address)).await
}

/// Scales `width` x `height` down to fit within `LOGO_MAX_WIDTH` x `LOGO_HEIGHT`,
/// keeping the aspect ratio and never upscaling.
fn fit(width: u32, height: u32) -> (u32, u32) {
    if width <= LOGO_MAX_WIDTH && height <= LOGO_HEIGHT {
        return (width, height);
    }
    let scale = (LOGO_MAX_WIDTH as f64 / width as f64).min(LOGO_HEIGHT as f64 / height as f64);
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

impl Mailer {
    /// Fails with `mail-missing-from` when `mail.from` is not configured.
    pub async fn send(&self, mail: Mail) -> Result<(), LateriteError> {
        let mut from = self.from.clone().ok_or_else(|| LateriteError {
            error: "mail-missing-from".to_string(),
            message: "mail.from must be configured to send mail".to_string(),
        })?;

        if let Some(sender_name) = mail.sender_name {
            from.name = Some(sender_name);
        }

        let to = mail.to.parse::<Mailbox>().map_err(|e| LateriteError {
            error: "mail-invalid-recipient".to_string(),
            message: format!("Invalid recipient address {}: {}", mail.to, e),
        })?;

        let builder = Message::builder().from(from).to(to).subject(mail.subject);

        let message = match mail.html {
            Some(html) => builder.multipart(MultiPart::alternative_plain_html(mail.text, html)),
            None => builder.singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_PLAIN)
                    .body(mail.text),
            ),
        }
        .map_err(|e| LateriteError {
            error: "mail-build-error".to_string(),
            message: format!("Failed to build mail: {}", e),
        })?;

        self.transport.send(message).await.map_err(|e| LateriteError {
            error: "mail-send-error".to_string(),
            message: format!("Failed to send mail: {}", e),
        })?;

        Ok(())
    }
}
