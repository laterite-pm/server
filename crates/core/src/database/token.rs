// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{
    auth::create_session,
    utils::{
        error::{Get, LateriteError},
        hash::verify_password,
    },
    AppState,
};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Validation};
use log::{error, info, warn};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::str::FromStr;
use std::{fs, path::PathBuf};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub exp: i64,
}

const ACCESS_TOKEN_TYPE: &str = "access";

// `typ` keeps the other tokens signed with the same key from passing as an
// access token. `sid` is the session the token was issued in.
#[derive(Serialize, Deserialize)]
struct AccessClaims {
    sub: String,
    sid: String,
    exp: i64,
    typ: String,
}

#[derive(Serialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
}

/// Creates a new access token for a user, tied to the session it is issued in.
pub fn create_access_token(
    user_id: &str,
    session_id: Uuid,
    encoding_key: &EncodingKey,
) -> Result<String, LateriteError> {
    let duration = 60 * 2;

    let token_data = AccessClaims {
        sub: user_id.to_string(),
        sid: session_id.to_string(),
        exp: (Utc::now() + Duration::seconds(duration)).timestamp(),
        typ: ACCESS_TOKEN_TYPE.to_string(),
    };
    let token = encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::EdDSA),
        &token_data,
        encoding_key,
    )?;

    return Ok(token);
}

/// Decodes a JWT token and returns its claims.
///
/// # Arguments
///
/// * `token` - The JWT token to decode
/// * `decoding_key` - The key used to decode the JWT token
/// * `validate_exp` - Whether the expiration should be validated
///
/// # Returns
///
/// * `Result<Claims, LateriteError>` - Returns the token claims on success or a LateriteError on failure
pub fn decode_token(
    token: &str,
    decoding_key: &DecodingKey,
    validate_exp: bool,
) -> Result<Claims, LateriteError> {
    let mut validation = Validation::new(Algorithm::EdDSA);
    validation.validate_exp = validate_exp;

    let token_data = decode::<Claims>(token, decoding_key, &validation)?;

    Ok(token_data.claims)
}

/// Validates an access token and returns the user ID if valid.
///
/// # Arguments
///
/// * `app_data` - Application state
/// * `token` - The access token to validate
///
/// # Returns
///
/// * `Result<String, LateriteError>` - Returns the user ID on success or a LateriteError on failure
pub fn validate_access_token(app_data: &AppState, token: &str) -> Result<Uuid, LateriteError> {
    match decode_access_token(token, &app_data.auth_keys.decoding_key) {
        Ok(user_id) => Ok(user_id),
        Err(e) => {
            // An expired access token is the normal cue for the client to
            // refresh, so it isn't worth an error log entry.
            if e.message() == "ExpiredSignature" {
                return Err(LateriteError {
                    message: "Access token expired".to_string(),
                    error: "expired-access-token".to_string(),
                });
            }

            warn!("Validate Access Token Error: {}", e.message());

            Err(LateriteError {
                message: "Invalid access token".to_string(),
                error: "invalid-access-token".to_string(),
            })
        }
    }
}

/// Returns the user an access token was issued to. Expired tokens and tokens
/// of any other kind are rejected.
pub fn decode_access_token(
    token: &str,
    decoding_key: &DecodingKey,
) -> Result<Uuid, LateriteError> {
    let claims = access_claims(token, decoding_key, true)?;

    Ok(Uuid::from_str(&claims.sub)?)
}

/// Returns the session an access token was issued in. The token may have
/// expired, so this proves nothing about the caller on its own. It is only for
/// refreshing a session, where the refresh token is the credential.
pub fn access_token_session_id(
    token: &str,
    decoding_key: &DecodingKey,
) -> Result<Uuid, LateriteError> {
    let claims = access_claims(token, decoding_key, false)?;

    Ok(Uuid::from_str(&claims.sid)?)
}

fn access_claims(
    token: &str,
    decoding_key: &DecodingKey,
    validate_exp: bool,
) -> Result<AccessClaims, LateriteError> {
    let mut validation = Validation::new(Algorithm::EdDSA);
    validation.validate_exp = validate_exp;

    let claims = decode::<AccessClaims>(token, decoding_key, &validation)?.claims;

    if claims.typ != ACCESS_TOKEN_TYPE {
        return Err(LateriteError {
            message: "Not an access token".to_string(),
            error: "invalid-access-token".to_string(),
        });
    }

    Ok(claims)
}

