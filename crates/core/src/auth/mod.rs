// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod github;
mod google;
mod keys;
mod register;
mod session;
mod sso;
mod token;

pub use keys::{init_auth_keys, AuthKeys};
pub use register::{register, RegisterData};
pub use session::{create_session, refresh_session, revoke_session, revoke_user_sessions};
pub use sso::{
    authenticate_sso, create_handoff_code, fetch_identity, redeem_handoff_code, sign_in_url,
    start_sso, verify_sso_state, DesktopSso, SsoIdentity, SsoOutcome, SsoProvider, SsoStart,
    SsoState, SsoUser,
};
pub use token::{
    access_token_session_id, authenticate, create_access_token, decode_access_token, decode_token,
    validate_access_token, Claims, Tokens,
};
