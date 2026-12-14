// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};

use jsonwebtoken::{DecodingKey, EncodingKey};
use log::{error, info};
use ring::signature::{Ed25519KeyPair, KeyPair};

use crate::utils::error::LateriteError;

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


