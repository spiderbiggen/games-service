pub trait AsStr {
    fn as_str(&self) -> &'static str;
}

pub trait QueryFields {
    type Field: AsStr;

    #[must_use]
    fn core_fields() -> &'static [Self::Field];
}
