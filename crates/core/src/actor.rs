// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::{uuid, Uuid};

use crate::utils::error::LateriteError;

/// The identity performing an action: a real user or a system process.
/// System actors map to fixed sentinel UUIDs so they can be stored in
/// user-id columns such as `log_user_id`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Actor {
    User(UserId),
    System(SystemActor),
}

/// A user's UUID, guaranteed not to collide with a [`SystemActor`] sentinel.
/// Construct via [`UserId::new`] or [`Actor::user`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "Uuid", into = "Uuid")]
pub struct UserId(Uuid);

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SystemActor {
    Cli,
    Cron,
}

impl SystemActor {
    const ALL: [SystemActor; 2] = [SystemActor::Cli, SystemActor::Cron];

    pub const fn sentinel_uuid(self) -> Uuid {
        match self {
            SystemActor::Cli => uuid!("00000000-0000-0000-0000-000000000001"),
            SystemActor::Cron => uuid!("00000000-0000-0000-0000-000000000002"),
        }
    }
}

impl UserId {
    /// Fails if `id` is one of the [`SystemActor`] sentinel UUIDs.
    pub fn new(id: Uuid) -> Result<Self, LateriteError> {
        if SystemActor::ALL.iter().any(|sys| sys.sentinel_uuid() == id) {
            return Err(LateriteError {
                message: format!("{id} is reserved for a system actor"),
                error: "reserved-user-id".to_string(),
            });
        }

        Ok(UserId(id))
    }

    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl TryFrom<Uuid> for UserId {
    type Error = LateriteError;

    fn try_from(id: Uuid) -> Result<Self, Self::Error> {
        UserId::new(id)
    }
}

impl From<UserId> for Uuid {
    fn from(id: UserId) -> Self {
        id.0
    }
}

impl Actor {
    /// Fails if `id` is one of the [`SystemActor`] sentinel UUIDs.
    pub fn user(id: Uuid) -> Result<Self, LateriteError> {
        Ok(Actor::User(UserId::new(id)?))
    }

    pub fn as_uuid(self) -> Uuid {
        match self {
            Actor::User(id) => id.as_uuid(),
            Actor::System(sys) => sys.sentinel_uuid(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_rejects_sentinel_uuids() {
        for sys in SystemActor::ALL {
            let result = Actor::user(sys.sentinel_uuid());
            assert!(result.is_err());
        }
    }

    #[test]
    fn test_user_accepts_regular_uuid() {
        let id = uuid!("8d8ac610-566d-4ef0-9c22-186b2a5ed793");
        let actor = Actor::user(id).unwrap();
        assert_eq!(actor.as_uuid(), id);
    }

    #[test]
    fn test_deserialize_rejects_sentinel_uuid() {
        let result: Result<Actor, _> =
            serde_json::from_str(r#"{"user":"00000000-0000-0000-0000-000000000001"}"#);
        assert!(result.is_err());
    }
}
