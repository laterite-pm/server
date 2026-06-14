// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::entities::files::process_uploaded_image_job;
use crate::entities::notifications::dispatch_notification;
use crate::entities::users::fetch_provider_picture_job;
use crate::utils::error::LateriteError;
use crate::AppState;

use super::job::Job;

pub async fn handle_job(state: &AppState, job: Job) -> Result<(), LateriteError> {
    match job {
        Job::Noop => Ok(()),
        Job::ProcessImage {
            file_id,
            associated_id,
        } => process_uploaded_image_job(state, file_id, associated_id).await,
        Job::DispatchNotification {
            user_id,
            delivery_id,
        } => dispatch_notification(state, user_id, delivery_id).await,
        Job::FetchProviderPicture {
            user_id,
            provider,
            url,
        } => fetch_provider_picture_job(state, user_id, &provider, url.as_deref()).await,
    }
}
