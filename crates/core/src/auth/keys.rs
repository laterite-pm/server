// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use jsonwebtoken::{DecodingKey, EncodingKey};
use log::{error, info};
use ring::signature::{Ed25519KeyPair, KeyPair};

use crate::utils::error::LateriteError;

pub struct AuthKeys {
    pub encoding_key: EncodingKey,
    pub decoding_key: DecodingKey,
}

/// Loads existing Ed25519 JWT signing keys from `keyfile`, or generates and
/// writes a new key pair when the file does not exist yet.
pub async fn init_auth_keys(keyfile: &PathBuf) -> Result<AuthKeys, LateriteError> {
    let key_path = Path::new(keyfile);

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

    info!("Generating new authentication keys");
    let doc = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();

    // Save the new keys to disk, readable by the service user only
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);

    let save_result = options
        .open(key_path)
        .and_then(|mut file| file.write_all(doc.as_ref()));

    if let Err(e) = save_result {
        error!("Failed to save auth keys: {e}");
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::auth::{create_access_token, decode_access_token};
    use std::os::unix::fs::PermissionsExt;
    use uuid::Uuid;

    #[tokio::test]
    async fn init_auth_keys_creates_key_file_with_0600_permissions() {
        let path = std::env::temp_dir().join(format!("laterite-test-key-{}.der", Uuid::new_v4()));
        let user_id = Uuid::new_v4();
        let session_id = Uuid::new_v4();

        let created = init_auth_keys(&path).await.unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let loaded = init_auth_keys(&path).await.unwrap();
        let token =
            create_access_token(&user_id.to_string(), session_id, &created.encoding_key).unwrap();
        assert_eq!(
            decode_access_token(&token, &loaded.decoding_key).unwrap(),
            user_id
        );

        let _ = fs::remove_file(&path);
    }
}
