//! # Derive macros for the IGDB models
//!
//! - [`SparseDebug`] implements `Debug` without the fields that have no value.
//! - [`FieldNames`] generates a field names enum for Rust structs, described below.
//!
//! ## `FieldNames` features
//!
//! - Generates a companion enum with variants for each struct field
//! - Each field also has a constant, an `igdb_core::Field` typed by the struct
//!   and by the field's type, for use in filters
//! - Preserves exact field names (no case conversion for constants)
//! - Handles raw identifiers (e.g., `r#type` is named `type`)
//! - Provides helper methods `names()` and `has_field()` on the enum
//! - Provides `as_str()` method to convert enum variants to field name strings
//!
//! ## Usage
//!
//! ```rust
//! use igdb_derive::FieldNames;
//!
//! #[derive(FieldNames)]
//! struct User {
//!     id: u64,
//!     name: String,
//!     email: String,
//! }
//!
//! // Access field name constants
//! # fn main() {
//! assert_eq!(UserFields::id.name(), "id");
//! assert_eq!(UserFields::name.name(), "name");
//!
//! // Get all field names
//! assert_eq!(UserFields::names(), &["id", "name", "email"]);
//!
//! // Check if a field exists
//! assert!(UserFields::has_field("email"));
//! assert!(!UserFields::has_field("phone"));
//! # }
//! ```
//!
//! ## Raw Identifiers
//!
//! The macro properly handles Rust raw identifiers:
//!
//! ```rust
//! use igdb_derive::FieldNames;
//!
//! #[derive(FieldNames)]
//! struct Example {
//!     r#type: String,   // Raw identifier for keyword "type"
//!     r#match: bool,    // Raw identifier for keyword "match"
//! }
//!
//! # fn main() {
//! // Constants use the actual identifier name
//! assert_eq!(ExampleFields::r#type.name(), "type");
//! assert_eq!(ExampleFields::r#match.name(), "match");
//!
//! // Enum variants use the actual identifier name without the r# prefix
//! assert_eq!(ExampleFields::Type.as_str(), "type");
//! assert_eq!(ExampleFields::Match.as_str(), "match");
//!
//! // has_field() uses the actual name (without r# prefix)
//! assert!(ExampleFields::has_field("type"));
//! assert!(ExampleFields::has_field("match"));
//! # }
//! ```
//!
//! ## Limitations
//!
//! - Only works with structs that have named fields
//! - Tuple structs and enums are not supported
//! - Field names must be valid Rust identifiers
//! - Every field's type must implement `igdb_core::FieldType`
//!

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Field, Fields, Type, parse_macro_input};

