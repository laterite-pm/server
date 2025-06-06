// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, ItemStruct};

/// A procedural macro that adds attributes to `Option<T>` fields in a struct
/// to simplify serialization and database handling.
///
/// # Added Attributes
/// - `#[serde(skip_serializing_if = "Option::is_none")]`: Skips serialization
///   of `Option<T>` fields if they are `None`.
/// - `#[sqlx(default)]`: Sets `Option<T>` fields to default (`None`) in `sqlx`
///   database interactions.
///
/// # Usage
/// Apply the `#[optional_fields]` attribute to a struct. The macro will
/// automatically add the above attributes to all `Option<T>` fields.
///
/// ```rust
/// use your_crate::optional_fields;
///
/// #[optional_fields]
/// struct MyStruct {
///     id: i32,
///     name: Option<String>,
///     age: Option<u32>,
/// }
/// ```
///
/// Transformed into:
///
/// ```rust
/// struct MyStruct {
///     id: i32,
///     #[serde(skip_serializing_if = "Option::is_none")]
///     #[sqlx(default)]
///     name: Option<String>,
///     #[serde(skip_serializing_if = "Option::is_none")]
///     #[sqlx(default)]
///     age: Option<u32>,
/// }
/// ```
///
/// # Parameters
/// - `_attr: TokenStream`: Unused
/// - `item: TokenStream`: The struct to process.
///
/// # Notes
/// - Only modifies `Option<T>` fields.
/// - Uses `syn` for parsing and `quote` for code generation.
#[proc_macro_attribute]
pub fn optional_fields(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut ast = parse_macro_input!(item as ItemStruct);

    for field in ast.fields.iter_mut() {
        // only apply to `Option<…>` fields
        if let syn::Type::Path(p) = &field.ty {
            if p.path.segments.last().unwrap().ident == "Option" {
                let serde_attr = syn::parse_quote! {
                    #[serde(skip_serializing_if = "Option::is_none")]
                };
                let sqlx_attr = syn::parse_quote! {
                    #[sqlx(default)]
                };
                field.attrs.push(serde_attr);
                field.attrs.push(sqlx_attr);
            }
        }
    }

    quote!(#ast).into()
}
