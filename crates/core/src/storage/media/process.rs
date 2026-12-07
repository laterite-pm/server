// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use core::fmt;

use image::{DynamicImage, GenericImageView};
use serde::{Deserialize, Serialize};

use crate::utils::error::LateriteError;

/// WebP encode quality (0-100) used for generated variants.
const VARIANT_QUALITY: f32 = 80.0;

/// Resized variants to generate, as `(label, max longest-edge in px)`.
/// The image is scaled to fit within a `max x max` box, preserving aspect
/// ratio and never upscaling.
const VARIANT_SIZES: [(&str, u32); 4] = [("thumb", 150), ("sm", 480), ("md", 1024), ("lg", 1920)];

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum MediaVariantSize {
    Thumb,
    Sm,
    Md,
    Lg,
}

impl fmt::Display for MediaVariantSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            MediaVariantSize::Thumb => "thumb",
            MediaVariantSize::Sm => "sm",
            MediaVariantSize::Md => "md",
            MediaVariantSize::Lg => "lg",
        };
        f.write_str(s)
    }
}

/// A single resized, WebP-encoded image variant.
#[derive(Debug)]
pub struct GeneratedVariant {
    pub label: &'static str,
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub mime_type: String,
    pub quality: i32,
}

/// Number of blurhash components on the x/y axes — controls the detail of the
/// generated placeholder.
const BLURHASH_COMPONENTS_X: u32 = 4;
const BLURHASH_COMPONENTS_Y: u32 = 3;

/// The result of processing an uploaded image: a blurhash placeholder plus the
/// generated WebP variants (thumb, sm, md, lg).
#[derive(Debug)]
pub struct ProcessedImage {
    pub blurhash: String,
    pub variants: Vec<GeneratedVariant>,
}

/// Decode an image from raw bytes and produce a blurhash and the resized WebP
/// variants.
pub fn process_image(bytes: &[u8]) -> Result<ProcessedImage, LateriteError> {
    let image = image::load_from_memory(bytes).map_err(|e| LateriteError {
        message: format!("Failed to decode image: {e}"),
        error: "image-decode-error".to_string(),
    })?;

    let blurhash = generate_blurhash(&image)?;

    let variants = VARIANT_SIZES
        .iter()
        .map(|(label, max)| encode_variant(&image, label, *max))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ProcessedImage {
        blurhash,
        variants,
    })
}

/// Generate a blurhash placeholder string for `image`.
///
/// The image is first scaled down (blurhash only encodes a few low-frequency
/// components, so a large input wastes work without improving the result).
fn generate_blurhash(image: &DynamicImage) -> Result<String, LateriteError> {
    let small = image.resize(64, 64, image::imageops::FilterType::Triangle);
    let (width, height) = small.dimensions();
    let rgba = small.to_rgba8();

    blurhash::encode(
        BLURHASH_COMPONENTS_X,
        BLURHASH_COMPONENTS_Y,
        width,
        height,
        rgba.as_raw(),
    )
    .map_err(|e| LateriteError {
        message: format!("Failed to generate blurhash: {e}"),
        error: "blurhash-error".to_string(),
    })
}

/// Resize `image` to fit within `max x max` (never upscaling) and encode the
/// result as WebP.
fn encode_variant(
    image: &DynamicImage,
    label: &'static str,
    max: u32,
) -> Result<GeneratedVariant, LateriteError> {
    let (width, height) = image.dimensions();

    let resized = if width > max || height > max {
        image.resize(max, max, image::imageops::FilterType::Lanczos3)
    } else {
        image.clone()
    };

    let (out_width, out_height) = resized.dimensions();
    let bytes = encode_webp(&resized, VARIANT_QUALITY)?;

    Ok(GeneratedVariant {
        label,
        bytes,
        width: out_width as i32,
        height: out_height as i32,
        mime_type: "image/webp".to_string(),
        quality: VARIANT_QUALITY as i32,
    })
}

/// Encode a [`DynamicImage`] to lossy WebP at the given quality, preserving an
/// alpha channel when present.
fn encode_webp(image: &DynamicImage, quality: f32) -> Result<Vec<u8>, LateriteError> {
    let (width, height) = image.dimensions();

    // The encoder borrows the pixel buffer, so it must outlive the encode call.
    let bytes = if image.color().has_alpha() {
        let buffer = image.to_rgba8();
        webp::Encoder::from_rgba(buffer.as_raw(), width, height)
            .encode(quality)
            .to_vec()
    } else {
        let buffer = image.to_rgb8();
        webp::Encoder::from_rgb(buffer.as_raw(), width, height)
            .encode(quality)
            .to_vec()
    };

    Ok(bytes)
}
