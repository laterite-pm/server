// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod create;
mod accept;
mod manage;
mod shared;

pub use create::{create_email_invitation, CreateEmailInvitationData, CreatedEmailInvitation};
pub use accept::{accept_email_invitation, validate_email_invitation, AcceptEmailInvitationData, ValidateEmailInvitationData};
pub use manage::{cancel_email_invitation, resend_email_invitation};
