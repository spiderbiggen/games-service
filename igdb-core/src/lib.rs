//! Traits and types shared by the IGDB models and the client.

pub mod field;

pub use field::{Elements, Field, FieldType, Operand, Ordered, Scalar, kind};

pub trait AsStr {
    fn as_str(&self) -> &'static str;
}

pub trait QueryFields {
    type Field: AsStr;

    #[must_use]
    fn core_fields() -> &'static [Self::Field];
}

/// Appends `text` to `query` as a quoted Apicalypse string. Backslashes and double
/// quotes are escaped, so that the text can't end the string early.
pub fn push_string_literal(query: &mut String, text: &str) {
    query.push('"');
    for character in text.chars() {
        if matches!(character, '"' | '\\') {
            query.push('\\');
        }
        query.push(character);
    }
    query.push('"');
}
