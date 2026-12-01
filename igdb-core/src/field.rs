//! Typed fields, which say what a filter may compare a field with.

use crate::push_string_literal;
use chrono::{DateTime, Utc};
use std::fmt::{self, Write as _};
use std::marker::PhantomData;
use url::Url;
use uuid::Uuid;

/// A field of the entity `Q`, holding values of the kind `K` (see [`kind`]).
///
/// `#[derive(FieldNames)]` makes one for every field of a struct.
pub struct Field<Q, K> {
    name: &'static str,
    marker: PhantomData<fn() -> (Q, K)>,
}

impl<Q, K> Field<Q, K> {
    /// Creates the field called `name`. Nothing checks that `Q` has such a field,
    /// or that it holds values of the kind `K`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    /// The name of the field in a query.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<Q, K> Clone for Field<Q, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Q, K> Copy for Field<Q, K> {}

impl<Q, K> fmt::Debug for Field<Q, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Field").field(&self.name).finish()
    }
}

/// What a field holds.
pub mod kind {
    use std::marker::PhantomData;

    /// A whole number.
    pub struct Integer;
    /// A number with decimals. IGDB rejects decimals in a query, so it's only
    /// compared with whole numbers.
    pub struct Float;
    /// True or false.
    pub struct Bool;
    /// Text.
    pub struct Text;
    /// A point in time, which queries compare as a Unix timestamp.
    pub struct Timestamp;
    /// The ID of an entity, with `T` as its Rust type.
    pub struct Id<T>(PhantomData<T>);
    /// Any number of values of the kind `K`.
    pub struct List<K>(PhantomData<K>);
}

use kind::{Bool, Float, Id, Integer, List, Text, Timestamp};

/// The Rust type of a model field, which decides the field's kind. A struct that
/// derives `FieldNames` needs this for the type of each of its fields.
pub trait FieldType {
    /// One of the types in [`kind`].
    type Kind;
}

macro_rules! field_types {
    ($kind:ty: $($rust:ty),+) => {
        $(impl FieldType for $rust {
            type Kind = $kind;
        })+
    };
}

field_types!(Integer: i32, i64, u32, u64);
field_types!(Float: f32, f64);
field_types!(Bool: bool);
field_types!(Text: String, Box<str>, Url, Uuid);
field_types!(Timestamp: DateTime<Utc>);

impl<T: FieldType> FieldType for Option<T> {
    type Kind = T::Kind;
}

impl<T: FieldType> FieldType for Vec<T> {
    type Kind = List<T::Kind>;
}

/// Kinds that hold a single value, which can be tested for equality.
pub trait Scalar {}

/// Kinds whose values can be compared with `<` and `>`.
pub trait Ordered: Scalar {}

/// Kinds that can be matched against several values.
pub trait Elements {
    /// The kind of each of those values.
    type Element;
}

macro_rules! scalar_kinds {
    ($($kind:ident $(<$id:ident>)?),+) => {
        $(
            impl$(<$id>)? Scalar for $kind$(<$id>)? {}

            impl$(<$id>)? Elements for $kind$(<$id>)? {
                type Element = Self;
            }
        )+
    };
}

scalar_kinds!(Integer, Float, Bool, Text, Timestamp, Id<T>);

impl<K> Elements for List<K> {
    type Element = K;
}

impl Ordered for Integer {}
impl Ordered for Float {}
impl Ordered for Timestamp {}
impl<T> Ordered for Id<T> {}

/// A value that a field of the kind `K` can be compared with.
pub trait Operand<K> {
    /// Appends the value to `query`, as Apicalypse writes it.
    fn push_to(self, query: &mut String);
}

macro_rules! displayed_operands {
    ($kind:ty: $($rust:ty),+) => {
        $(impl Operand<$kind> for $rust {
            fn push_to(self, query: &mut String) {
                // Writing to a string can't fail.
                let _ = write!(query, "{self}");
            }
        })+
    };
}

displayed_operands!(Integer: i32, i64, u32, u64);
displayed_operands!(Float: i32, i64, u32, u64);
displayed_operands!(Bool: bool);

/// IDs can be given as plain numbers, besides their own type.
impl<T> Operand<Id<T>> for u32 {
    fn push_to(self, query: &mut String) {
        let _ = write!(query, "{self}");
    }
}

/// Lets numbers without a suffix, such as `[0, 4]`, be used as IDs.
impl<T> Operand<Id<T>> for i32 {
    fn push_to(self, query: &mut String) {
        let _ = write!(query, "{self}");
    }
}

impl Operand<Text> for &str {
    fn push_to(self, query: &mut String) {
        push_string_literal(query, self);
    }
}

impl Operand<Text> for &String {
    fn push_to(self, query: &mut String) {
        push_string_literal(query, self);
    }
}

impl Operand<Text> for String {
    fn push_to(self, query: &mut String) {
        push_string_literal(query, &self);
    }
}

impl Operand<Timestamp> for DateTime<Utc> {
    fn push_to(self, query: &mut String) {
        let _ = write!(query, "{}", self.timestamp());
    }
}
