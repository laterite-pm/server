// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Renders plain-text paragraphs as escaped `<p>` elements with inline spacing,
/// suitable for a `raw` template value.
pub fn paragraphs_html(paragraphs: &[String]) -> String {
    let last = paragraphs.len().saturating_sub(1);
    paragraphs
        .iter()
        .enumerate()
        .map(|(i, paragraph)| {
            let margin = if i == last { "0" } else { "0 0 8px" };
            format!(
                "<p style=\"margin: {margin};\">{}</p>",
                escape_html(paragraph)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