/// Derives field name constants for a struct.
///
/// This macro generates:
/// - A `{StructName}Fields` enum with `PascalCase` variants for each field
/// - A `pub const` on the enum for each field: an `igdb_core::Field` typed by the
///   struct and the field's type
/// - An `as_str()` method to convert enum variants to their field name strings
/// - A `names()` method returning all field names as a slice
/// - A `has_field(field_name: &str)` method to check field existence
///
/// # Example
///
/// ```rust
/// # use igdb_derive::FieldNames;
/// #[derive(FieldNames)]
/// struct Point {
///     x: f64,
///     y: f64,
/// }
///
/// # fn main() {
/// assert_eq!(PointFields::x.name(), "x");
/// assert_eq!(PointFields::y.name(), "y");
/// assert_eq!(PointFields::X.as_str(), "x");
/// assert_eq!(PointFields::Y.as_str(), "y");
/// assert_eq!(PointFields::names(), &["x", "y"]);
/// # }
/// ```
#[proc_macro_derive(FieldNames)]
pub fn derive_field_names(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let struct_name = &input.ident;
    let enum_name = format_ident!("{struct_name}Fields");

    let fields = match input.data {
        Data::Struct(data) => match data.fields {
            Fields::Named(fields_named) => fields_named.named,
            _ => panic!("FieldNames can only be derived for structs with named fields"),
        },
        _ => panic!("FieldNames can only be derived for structs"),
    };

    let field_count = fields.len();
    let mut constants = Vec::with_capacity(field_count);
    let mut field_names = Vec::with_capacity(field_count);
    let mut enum_names = Vec::with_capacity(field_count);
    let mut enum_consts = Vec::with_capacity(field_count);

    for field in &fields {
        let field_name = field.ident.as_ref().unwrap();
        let field_name_str = field_name.to_string();

        // For raw identifiers, strip the "r#" prefix to get the actual name
        let const_value = if let Some(stripped) = field_name_str.strip_prefix("r#") {
            stripped
        } else {
            &field_name_str
        };

        let const_ident = field_name.clone();
        let field_type = &field.ty;

        constants.push(quote! {
            #[doc = concat!("The field `", #const_value, "`, typed for use in filters")]
            #[allow(non_upper_case_globals)]
            pub const #const_ident: ::igdb_core::Field<
                #struct_name,
                <#field_type as ::igdb_core::FieldType>::Kind,
            > = ::igdb_core::Field::new(#const_value);
        });

        // TODO allow renaming via field arg like serde
        let enum_ident = format_ident!("{}", to_pascal_case(const_value));
        enum_consts.push(quote! {
           #enum_name::#enum_ident => #const_value
        });
        enum_names.push(enum_ident);

        // Store the actual field name (without r# prefix for raw identifiers)
        field_names.push(const_value.to_string());
    }

    let output = quote! {
        // ===================================================================
        // MAIN ENUM IMPLEMENTATION WITH FIELD CONSTANTS
        // ===================================================================
        #[derive(Debug, Copy, Clone, Hash, Eq, PartialEq)]
        pub enum #enum_name {
            #(#enum_names),*
        }

        impl #enum_name {
            #(#constants)*

            pub const fn as_str(&self) -> &'static str {
                match self {
                    #(#enum_consts),*
                }
            }

            /// Returns all field names as a slice.
            ///
            /// # Examples
            ///
            /// ```
            /// # use igdb_derive::FieldNames;
            /// #[derive(FieldNames)]
            /// struct Example { field1: i32, field2: i32 }
            ///
            /// # fn main() {
            /// assert_eq!(ExampleFields::names(), &["field1", "field2"]);
            /// # }
            /// ```
            pub const fn names() -> &'static [&'static str] {
                &[#(#field_names),*]
            }

            /// Checks if a field exists by name.
            ///
            /// # Arguments
            ///
            /// * `field_name` - The name of the field to check (case-sensitive)
            ///
            /// # Examples
            ///
            /// ```
            /// # use igdb_derive::FieldNames;
            /// #[derive(FieldNames)]
            /// struct Example { name: String }
            ///
            /// # fn main() {
            /// assert!(ExampleFields::has_field("name"));
            /// assert!(!ExampleFields::has_field("nonexistent"));
            /// # }
            /// ```
            ///
            /// # Note
            ///
            /// For fields defined with raw identifiers (e.g., `r#type`),
            /// use the actual identifier name without the `r#` prefix.
            pub fn has_field(field_name: &str) -> bool {
                Self::names().iter().any(|&name| name == field_name)
            }
        }

        impl ::igdb_core::AsStr for #enum_name {
            #[inline]
            fn as_str(&self) -> &'static str {
                self.as_str()
            }
        }
    };

    output.into()
}

