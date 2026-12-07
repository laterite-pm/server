// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

/// Resolve a mime type by sniffing the file's leading bytes, falling back to the
/// client-declared type (the best signal for text formats, which have no magic
/// bytes), then to a generic binary type.
pub fn resolve_mime_type(sniff_buf: &[u8], declared_mime: Option<String>) -> String {
    infer::get(sniff_buf)
        .map(|kind| kind.mime_type().to_string())
        .or(declared_mime)
        .unwrap_or_else(|| "application/octet-stream".to_string())
}
