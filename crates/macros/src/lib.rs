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
/// ```rust,ignore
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
/// ```rust,ignore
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

/// Implements `Table` for a struct that mirrors a database table: `NAME` from
/// `#[table("...")]`, `COLUMNS` from the field names. A field marked
/// `#[hidden]` is left out of `COLUMNS` and listed in `HIDDEN` instead, so a
/// request can never ask for it.
///
/// Only for use inside `laterite-core`, where the trait lives.
#[proc_macro_derive(Table, attributes(table, hidden))]
pub fn derive_table(item: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(item as ItemStruct);
    let ident = &ast.ident;

    let Some(table) = ast.attrs.iter().find(|a| a.path().is_ident("table")) else {
        return syn::Error::new_spanned(ident, "missing #[table(\"name\")]")
            .to_compile_error()
            .into();
    };
    let name = match table.parse_args::<syn::LitStr>() {
        Ok(name) => name,
        Err(e) => return e.to_compile_error().into(),
    };

    let mut columns = Vec::new();
    let mut hidden = Vec::new();
    for field in &ast.fields {
        let Some(field_ident) = &field.ident else {
            continue;
        };
        let column = field_ident.to_string();

        if field.attrs.iter().any(|a| a.path().is_ident("hidden")) {
            hidden.push(column);
        } else {
            columns.push(column);
        }
    }

    quote! {
        impl crate::database::tables::Table for #ident {
            const NAME: &'static str = #name;
            const COLUMNS: &'static [&'static str] = &[#(#columns),*];
            const HIDDEN: &'static [&'static str] = &[#(#hidden),*];
        }
    }
    .into()
}