pub struct AuthKeys {
    pub encoding_key: EncodingKey,
    pub decoding_key: DecodingKey,
}

/// Initializes authentication keys for JWT token generation and validation.
/// Loads existing keys from disk if available, otherwise generates new ones.
///
/// # Returns
///
/// * `AuthKeys` - Returns a struct containing both encoding and decoding keys
pub async fn init_auth_keys(keyfile: &PathBuf) -> Result<AuthKeys, LateriteError> {
    let key_path = Path::new(keyfile);

    // Try to load existing keys
    if key_path.exists() {
        match fs::read(key_path) {
            Ok(key_data) => {
                info!("Loading existing authentication keys");
                let encoding_key = EncodingKey::from_ed_der(&key_data);
                let pair = Ed25519KeyPair::from_pkcs8(&key_data).unwrap();
                let decoding_key = DecodingKey::from_ed_der(pair.public_key().as_ref());

                return Ok(AuthKeys {
                    encoding_key,
                    decoding_key,
                });
            }
            Err(e) => {
                error!("Failed to read auth keys: {}", e);
                return Err(LateriteError {
                    message: "Failed to read authentication keys".to_string(),
                    error: "auth-key-read-error".to_string(),
                });
            }
        }
    }

    // Generate new keys if they don't exist
    info!("Generating new authentication keys");
    let doc = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();

    // Save the new keys to disk
    if let Err(e) = fs::write(key_path, doc.as_ref()) {
        error!("Failed to save auth keys: {}", e);
        return Err(LateriteError {
            message: "Failed to save authentication keys".to_string(),
            error: "auth-key-save-error".to_string(),
        });
    }

    let encoding_key = EncodingKey::from_ed_der(doc.as_ref());
    let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
    let decoding_key = DecodingKey::from_ed_der(pair.public_key().as_ref());

    Ok(AuthKeys {
        encoding_key,
        decoding_key,
    })
}

