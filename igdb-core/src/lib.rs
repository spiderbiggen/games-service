use std::hash::Hash;

pub trait Field: Hash + Eq + Copy {
    fn as_str(&self) -> &'static str;
}

pub trait QueryFields {
    type Fields: Field;

    #[must_use]
    fn core_fields() -> &'static [Self::Fields];
}
