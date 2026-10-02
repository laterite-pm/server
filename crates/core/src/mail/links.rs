// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

pub fn app_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Opening it accepts the invite and redirects to the project.
pub fn invite_url(base: &str, invite_id: &str) -> String {
    app_url(base, &format!("invite/{invite_id}"))
}

/// The token sits in the fragment so it never reaches server logs or Referer headers.
pub fn email_invitation_url(base: &str, token: &str) -> String {
    app_url(base, &format!("invite/accept-email#token={token}"))
}

pub fn notification_url(base: &str, delivery_id: &str) -> String {
    app_url(base, &format!("n/{delivery_id}"))
}

pub fn notification_settings_url(base: &str) -> String {
    app_url(base, "app/settings/notifications")
}

/// Unauthenticated image URL served by the public API, see `api/src/public/organisation.rs`.
/// `image` is `logo`, `logo-dark` or `favicon`.
pub fn organisation_image_url(server_url: &str, image: &str, variant: &str) -> String {
    app_url(
        server_url,
        &format!("api/public/organisation/{image}?variant={variant}&format=png"),
    )
}
