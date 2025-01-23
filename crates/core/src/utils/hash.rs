// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::LazyLock;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use tokio::sync::Semaphore;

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

/// Returns `Ok(false)` for a wrong password or an unparseable hash; `Err` only
/// when the hashing task itself could not run.
pub async fn verify_password(
    password: String,
    password_hash: String,
) -> Result<bool, LateriteError> {
    run_blocking(move || {
        let Ok(parsed_hash) = PasswordHash::new(&password_hash) else {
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

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn test_hash_password_success() {
        let password = "secure_password123";
        let result = block_on(hash_password(password.to_string()));
        assert!(result.is_ok());

        let hash = result.unwrap();
        assert!(!hash.is_empty());
        assert!(hash.starts_with("$argon2"));
    }

    #[test]
    fn test_verify_password_correct() {
        let password = "secure_password123";
        let hash = block_on(hash_password(password.to_string())).unwrap();

        let result = block_on(verify_password(password.to_string(), hash)).unwrap();
        assert!(result);
    }

    #[test]
    fn test_verify_password_incorrect() {
        let password = "secure_password123";
        let wrong_password = "wrong_password456";
        let hash = block_on(hash_password(password.to_string())).unwrap();

        let result = block_on(verify_password(wrong_password.to_string(), hash)).unwrap();
        assert!(!result);
    }

    #[test]
    fn test_verify_password_invalid_hash() {
        let password = "secure_password123";
        let invalid_hash = "invalid_hash_format";

        let result =
            block_on(verify_password(password.to_string(), invalid_hash.to_string())).unwrap();
        assert!(!result);
    }
}
