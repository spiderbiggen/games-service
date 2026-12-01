//! # `FieldNames` Derive Macro
//!
//! A procedural macro that generates a field names enum for Rust structs.
//!
//! ## Features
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
//! use igdb_field_derive::FieldNames;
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
//! use igdb_field_derive::FieldNames;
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
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, parse_macro_input};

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
/// # use igdb_field_derive::FieldNames;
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
            /// # use igdb_field_derive::FieldNames;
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
            /// # use igdb_field_derive::FieldNames;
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
