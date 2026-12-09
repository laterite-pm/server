// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

/// `text` cut to at most `max` characters on a word boundary, with an ellipsis when shortened.
pub fn excerpt(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }

    let cut: String = text.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end())
}

/// Background and text colour of a user's avatar, matching `getUserColor` in the UI.
pub fn avatar_colors(user_id: &str) -> (&'static str, &'static str) {
    const COLORS: [(&str, &str); 6] = [
        ("#cee4d9", "#248f4b"),
        ("#f8e8d1", "#f8a425"),
        ("#f5d0dd", "#eb2d63"),
        ("#c9e6f6", "#0c9cdf"),
        ("#e2d5f5", "#8a46d8"),
        ("#f8ebcb", "#f9b406"),
    ];

    let hash = user_id
        .encode_utf16()
        .fold(5381i32, |hash, unit| hash.wrapping_mul(33) ^ unit as i32);
    COLORS[(hash as u32 % COLORS.len() as u32) as usize]
}
