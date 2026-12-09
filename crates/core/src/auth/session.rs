// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Sign-in sessions. A session is identified by its refresh token, of which
//! only a hash is stored.

use chrono::{DateTime, Duration, Utc};
use log::warn;
use rand::{rngs::OsRng, RngCore};
use ring::digest::{digest, SHA256};
use uuid::Uuid;

use crate::{
    database::{
        query::{col, or, Delete, Insert, Select, Update},
        token::{access_token_session_id, create_access_token, Tokens},
    },
    risk::{self, RiskEvent, RiskEventType, RiskSubject},
    utils::error::LateriteError,
    AppState,
};

/// How long a replaced refresh token still works, for a client that never
/// received the response carrying its replacement.
const ROTATION_GRACE_SECONDS: i64 = 30;

fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash_token(token: &str) -> String {
    digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub async fn create_session(state: &AppState, user_id: Uuid) -> Result<Tokens, LateriteError> {
    let now = Utc::now();

    // Expired sessions are only ever removed here, so they pile up no further
    // than one user's sign-ins.
    Delete::new("sessions", state)
        .filter(col("session_user_id").eq(user_id))
        .filter_group(or(&[
            col("session_last_used")
                .lt(now - Duration::hours(state.config.auth.session_idle_hours.into())),
            col("session_created")
                .lt(now - Duration::days(state.config.auth.session_max_days.into())),
        ]))
        .execute()
        .await?;

    let refresh_token = generate_token();

    let (session_id,) = Insert::new("sessions", state)
        .set("session_user_id", user_id)
        .set("session_token_hash", hash_token(&refresh_token))
        .returning("session_id")
        .fetch_one::<(Uuid,)>()
        .await?;

    Ok(Tokens {
        access_token: create_access_token(
            &user_id.to_string(),
            session_id,
            &state.auth_keys.encoding_key,
        )?,
        refresh_token,
    })
}

/// Replaces both tokens of the session `refresh_token` belongs to. The access
/// token has to be one issued in that same session, it may have expired.
///
/// A refresh token works once. Presenting a replaced one ends the session,
/// except within `ROTATION_GRACE_SECONDS` of its replacement.
pub async fn refresh_session(
    state: &AppState,
    refresh_token: &str,
    access_token: &str,
    ip: Option<String>,
) -> Result<Tokens, LateriteError> {
    let token_hash = hash_token(refresh_token);
    let now = Utc::now();

    let current = Select::new("sessions", state)
        .columns(["session_id", "session_user_id", "session_token_hash"])
        .filter(col("session_token_hash").eq(token_hash.clone()))
        .filter(
            col("session_last_used")
                .gt(now - Duration::hours(state.config.auth.session_idle_hours.into())),
        )
        .filter(
            col("session_created")
                .gt(now - Duration::days(state.config.auth.session_max_days.into())),
        )
        .limit(1)
        .fetch_all::<(Uuid, Uuid, String)>()
        .await?
        .into_iter()
        .next();

    let (session_id, user_id, current_token_hash) = match current {
        Some(session) => session,
        None => {
            let replaced = Select::new("sessions", state)
                .columns([
                    "session_id",
                    "session_user_id",
                    "session_token_hash",
                    "session_last_used",
                ])
                .filter(col("session_previous_token_hash").eq(token_hash.clone()))
                .limit(1)
                .fetch_all::<(Uuid, Uuid, String, DateTime<Utc>)>()
                .await?
                .into_iter()
                .next();

            match replaced {
                Some((session_id, user_id, current_token_hash, last_used))
                    if last_used > now - Duration::seconds(ROTATION_GRACE_SECONDS) =>
                {
                    (session_id, user_id, current_token_hash)
                }
                Some((session_id, user_id, ..)) => {
                    // A replaced token can only come from a copy that should no
                    // longer exist, so the session is treated as stolen.
                    Delete::new("sessions", state)
                        .filter(col("session_id").eq(session_id))
                        .execute()
                        .await?;

                    warn!("A replaced refresh token was used again, the session was revoked");

                    RiskEvent {
                        event_type: RiskEventType::RefreshTokenReuse,
                        user_id: Some(user_id),
                        ip,
                        resource_id: None,
                        meta: None,
                    }
                    .record(state)
                    .await;

                    return Err(LateriteError {
                        message: "Invalid refresh token".to_string(),
                        error: "invalid-refresh-token".to_string(),
                    });
                }
                None => {
                    return Err(LateriteError {
                        message: "Invalid refresh token".to_string(),
                        error: "invalid-refresh-token".to_string(),
                    });
                }
            }
        }
    };

    let access_session_id =
        match access_token_session_id(access_token, &state.auth_keys.decoding_key) {
            Ok(session_id) => session_id,
            Err(_) => {
                return Err(LateriteError {
                    message: "Invalid access token".to_string(),
                    error: "invalid-access-token".to_string(),
                });
            }
        };

    if access_session_id != session_id {
        return Err(LateriteError {
            message: "The access and refresh token do not match".to_string(),
            error: "incompatible-access-refresh-token".to_string(),
        });
    }

    if Select::new("users", state)
        .filter(col("user_id").eq(user_id))
        .filter(col("user_status").eq("blocked".to_string()))
        .exists()
        .await?
    {
        return Err(LateriteError {
            message: "This account has been blocked.".to_string(),
            error: "user-blocked".to_string(),
        });
    }

    risk::ensure_allowed(state, RiskSubject::User(user_id)).await?;

    let new_refresh_token = generate_token();

    let mut tx = state.db_pool.begin().await?;

    // Locking the row while its hash is checked keeps a concurrent refresh
    // from replacing the same token a second time.
    let unchanged = Select::new("sessions", state)
        .columns(["session_id"])
        .filter(col("session_id").eq(session_id))
        .filter(col("session_token_hash").eq(current_token_hash.clone()))
        .for_update()
        .fetch_all_with::<_, (Uuid,)>(&mut *tx)
        .await?;

    if unchanged.is_empty() {
        return Err(LateriteError {
            message: "Invalid refresh token".to_string(),
            error: "invalid-refresh-token".to_string(),
        });
    }

    Update::new("sessions", state)
        .set("session_token_hash", hash_token(&new_refresh_token))
        .set("session_previous_token_hash", current_token_hash)
        .set_raw("session_last_used", "NOW()")
        .filter(col("session_id").eq(session_id))
        .execute_with(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(Tokens {
        access_token: create_access_token(
            &user_id.to_string(),
            session_id,
            &state.auth_keys.encoding_key,
        )?,
        refresh_token: new_refresh_token,
    })
}

/// Ends the session `refresh_token` belongs to. An unknown token is not an error.
pub async fn revoke_session(state: &AppState, refresh_token: &str) -> Result<(), LateriteError> {
    Delete::new("sessions", state)
        .filter(col("session_token_hash").eq(hash_token(refresh_token)))
        .execute()
        .await?;

    Ok(())
}

/// Access tokens already issued stay valid until they expire.
pub async fn revoke_user_sessions<'e, E>(
    executor: E,
    state: &AppState,
    user_id: Uuid,
) -> Result<(), LateriteError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    Delete::new("sessions", state)
        .filter(col("session_user_id").eq(user_id))
        .execute_with(executor)
        .await?;

    Ok(())
}