/// Derives `Debug` for a struct so that it leaves out the fields that have no value.
///
/// For a field of type
/// - `Option<T>`, the output has the field's value without the `Some`, or nothing
///   for `None`;
/// - `Vec<T>`, the output has the field, or nothing if it is empty;
/// - any other type, the output always has the field.
///
/// The type is recognised by the last segment of its path, so an alias of `Option`
/// or `Vec` counts as any other type. Raw identifiers print without the `r#`.
///
/// A field with `#[sparse_debug(as_str)]` prints the result of its `as_str()`
/// (also on the value inside an `Option`), which is a much shorter output than
/// the `Debug` of types such as `url::Url`.
///
/// # Example
///
/// ```rust
/// # use igdb_derive::SparseDebug;
/// #[derive(SparseDebug)]
/// struct Game {
///     id: u32,
///     name: Option<String>,
///     summary: Option<String>,
///     genres: Vec<u32>,
///     themes: Vec<u32>,
/// }
///
/// # fn main() {
/// let game = Game {
///     id: 7,
///     name: Some("Doom".to_owned()),
///     summary: None,
///     genres: vec![5, 12],
///     themes: vec![],
/// };
/// assert_eq!(format!("{game:?}"), r#"Game { id: 7, name: "Doom", genres: [5, 12] }"#);
/// # }
/// ```
///
/// It only works for structs with named fields, and the only attribute is `as_str`:
///
/// ```compile_fail
/// # use igdb_derive::SparseDebug;
/// #[derive(SparseDebug)]
/// enum Kind {
///     A,
/// }
/// ```
///
/// ```compile_fail
/// # use igdb_derive::SparseDebug;
/// #[derive(SparseDebug)]
/// struct Pair(u8, u8);
/// ```
///
/// ```compile_fail
/// # use igdb_derive::SparseDebug;
/// #[derive(SparseDebug)]
/// struct Named {
///     #[sparse_debug(hidden)]
///     name: u8,
/// }
/// ```
#[proc_macro_derive(SparseDebug, attributes(sparse_debug))]
pub fn derive_sparse_debug(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    sparse_debug(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn sparse_debug(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let name = &input.ident;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            name,
            "SparseDebug can only be derived for structs",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            name,
            "SparseDebug can only be derived for structs with named fields",
        ));
    };

    let mut statements = Vec::with_capacity(fields.named.len());
    for field in &fields.named {
        let ident = field.ident.as_ref().expect("the fields are named");
        let label = ident.to_string();
        let label = label.strip_prefix("r#").unwrap_or(&label);
        // What is printed for a value that is a reference to the field's type.
        let shown = if has_as_str(field)? {
            quote! { &value.as_str() }
        } else {
            quote! { value }
        };
        statements.push(match last_segment(&field.ty).as_deref() {
            Some("Option") => quote! {
                if let ::core::option::Option::Some(value) = &self.#ident {
                    debug.field(#label, #shown);
                }
            },
            Some("Vec") => quote! {
                if !self.#ident.is_empty() {
                    debug.field(#label, &self.#ident);
                }
            },
            _ => quote! {
                let value = &self.#ident;
                debug.field(#label, #shown);
            },
        });
    }

    // Like the standard derive, which needs every type parameter to be `Debug`.
    let mut generics = input.generics.clone();
    for parameter in generics.type_params_mut() {
        parameter.bounds.push(syn::parse_quote!(::core::fmt::Debug));
    }
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let name_label = name.to_string();
    Ok(quote! {
        impl #impl_generics ::core::fmt::Debug for #name #type_generics #where_clause {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                let mut debug = f.debug_struct(#name_label);
                #(#statements)*
                debug.finish()
            }
        }
    })
}

/// Whether the field has `#[sparse_debug(as_str)]`.
fn has_as_str(field: &Field) -> syn::Result<bool> {
    let mut as_str = false;
    for attribute in &field.attrs {
        if !attribute.path().is_ident("sparse_debug") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("as_str") {
                as_str = true;
                Ok(())
            } else {
                Err(meta.error("expected `as_str`"))
            }
        })?;
    }
    Ok(as_str)
}

/// The name of the last segment of the path of `ty`, such as `Option` for `Option<u32>`.
fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

fn to_pascal_case(snake_case: &str) -> String {
    assert!(!snake_case.as_bytes().iter().any(u8::is_ascii_whitespace));
    let mut pascal_case = String::new();
    for part in snake_case.split(&['_', '-']) {
        pascal_case.push_str(capitalize_first_letter(part).as_str());
    }
    pascal_case
}

fn capitalize_first_letter(s: &str) -> String {
    s[0..1].to_uppercase() + &s[1..]
}
