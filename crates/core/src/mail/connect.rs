// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use log::warn;

use crate::config::ConfigMail;
use crate::utils::error::LateriteError;

use super::Mailer;

/// Returns `None` when `smtp_host` or `smtp_port` is missing, in which case mail is disabled.
/// Credentials are only applied when both `smtp_user` and `smtp_pass` are set.
pub async fn connect(config: &ConfigMail) -> Result<Option<Mailer>, LateriteError> {
    let (Some(host), Some(port)) = (&config.smtp_host, config.smtp_port) else {
        return Ok(None);
    };

    let tls = TlsParameters::new(host.clone()).map_err(|e| LateriteError {
        error: "mail-tls-error".to_string(),
        message: format!("Failed to build TLS parameters for {}: {}", host, e),
    })?;

    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        .port(port)
        .tls(Tls::Opportunistic(tls));

    if let (Some(user), Some(pass)) = (&config.smtp_user, &config.smtp_pass) {
        builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
    }

    let from = config
        .from
        .as_deref()
        .map(str::parse::<Mailbox>)
        .transpose()
        .map_err(|e| LateriteError {
            error: "mail-invalid-from".to_string(),
            message: format!("Invalid mail.from address: {}", e),
        })?;

    let transport = builder.build();

    match transport.test_connection().await {
        Ok(true) => {}
        Ok(false) => warn!("SMTP server at {}:{} did not respond to NOOP", host, port),
        Err(e) => warn!("Unable to reach SMTP server at {}:{}: {}", host, port, e),
    }

    Ok(Some(Mailer { transport, from }))
}
