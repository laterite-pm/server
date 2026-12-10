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
    use serde_json::json;

    const ADA: Uuid = uuid!("3f2504e0-4f89-41d3-9a0c-0305e82c3301");

    // Spelled out rather than read from `SystemActor`, so a sentinel missing
    // from `SystemActor::ALL` is still checked.
    const SENTINELS: [Uuid; 2] = [
        uuid!("00000000-0000-0000-0000-000000000001"),
        uuid!("00000000-0000-0000-0000-000000000002"),
    ];

    #[test]
    fn a_sentinel_uuid_is_rejected_as_a_user_id() {
        for sentinel in SENTINELS {
            let Err(error) = UserId::new(sentinel) else {
                panic!("{sentinel} is accepted as a user id");
            };

            assert_eq!(error.error, "reserved-user-id");
            assert!(Actor::user(sentinel).is_err(), "{sentinel}");
        }

        assert_eq!(UserId::new(ADA).unwrap().as_uuid(), ADA);
        assert_eq!(Actor::user(ADA).unwrap().as_uuid(), ADA);
    }

    #[test]
    fn a_sentinel_uuid_is_rejected_when_a_user_id_is_deserialized() {
        for sentinel in SENTINELS {
            assert!(serde_json::from_value::<UserId>(json!(sentinel)).is_err(), "{sentinel}");
            assert!(
                serde_json::from_value::<Actor>(json!({ "user": sentinel })).is_err(),
                "{sentinel}"
            );
        }

        assert_eq!(
            serde_json::from_value::<Actor>(json!({ "user": ADA })).unwrap().as_uuid(),
            ADA
        );
    }
}
