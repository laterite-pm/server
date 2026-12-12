// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use super::{
    get_setting,
    keys::{
        OrganisationAuthPhotos, OrganisationDefaultTheme, OrganisationFavicon, OrganisationLogo,
        OrganisationLogoDark, OrganisationName, Setting,
    },
};
use crate::{
    database::query::{col, Select},
    entities::{resources::delete_resources, users::ensure_permissions},
    storage::create_authenticated_image_urls,
    utils::error::LateriteError,
    AppState,
};

#[derive(Serialize)]
pub struct OrganisationImage {
    pub file_id: Uuid,
    /// Variant label to authenticated URL.
    pub urls: HashMap<String, String>,
}

/// Shaped like a file, so the UI can render it as one.
#[derive(Serialize)]
pub struct OrganisationAuthPhoto {
    pub file_id: Uuid,
    pub file_name: String,
    /// `None` while the photo is still being processed.
    pub media_blurhash: Option<String>,
    pub urls: HashMap<String, String>,
}

#[derive(Serialize)]
pub struct OrganisationSettings {
    pub name: Option<String>,
    pub logo: Option<OrganisationImage>,
    pub logo_dark: Option<OrganisationImage>,
    pub favicon: Option<OrganisationImage>,
    pub default_theme: Option<String>,
    pub auth_photos: Vec<OrganisationAuthPhoto>,
}

/// What the sign-in page shows before anyone is signed in. The default theme
/// is left out, as only the settings page reads it.
#[derive(Serialize)]
pub struct OrganisationBranding {
    pub name: Option<String>,
    pub logo: Option<OrganisationImage>,
    pub logo_dark: Option<OrganisationImage>,
    pub favicon: Option<OrganisationImage>,
    pub auth_photos: Vec<OrganisationAuthPhoto>,
}

pub enum OrganisationImageChange {
    Keep,
    Remove,
    /// The id of an already created `organisation` image file.
    Replace(Uuid),
}

pub struct UpdateOrganisationData {
    pub name: Option<String>,
    pub logo: OrganisationImageChange,
    pub logo_dark: OrganisationImageChange,
    pub favicon: OrganisationImageChange,
    pub default_theme: Option<String>,
    /// Ids of already created `organisation` image files.
    pub added_auth_photos: Vec<Uuid>,
    pub removed_auth_photos: Vec<Uuid>,
}

/// One stored variant of an organisation image.
#[derive(FromRow)]
pub struct OrganisationImageVariant {
    pub variant_hash: String,
    pub variant_mime_type: String,
    pub variant_width: i32,
    pub variant_height: i32,
}

#[derive(FromRow)]
struct VariantRow {
    variant_id: Uuid,
    variant_label: String,
}

/// `None` when the image has no variant with that label.
pub async fn get_organisation_image_variant(
    state: &AppState,
    file_id: Uuid,
    label: &str,
) -> Result<Option<OrganisationImageVariant>, LateriteError> {
    Select::new("media_variants", state)
        .columns([
            "variant_hash",
            "variant_mime_type",
            "variant_width",
            "variant_height",
        ])
        .filter(col("variant_media_id").eq(file_id))
        .filter(col("variant_label").eq(label.to_string()))
        .fetch_all::<OrganisationImageVariant>()
        .await
        .map(|rows| rows.into_iter().next())
}

pub async fn get_organisation_settings(
    state: &AppState,
) -> Result<OrganisationSettings, LateriteError> {
    let logo = match get_setting::<OrganisationLogo>(state).await? {
        Some(file_id) => Some(organisation_image(state, file_id).await?),
        None => None,
    };

    let logo_dark = match get_setting::<OrganisationLogoDark>(state).await? {
        Some(file_id) => Some(organisation_image(state, file_id).await?),
        None => None,
    };

    let favicon = match get_setting::<OrganisationFavicon>(state).await? {
        Some(file_id) => Some(organisation_image(state, file_id).await?),
        None => None,
    };

    let prefix = &state.config.database.table_prefix;
    let auth_photo_sql = format!(
        "SELECT file_name, media_blurhash FROM {prefix}_files \
         JOIN {prefix}_media ON media_file_id = file_id WHERE file_id = $1"
    );

    let mut auth_photos = Vec::new();
    for file_id in get_setting::<OrganisationAuthPhotos>(state).await?.unwrap_or_default() {
        let (file_name, media_blurhash) = sqlx::query_as::<_, (String, Option<String>)>(&auth_photo_sql)
            .bind(file_id)
            .fetch_one(&state.db_pool)
            .await?;

        auth_photos.push(OrganisationAuthPhoto {
            file_id,
            file_name,
            media_blurhash,
            urls: organisation_image(state, file_id).await?.urls,
        });
    }

    Ok(OrganisationSettings {
        name: get_setting::<OrganisationName>(state).await?,
        logo,
        logo_dark,
        favicon,
        default_theme: get_setting::<OrganisationDefaultTheme>(state).await?,
        auth_photos,
    })
}

