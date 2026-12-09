// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod files;
mod mention;
mod nodes;
mod parse;
mod text;

pub use files::wrap_editor_content;
pub use mention::get_editor_mentions;
pub use parse::parse_editor_state;
pub use text::{get_editor_paragraphs, get_editor_text};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const ADA: &str = "3f2504e0-4f89-41d3-9a0c-0305e82c3301";
    const GRACE: &str = "9b2d7c1a-5e4f-4a6b-8c3d-1f0e2d3c4b5a";

    /// A document whose top-level blocks are the given nodes.
    fn document(blocks: Value) -> Value {
        json!({ "root": { "children": blocks } })
    }

    fn paragraph(children: Value) -> Value {
        json!({ "type": "paragraph", "children": children })
    }

    fn text(content: &str) -> Value {
        json!({ "type": "text", "text": content })
    }

    fn mention(user_id: &str, display_name: &str) -> Value {
        json!({ "type": "mention", "userId": user_id, "displayName": display_name })
    }

    /// A note as the editor stores it: a heading, a paragraph with bold text and a
    /// mention, a list of two items and an empty paragraph.
    fn note() -> Value {
        document(json!([
            {
                "type": "heading",
                "tag": "h1",
                "children": [text("Release plan")],
            },
            paragraph(json!([
                text("Prepared by "),
                { "type": "text", "text": "Ada", "format": 1 },
                text(" for "),
                mention(GRACE, "Grace"),
                text("."),
            ])),
            {
                "type": "list",
                "listType": "bullet",
                "children": [
                    {
                        "type": "listitem",
                        "children": [paragraph(json!([text("Write the notes")]))],
                    },
                    {
                        "type": "listitem",
                        "children": [paragraph(json!([
                            text("Send them to "),
                            mention(ADA, "Ada"),
                        ]))],
                    },
                ],
            },
            paragraph(json!([])),
        ]))
    }

    /// The mentions as `(user id, display name)` pairs.
    fn pairs(mentions: &[mention::Mention]) -> Vec<(&str, &str)> {
        mentions
            .iter()
            .map(|mention| (mention.user_id.as_str(), mention.display_name.as_str()))
            .collect()
    }

    #[test]
    fn a_document_is_flattened_to_one_line_per_block() {
        assert_eq!(
            get_editor_text(&note()),
            "Release plan\nPrepared by Ada for @Grace.\nWrite the notes\nSend them to @Ada"
        );
    }

    #[test]
    fn inline_nodes_do_not_break_the_line() {
        // A link has children like a list item does, but sits in the flow of a paragraph's text.
        let document = document(json!([paragraph(json!([
            text("See "),
            { "type": "link", "children": [text("the docs")] },
            text(" for more"),
        ]))]));

        assert_eq!(get_editor_text(&document), "See the docs for more");
    }

    #[test]
    fn the_paragraphs_are_the_trimmed_non_empty_lines_of_the_text() {
        assert_eq!(
            get_editor_paragraphs(&note()),
            [
                "Release plan",
                "Prepared by Ada for @Grace.",
                "Write the notes",
                "Send them to @Ada",
            ]
        );

        let padded = document(json!([
            paragraph(json!([text("  first line  ")])),
            paragraph(json!([])),
            paragraph(json!([text("third line")])),
        ]));

        assert_eq!(get_editor_paragraphs(&padded), ["first line", "third line"]);
    }

    #[test]
    fn mentions_are_listed_in_document_order_with_their_user_id_and_name() {
        assert_eq!(
            pairs(&get_editor_mentions(&note())),
            [(GRACE, "Grace"), (ADA, "Ada")]
        );
    }

    #[test]
    fn an_unknown_node_is_walked_like_any_other() {
        let document = document(json!([
            {
                "type": "callout",
                "children": [paragraph(json!([text("Inside"), mention(GRACE, "Grace")]))],
            },
            { "type": "divider" },
            paragraph(json!([text("After")])),
        ]));

        assert_eq!(get_editor_text(&document), "Inside@Grace\n\nAfter");
        assert_eq!(pairs(&get_editor_mentions(&document)), [(GRACE, "Grace")]);
    }

    #[test]
    fn malformed_nodes_are_skipped() {
        let cases = [
            (json!(null), ""),
            // no root, no children, children that aren't a list
            (json!({}), ""),
            (json!({ "root": {} }), ""),
            (json!({ "root": { "children": { "type": "paragraph" } } }), ""),
            // entries in a list of children that aren't nodes
            (document(json!(["stray", 7, null, paragraph(json!([text("Hello")]))])), "Hello"),
            // a node whose children aren't a list
            (document(json!([{ "type": "paragraph", "children": "not a list" }])), ""),
            // text and a mention's name that aren't strings
            (
                document(json!([paragraph(json!([
                    { "type": "text", "text": 7 },
                    { "type": "mention", "displayName": 7 },
                ]))])),
                "",
            ),
        ];

        for (document, expected) in cases {
            assert_eq!(get_editor_text(&document), expected, "{document}");
        }
    }

    #[test]
    fn a_mention_counts_by_its_user_id_alone() {
        // No id, only a name, an empty id, an id that isn't text and one that isn't a UUID.
        let document = document(json!([paragraph(json!([
            { "type": "mention" },
            { "type": "mention", "displayName": "Grace" },
            { "type": "mention", "userId": "" },
            { "type": "mention", "userId": 7 },
            { "type": "mention", "userId": "abc" },
            { "type": "mention", "userId": ADA },
            mention(GRACE, "Grace"),
        ]))]));

        assert_eq!(
            pairs(&get_editor_mentions(&document)),
            [(ADA, ""), (GRACE, "Grace")]
        );
    }

    #[test]
    fn a_state_is_read_from_json_or_from_a_json_encoded_string() {
        let state = document(json!([paragraph(json!([text("Hello")]))]));

        assert_eq!(parse_editor_state(&state), Some(state.clone()));
        assert_eq!(parse_editor_state(&json!(state.to_string())), Some(state));
    }

    #[test]
    fn a_missing_or_unparsable_state_gives_none() {
        for stored in [json!(null), json!(""), json!("not json"), json!("{")] {
            assert_eq!(parse_editor_state(&stored), None, "{stored}");
        }
    }
}
