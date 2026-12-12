// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Key/value settings, instance-wide or held by one user (`setting_associated_id`).
//! The schema knows nothing about individual settings; each one is a `Setting`
//! impl in `keys.rs` that fixes its key and value type.

mod get;
mod keys;
mod organisation;
mod seed;
mod update;
mod user;

pub use get::{get_setting, get_settings};
pub use keys::{
    OrganisationAuthPhotos, OrganisationDefaultTheme, OrganisationFavicon, OrganisationLogo,
    OrganisationLogoDark, OrganisationName, ProjectCreatorRole, Setting,
};
pub use organisation::{
    get_organisation_branding, get_organisation_image_variant, get_organisation_settings,
    update_organisation_settings, OrganisationBranding, OrganisationImageChange,
    OrganisationImageVariant, UpdateOrganisationData,
};
pub use seed::{apply_default_theme, ensure_project_creator_role};
pub use update::update_settings;
pub use user::{get_user_settings, update_user_settings};

pub const SETTING_PERMISSIONS: &[&str] = &["read", "update", "update-organisation"];