pub async fn get_organisation_branding(
    state: &AppState,
) -> Result<OrganisationBranding, LateriteError> {
    let settings = get_organisation_settings(state).await?;

    Ok(OrganisationBranding {
        name: settings.name,
        logo: settings.logo,
        logo_dark: settings.logo_dark,
        favicon: settings.favicon,
        auth_photos: settings.auth_photos,
    })
}

async fn organisation_image(
    state: &AppState,
    file_id: Uuid,
) -> Result<OrganisationImage, LateriteError> {
    let variants: Vec<(String, Uuid)> = Select::new("media_variants", state)
        .columns(["variant_id", "variant_label"])
        .filter(col("variant_media_id").eq(file_id))
        // Select applies a default limit of 10.
        .limit(100)
        .fetch_all::<VariantRow>()
        .await?
        .into_iter()
        .map(|row| (row.variant_label, row.variant_id))
        .collect();

    Ok(OrganisationImage {
        file_id,
        urls: create_authenticated_image_urls(&state.auth_keys.encoding_key, file_id, &variants)?,
    })
}

/// Applies the changes in one transaction. The files of replaced or removed
/// images are deleted along with it.
pub async fn update_organisation_settings(
    state: &AppState,
    data: &UpdateOrganisationData,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[], &["settings:update-organisation"], state).await?;

    if data.name.as_ref().is_some_and(|name| name.trim().is_empty()) {
        return Err(LateriteError {
            message: format!("Setting '{}' cannot be empty", OrganisationName::KEY),
            error: "invalid-setting-value".to_string(),
        });
    }

    if let Some(default_theme) = &data.default_theme {
        OrganisationDefaultTheme::validate(state, default_theme).await?;
    }

    let previous_logo = get_setting::<OrganisationLogo>(state).await?;
    let previous_logo_dark = get_setting::<OrganisationLogoDark>(state).await?;
    let previous_favicon = get_setting::<OrganisationFavicon>(state).await?;
    let previous_auth_photos = get_setting::<OrganisationAuthPhotos>(state).await?.unwrap_or_default();

    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_settings");
    let delete_sql = format!("DELETE FROM {table} WHERE setting_key = $1 AND setting_associated_id IS NULL");
    let upsert_sql = format!(
        "INSERT INTO {table} (setting_key, setting_value) VALUES ($1, $2) \
         ON CONFLICT (setting_key) WHERE setting_associated_id IS NULL \
         DO UPDATE SET setting_value = EXCLUDED.setting_value"
    );

    let mut tx = state.db_pool.begin().await?;

    if let Some(name) = &data.name {
        sqlx::query(&upsert_sql)
            .bind(OrganisationName::KEY)
            .bind(json!(name.trim()))
            .execute(&mut *tx)
            .await?;
    }

    if let Some(default_theme) = &data.default_theme {
        sqlx::query(&upsert_sql)
            .bind(OrganisationDefaultTheme::KEY)
            .bind(json!(default_theme))
            .execute(&mut *tx)
            .await?;
    }

    let mut replaced_file_ids = Vec::new();

    for (key, previous, change) in [
        (OrganisationLogo::KEY, previous_logo, &data.logo),
        (OrganisationLogoDark::KEY, previous_logo_dark, &data.logo_dark),
        (OrganisationFavicon::KEY, previous_favicon, &data.favicon),
    ] {
        match change {
            OrganisationImageChange::Keep => continue,
            OrganisationImageChange::Remove => {
                sqlx::query(&delete_sql)
                    .bind(key)
                    .execute(&mut *tx)
                    .await?;
            }
            OrganisationImageChange::Replace(file_id) => {
                sqlx::query(&upsert_sql)
                    .bind(key)
                    .bind(json!(file_id))
                    .execute(&mut *tx)
                    .await?;
            }
        }

        if let Some(previous) = previous {
            replaced_file_ids.push(previous);
        }
    }

    if !data.added_auth_photos.is_empty() || !data.removed_auth_photos.is_empty() {
        let mut auth_photos = Vec::new();

        for file_id in previous_auth_photos {
            // Only ids that were in the setting are deleted, so a request can't delete other files.
            if data.removed_auth_photos.contains(&file_id) {
                replaced_file_ids.push(file_id);
            } else {
                auth_photos.push(file_id);
            }
        }

        auth_photos.extend(&data.added_auth_photos);

        sqlx::query(&upsert_sql)
            .bind(OrganisationAuthPhotos::KEY)
            .bind(json!(auth_photos))
            .execute(&mut *tx)
            .await?;
    }

    delete_resources(&mut tx, state, &replaced_file_ids).await?;

    tx.commit().await?;

    Ok(())
}
