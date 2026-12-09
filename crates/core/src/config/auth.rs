// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigAuth {
    pub key_file: PathBuf,
    /// A session ends when it goes unused for this long.
    pub session_idle_hours: u32,
    /// A session ends this long after sign-in, however often it is used.
    pub session_max_days: u32,
    pub google: ConfigAuthGoogle,
    pub github: ConfigAuthGithub,
}

impl Default for ConfigAuth {
    fn default() -> Self {
        Self {
            key_file: PathBuf::from("/etc/laterite/ek.der"),
            session_idle_hours: 24,
            session_max_days: 30,
            google: ConfigAuthGoogle::default(),
            github: ConfigAuthGithub::default(),
        }
    }
}

/// Google sign-in is enabled when `client_id` and `client_secret` are set.
#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigAuthGoogle {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    /// Only accounts on these email domains can sign in with Google, and they
    /// can no longer sign in with a password.
    pub allowed_domains: Vec<String>,
    /// Whether a first Google sign-in with an unknown email address creates an account.
    pub create_accounts: bool,
    /// Accounts created by a first Google sign-in stay pending until a user with `users:create` approves them.
    pub require_approval: bool,
    /// Whether a Google sign-in removes the account's stored password.
    pub remove_password: bool,
    /// Whether a first Google sign-in takes over an existing account with the same
    /// email address. Off by default, so such a sign-in is refused.
    pub link_existing_accounts: bool,
}

impl Default for ConfigAuthGoogle {
    fn default() -> Self {
        Self {
            client_id: None,
            client_secret: None,
            allowed_domains: Vec::new(),
            create_accounts: false,
            require_approval: true,
            remove_password: true,
            link_existing_accounts: false,
        }
    }
}

impl ConfigAuthGoogle {
    /// The client id and secret, when Google sign-in is enabled.
    pub fn credentials(&self) -> Option<(&str, &str)> {
        Some((self.client_id.as_deref()?, self.client_secret.as_deref()?))
    }

    /// Whether this email address is on a domain that Google sign-in is the authority for.
    pub fn applies_to(&self, email: &str) -> bool {
        if self.credentials().is_none() {
            return false;
        }

        match email.rsplit_once('@') {
            Some((_, domain)) => self
                .allowed_domains
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(domain)),
            None => false,
        }
    }
}

/// GitHub sign-in is enabled when `client_id` and `client_secret` are set.
#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigAuthGithub {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    /// Whether a first GitHub sign-in with an unknown email address creates an account.
    /// Off by default because anyone can have a GitHub account.
    pub create_accounts: bool,
    /// Accounts created by a first GitHub sign-in stay pending until a user with `users:create` approves them.
    pub require_approval: bool,
    /// Whether a GitHub sign-in removes the account's stored password.
    pub remove_password: bool,
    /// Whether a first GitHub sign-in takes over an existing account with the same
    /// email address. Off by default, so such a sign-in is refused.
    pub link_existing_accounts: bool,
}

impl Default for ConfigAuthGithub {
    fn default() -> Self {
        Self {
            client_id: None,
            client_secret: None,
            create_accounts: false,
            require_approval: true,
            remove_password: false,
            link_existing_accounts: false,
        }
    }
}

impl ConfigAuthGithub {
    /// The client id and secret, when GitHub sign-in is enabled.
    pub fn credentials(&self) -> Option<(&str, &str)> {
        Some((self.client_id.as_deref()?, self.client_secret.as_deref()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Google sign-in with credentials, for accounts on the given domains.
    fn google(allowed_domains: &[&str]) -> ConfigAuthGoogle {
        ConfigAuthGoogle {
            client_id: Some("client-id".to_string()),
            client_secret: Some("client-secret".to_string()),
            allowed_domains: allowed_domains.iter().map(|domain| domain.to_string()).collect(),
            ..ConfigAuthGoogle::default()
        }
    }

    #[test]
    fn a_listed_domain_matches_ignoring_case() {
        for (allowed, email) in [
            ("example.com", "user@example.com"),
            ("example.com", "User@EXAMPLE.COM"),
            ("Example.COM", "user@example.com"),
        ] {
            assert!(google(&[allowed]).applies_to(email), "{allowed:?}, {email:?}");
        }
    }

    #[test]
    fn a_domain_that_is_not_listed_does_not_match() {
        let google = google(&["example.com"]);

        for email in [
            "user@other.com",
            // a suffix, a prefix and a subdomain of the listed domain
            "user@notexample.com",
            "user@example.com.attacker.com",
            "user@sub.example.com",
            // only the domain counts, not the part before the `@`
            "example.com@other.com",
        ] {
            assert!(!google.applies_to(email), "{email:?}");
        }
    }

    #[test]
    fn an_address_without_an_at_sign_does_not_match() {
        let google = google(&["example.com"]);

        for address in ["user", "userexample.com", "example.com", ""] {
            assert!(!google.applies_to(address), "{address:?}");
        }
    }

    #[test]
    fn with_two_at_signs_the_domain_is_what_follows_the_last_one() {
        let google = google(&["example.com"]);

        assert!(google.applies_to("user@name@example.com"));
        assert!(!google.applies_to("user@example.com@other.com"));
    }

    #[test]
    fn without_credentials_no_address_matches() {
        let mut no_client_id = google(&["example.com"]);
        no_client_id.client_id = None;

        let mut no_client_secret = google(&["example.com"]);
        no_client_secret.client_secret = None;

        for config in [ConfigAuthGoogle::default(), no_client_id, no_client_secret] {
            assert!(!config.applies_to("user@example.com"), "{config:?}");
        }
    }
}