/// Authenticates a user with email and password.
///
/// # Arguments
///
/// * `app_data` - Application state
/// * `email` - The user's email address
/// * `password` - The user's password
///
/// # Returns
///
/// * `Result<Tokens, LateriteError>` - Returns access and refresh tokens on success or a LateriteError on failure
pub async fn authenticate(
    app_data: &AppState,
    email: &str,
    password: &str,
) -> Result<Tokens, LateriteError> {
    let (db_password, user_id, user_status): (Option<String>, Uuid, String) = match sqlx::query_as(
        "SELECT password, user_id, user_status FROM lt_users WHERE email = $1",
    )
    .bind(email)
    .fetch_one(&app_data.db_pool)
    .await
    {
        Ok(v) => v,
        Err(e) => {
            error!("{e}");
            return Err(LateriteError {
                message: format!("Email '{email}' is not registered to this Laterite server."),
                error: "unknown-email-address".to_string(),
            });
        }
    };

    if app_data.config.auth.google.applies_to(email) {
        return Err(LateriteError {
            message: "This account signs in with Google. Use the Google sign-in option instead."
                .to_string(),
            error: "google-sso-required".to_string(),
        });
    }

    // Accounts created by a single sign-on provider have no password.
    let Some(db_password) = db_password else {
        return Err(LateriteError {
            message: "This account has no password. Use one of the other sign-in options instead."
                .to_string(),
            error: "sso-required".to_string(),
        });
    };

    if verify_password(password.to_string(), db_password, user_id).await? {
        if user_status == "blocked" {
            return Err(LateriteError {
                message: "This account has been blocked.".to_string(),
                error: "user-blocked".to_string(),
            });
        }

        if let Err(e) =
            sqlx::query("UPDATE lt_users SET user_last_login = NOW() WHERE user_id = $1")
                .bind(user_id)
                .execute(&app_data.db_pool)
                .await
        {
            error!("Failed to update user_last_login for user {user_id}: {e}");

            return Err(LateriteError {
                message: "Sign-in could not be completed. Please try again.".to_string(),
                error: "login-incomplete".to_string(),
            });
        }

        if user_status == "inactive" {
            if let Err(e) = sqlx::query(
                "UPDATE lt_users SET user_status = 'active' WHERE user_id = $1 AND user_status = 'inactive'",
            )
            .bind(user_id)
            .execute(&app_data.db_pool)
            .await
            {
                error!("Failed to activate user {user_id}: {e}");

                return Err(LateriteError {
                    message: "Sign-in could not be completed. Please try again.".to_string(),
                    error: "login-incomplete".to_string(),
                });
            }
        }

        return create_session(app_data, user_id).await;
    } else {
        Err(LateriteError {
            message: "The supplied password is invalid.".to_string(),
            error: "invalid-password".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;

    struct Keys {
        encoding: EncodingKey,
        decoding: DecodingKey,
    }

    /// A fresh key pair, made the way `init_auth_keys` makes one.
    fn keys() -> Keys {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();

        Keys {
            encoding: EncodingKey::from_ed_der(document.as_ref()),
            decoding: DecodingKey::from_ed_der(pair.public_key().as_ref()),
        }
    }

    /// Signed like `create_access_token` signs, with chosen claims.
    fn token(keys: &Keys, subject: &str, session: &str, expires_at: i64, kind: &str) -> String {
        encode(
            &jsonwebtoken::Header::new(Algorithm::EdDSA),
            &AccessClaims {
                sub: subject.to_string(),
                sid: session.to_string(),
                exp: expires_at,
                typ: kind.to_string(),
            },
            &keys.encoding,
        )
        .unwrap()
    }

    /// An access token of the given kind for `user_id` in `session_id`.
    fn token_of(keys: &Keys, expires_at: i64, kind: &str) -> String {
        token(
            keys,
            &user_id().to_string(),
            &session_id().to_string(),
            expires_at,
            kind,
        )
    }

    fn user_id() -> Uuid {
        "3f2504e0-4f89-41d3-9a0c-0305e82c3301".parse().unwrap()
    }

    fn session_id() -> Uuid {
        "9b2d7c1a-5e4f-4a6b-8c3d-1f0e2d3c4b5a".parse().unwrap()
    }

    fn an_hour_ago() -> i64 {
        (Utc::now() - Duration::hours(1)).timestamp()
    }

    fn an_hour_from_now() -> i64 {
        (Utc::now() + Duration::hours(1)).timestamp()
    }

    #[test]
    fn a_token_names_the_user_and_session_it_was_created_for() {
        let keys = keys();
        let token =
            create_access_token(&user_id().to_string(), session_id(), &keys.encoding).unwrap();

        assert_eq!(
            decode_access_token(&token, &keys.decoding).unwrap(),
            user_id()
        );
        assert_eq!(
            access_token_session_id(&token, &keys.decoding).unwrap(),
            session_id()
        );
    }

    #[test]
    fn a_token_expires_two_minutes_after_it_is_made() {
        let keys = keys();
        let before = Utc::now().timestamp();
        let token =
            create_access_token(&user_id().to_string(), session_id(), &keys.encoding).unwrap();
        let after = Utc::now().timestamp();

        let validation = Validation::new(Algorithm::EdDSA);
        let claims = decode::<AccessClaims>(&token, &keys.decoding, &validation)
            .unwrap()
            .claims;

        assert!((before + 120..=after + 120).contains(&claims.exp));
    }

    #[test]
    fn an_expired_token_is_rejected_and_reported_as_expired() {
        let keys = keys();
        let token = token_of(&keys, an_hour_ago(), ACCESS_TOKEN_TYPE);

        let error = decode_access_token(&token, &keys.decoding).unwrap_err();

        // validate_access_token tells an expired token apart by this message.
        assert_eq!(error.message, "ExpiredSignature");
    }

    #[test]
    fn an_expired_token_still_names_its_session() {
        let keys = keys();
        let token = token_of(&keys, an_hour_ago(), ACCESS_TOKEN_TYPE);

        assert_eq!(
            access_token_session_id(&token, &keys.decoding).unwrap(),
            session_id()
        );
    }

    #[test]
    fn an_expired_token_stays_valid_during_the_leeway() {
        let keys = keys();

        // jsonwebtoken allows a minute for clock skew, so a token outlives `exp`.
        let token = token_of(&keys, Utc::now().timestamp() - 30, ACCESS_TOKEN_TYPE);

        assert_eq!(
            decode_access_token(&token, &keys.decoding).unwrap(),
            user_id()
        );
    }

    #[test]
    fn a_token_signed_with_another_key_is_rejected() {
        let signing = keys();
        let verifying = keys();
        let token = token_of(&signing, an_hour_from_now(), ACCESS_TOKEN_TYPE);

        let error = decode_access_token(&token, &verifying.decoding).unwrap_err();
        assert_eq!(error.message, "InvalidSignature");

        let error = access_token_session_id(&token, &verifying.decoding).unwrap_err();
        assert_eq!(error.message, "InvalidSignature");
    }

    #[test]
    fn a_token_of_another_kind_is_rejected() {
        let keys = keys();

        for kind in ["refresh", "media", ""] {
            let token = token_of(&keys, an_hour_from_now(), kind);

            let error = decode_access_token(&token, &keys.decoding).unwrap_err();
            assert_eq!(error.error, "invalid-access-token", "{kind:?}");

            let error = access_token_session_id(&token, &keys.decoding).unwrap_err();
            assert_eq!(error.error, "invalid-access-token", "{kind:?}");
        }
    }

    #[test]
    fn a_token_without_a_user_id_is_rejected() {
        let keys = keys();

        for subject in ["", "not-a-uuid", "3f2504e0-4f89-41d3-9a0c-0305e82c330"] {
            let token = token(
                &keys,
                subject,
                &session_id().to_string(),
                an_hour_from_now(),
                ACCESS_TOKEN_TYPE,
            );

            assert!(
                decode_access_token(&token, &keys.decoding).is_err(),
                "{subject:?}"
            );
        }
    }

    #[test]
    fn a_token_without_a_session_id_names_no_session() {
        let keys = keys();

        for session in ["", "not-a-uuid"] {
            let token = token(
                &keys,
                &user_id().to_string(),
                session,
                an_hour_from_now(),
                ACCESS_TOKEN_TYPE,
            );

            assert!(
                access_token_session_id(&token, &keys.decoding).is_err(),
                "{session:?}"
            );
        }
    }

    #[test]
    fn a_token_from_before_sessions_were_named_is_rejected() {
        #[derive(Serialize)]
        struct ClaimsWithoutSession {
            sub: String,
            exp: i64,
            typ: String,
        }

        let keys = keys();
        let token = encode(
            &jsonwebtoken::Header::new(Algorithm::EdDSA),
            &ClaimsWithoutSession {
                sub: user_id().to_string(),
                exp: an_hour_from_now(),
                typ: ACCESS_TOKEN_TYPE.to_string(),
            },
            &keys.encoding,
        )
        .unwrap();

        assert!(decode_access_token(&token, &keys.decoding).is_err());
        assert!(access_token_session_id(&token, &keys.decoding).is_err());
    }

    #[test]
    fn a_token_that_is_not_a_token_is_rejected() {
        let keys = keys();

        for not_a_token in ["", "not.a.token", "a.b", "a.b.c.d"] {
            assert!(
                decode_access_token(not_a_token, &keys.decoding).is_err(),
                "{not_a_token:?}"
            );
            assert!(
                access_token_session_id(not_a_token, &keys.decoding).is_err(),
                "{not_a_token:?}"
            );
        }
    }

    #[test]
    fn a_token_with_another_sessions_payload_is_rejected() {
        let keys = keys();
        let token =
            create_access_token(&user_id().to_string(), session_id(), &keys.encoding).unwrap();
        let other =
            create_access_token(&Uuid::new_v4().to_string(), Uuid::new_v4(), &keys.encoding)
                .unwrap();

        let mut parts: Vec<&str> = token.split('.').collect();
        parts[1] = other.split('.').nth(1).unwrap();
        let forged = parts.join(".");

        assert!(decode_access_token(&forged, &keys.decoding).is_err());
        assert!(access_token_session_id(&forged, &keys.decoding).is_err());
    }
}
