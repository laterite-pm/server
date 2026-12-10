// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::LazyLock;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use log::warn;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::utils::error::LateriteError;

/// Argon2 is deliberately CPU and memory heavy (~19 MiB per run). Runs go to
/// the blocking pool so they don't stall request workers, and are capped at one
/// per core so a login burst can't spawn hundreds of them at once.
static HASH_PERMITS: LazyLock<Semaphore> = LazyLock::new(|| {
    Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get()))
});

async fn run_blocking<T, F>(f: F) -> Result<T, LateriteError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let _permit = HASH_PERMITS
        .acquire()
        .await
        .expect("hash semaphore is never closed");

    tokio::task::spawn_blocking(f).await.map_err(|e| LateriteError {
        message: format!("Password hashing task failed: {e}"),
        error: "hash-task-failed".to_string(),
    })
}

pub async fn hash_password(password: String) -> Result<String, LateriteError> {
    run_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
    })
    .await?
    .map_err(|e| LateriteError {
        message: format!("Failed to hash password: {}", e),
        error: "password-hash-failed".to_string(),
    })
}

/// Returns `Ok(false)` for a wrong password or an unparseable hash, which is
/// logged against `user_id`; `Err` only when the hashing task itself could not
/// run. `user_id` is used for nothing else.
pub async fn verify_password(
    password: String,
    password_hash: String,
    user_id: Uuid,
) -> Result<bool, LateriteError> {
    run_blocking(move || {
        let Ok(parsed_hash) = PasswordHash::new(&password_hash) else {
            warn!(
                "The stored password hash of user {user_id} could not be parsed, \
                 so the password was refused"
            );
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .is_ok()
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::uuid;

    const PASSWORD: &str = "correct horse battery staple";
    const USER: Uuid = uuid!("3f2504e0-4f89-41d3-9a0c-0305e82c3301");

    #[tokio::test]
    async fn a_password_verifies_against_its_hash() {
        let hash = hash_password(PASSWORD.to_string()).await.unwrap();

        assert_eq!(
            verify_password(PASSWORD.to_string(), hash, USER).await.unwrap(),
            true
        );
    }

    #[tokio::test]
    async fn another_password_does_not_verify_against_it() {
        let hash = hash_password(PASSWORD.to_string()).await.unwrap();

        assert_eq!(
            verify_password("Tr0ub4dor&3".to_string(), hash, USER)
                .await
                .unwrap(),
            false
        );
    }

    #[tokio::test]
    async fn a_malformed_hash_is_no_match_and_no_error() {
        for hash in ["", "not-a-hash", "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA"] {
            assert_eq!(
                verify_password(PASSWORD.to_string(), hash.to_string(), USER).await.unwrap(),
                false,
                "{hash:?}"
            );
        }
    }
}
