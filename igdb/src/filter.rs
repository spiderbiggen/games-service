use igdb_core::AsStr;
use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;

/// Zero-alloc wrapper for dot-notation field paths used in Apicalypse queries.
pub struct FieldPath(Cow<'static, str>);

impl FieldPath {
    /// Creates a `FieldPath` from a single field reference without allocating.
    pub fn from_field(field: &impl AsStr) -> Self {
        Self(Cow::Borrowed(field.as_str()))
    }

    /// Creates a `FieldPath` joining `parent` and a static `child` segment.
    pub fn nested(parent: &impl AsStr, child: &'static str) -> Self {
        let mut s = String::with_capacity(parent.as_str().len() + 1 + child.len());
        s.push_str(parent.as_str());
        s.push('.');
        s.push_str(child);
        Self(Cow::Owned(s))
    }

    /// Extends this path with an additional static segment.
    #[must_use]
    pub fn then(self, segment: &'static str) -> Self {
        let prev = self.0;
        let mut s = String::with_capacity(prev.len() + 1 + segment.len());
        s.push_str(&prev);
        s.push('.');
        s.push_str(segment);
        Self(Cow::Owned(s))
    }

    /// Returns the path as a `&str`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes this path and returns the inner `Cow`.
    #[must_use]
    pub fn into_cow(self) -> Cow<'static, str> {
        self.0
    }
}

impl<F: AsStr> From<&F> for FieldPath {
    fn from(field: &F) -> Self {
        Self::from_field(field)
    }
}

/// Right-hand side of an Apicalypse comparison.
pub enum FilterValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
}

impl fmt::Display for FilterValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(n) => write!(f, "{n}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Null => f.write_str("null"),
        }
    }
}

impl From<u32> for FilterValue {
    fn from(v: u32) -> Self {
        Self::Int(i64::from(v))
    }
}

impl From<u64> for FilterValue {
    fn from(v: u64) -> Self {
        #[allow(clippy::cast_possible_wrap)]
        Self::Int(v as i64)
    }
}

impl From<i64> for FilterValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<f64> for FilterValue {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

impl From<bool> for FilterValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

/// Internal node kind of a `Filter` expression tree.
enum FilterNode<Q> {
    Leaf(Box<str>),
    And(Vec<Filter<Q>>),
    Or(Vec<Filter<Q>>),
    Not(Box<Filter<Q>>),
}

/// A composable Apicalypse filter expression.
pub struct Filter<Q> {
    node: FilterNode<Q>,
    _phantom: PhantomData<fn() -> Q>,
}

impl<Q> Filter<Q> {
    fn leaf(expr: String) -> Self {
        Self {
            node: FilterNode::Leaf(expr.into_boxed_str()),
            _phantom: PhantomData,
        }
    }

    /// Combines two filters with `&`, flattening adjacent AND nodes.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        let mut children = match self.node {
            FilterNode::And(v) => v,
            other_node => vec![Self {
                node: other_node,
                _phantom: PhantomData,
            }],
        };
        match other.node {
            FilterNode::And(v) => children.extend(v),
            other_node => children.push(Self {
                node: other_node,
                _phantom: PhantomData,
            }),
        }
        Self {
            node: FilterNode::And(children),
            _phantom: PhantomData,
        }
    }

    /// Combines two filters with `|`, flattening adjacent OR nodes.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        let mut children = match self.node {
            FilterNode::Or(v) => v,
            other_node => vec![Self {
                node: other_node,
                _phantom: PhantomData,
            }],
        };
        match other.node {
            FilterNode::Or(v) => children.extend(v),
            other_node => children.push(Self {
                node: other_node,
                _phantom: PhantomData,
            }),
        }
        Self {
            node: FilterNode::Or(children),
            _phantom: PhantomData,
        }
    }

    /// Renders the filter to an Apicalypse string (without the leading `where `).
    #[must_use]
    pub fn render(&self) -> Box<str> {
        let mut out = String::new();
        self.render_into(&mut out, false);
        out.into_boxed_str()
    }

    fn render_into(&self, out: &mut String, parent_is_and: bool) {
        match &self.node {
            FilterNode::Leaf(s) => out.push_str(s),
            FilterNode::Not(inner) => {
                out.push_str("!(");
                inner.render_into(out, false);
                out.push(')');
            }
            FilterNode::And(children) => {
                for (i, child) in children.iter().enumerate() {
                    if i != 0 {
                        out.push_str(" & ");
                    }
                    child.render_into(out, true);
                }
            }
            FilterNode::Or(children) => {
                // Wrap in parens when this OR is a direct child of an AND.
                if parent_is_and {
                    out.push('(');
                }
                for (i, child) in children.iter().enumerate() {
                    if i != 0 {
                        out.push_str(" | ");
                    }
                    child.render_into(out, false);
                }
                if parent_is_and {
                    out.push(')');
                }
            }
        }
    }
}

/// Wraps `self` in logical NOT, emitting `!(…)` in Apicalypse.
impl<Q> std::ops::Not for Filter<Q> {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self {
            node: FilterNode::Not(Box::new(self)),
            _phantom: PhantomData,
        }
    }
}

/// Factory for individual filter conditions.
pub struct Condition<Q> {
    _phantom: PhantomData<fn() -> Q>,
}

impl<Q> Condition<Q> {
    fn scalar(field: impl Into<FieldPath>, op: &str, value: impl Into<FilterValue>) -> Filter<Q> {
        Filter::leaf(format!("{} {} {}", field.into().as_str(), op, value.into()))
    }

    fn collection(
        field: impl Into<FieldPath>,
        op: &str,
        open: char,
        close: char,
        values: impl IntoIterator<Item: Into<FilterValue>>,
    ) -> Filter<Q> {
        let path = field.into();
        let mut expr = format!("{} {} {}", path.as_str(), op, open);
        for (i, v) in values.into_iter().enumerate() {
            if i != 0 {
                expr.push(',');
            }
            expr.push_str(&v.into().to_string());
        }
        expr.push(close);
        Filter::leaf(expr)
    }

    /// `field = value`
    pub fn eq(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, "=", value)
    }

    /// `field != value`
    pub fn ne(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, "!=", value)
    }

    /// `field > value`
    pub fn gt(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, ">", value)
    }

    /// `field >= value`
    pub fn gte(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, ">=", value)
    }

    /// `field < value`
    pub fn lt(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, "<", value)
    }

    /// `field <= value`
    pub fn lte(field: impl Into<FieldPath>, value: impl Into<FilterValue>) -> Filter<Q> {
        Self::scalar(field, "<=", value)
    }

    /// `field = null`
    pub fn is_null(field: impl Into<FieldPath>) -> Filter<Q> {
        Self::eq(field, FilterValue::Null)
    }

    /// `field != null`
    pub fn is_not_null(field: impl Into<FieldPath>) -> Filter<Q> {
        Self::ne(field, FilterValue::Null)
    }

    /// `field = true`
    pub fn is_true(field: impl Into<FieldPath>) -> Filter<Q> {
        Self::eq(field, FilterValue::Bool(true))
    }

    /// `field = false`
    pub fn is_false(field: impl Into<FieldPath>) -> Filter<Q> {
        Self::eq(field, FilterValue::Bool(false))
    }

    /// `field = (v1,v2,…)` — contains at least one of these values
    pub fn any_of(
        field: impl Into<FieldPath>,
        values: impl IntoIterator<Item: Into<FilterValue>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '(', ')', values)
    }

    /// `field = [v1,v2,…]` — contains all of these values
    pub fn all_of(
        field: impl Into<FieldPath>,
        values: impl IntoIterator<Item: Into<FilterValue>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '[', ']', values)
    }

    /// `field = {v1,v2,…}` — contains exactly these values
    pub fn exclusive(
        field: impl Into<FieldPath>,
        values: impl IntoIterator<Item: Into<FilterValue>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '{', '}', values)
    }

    /// `field != (v1,v2,…)` — does not contain any of these values
    pub fn none_of(
        field: impl Into<FieldPath>,
        values: impl IntoIterator<Item: Into<FilterValue>>,
    ) -> Filter<Q> {
        Self::collection(field, "!=", '(', ')', values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use igdb_types::{Game, GameFields};
    use std::ops::Not;

    #[test]
    fn filter_eq_int() {
        let f = Condition::<Game>::eq(&GameFields::Id, 55u32);
        assert_eq!(&*f.render(), "id = 55");
    }

    #[test]
    fn filter_lt() {
        let f = Condition::<Game>::lt(&GameFields::FirstReleaseDate, 1_234_567_890_i64);
        assert_eq!(&*f.render(), "first_release_date < 1234567890");
    }

    #[test]
    fn filter_is_null() {
        let f = Condition::<Game>::is_null(&GameFields::VersionParent);
        assert_eq!(&*f.render(), "version_parent = null");
    }

    #[test]
    fn filter_is_not_null() {
        let f = Condition::<Game>::is_not_null(&GameFields::VersionParent);
        assert_eq!(&*f.render(), "version_parent != null");
    }

    #[test]
    fn filter_any_of() {
        let f = Condition::<Game>::any_of(&GameFields::GameType, [0u32, 4, 8, 9]);
        assert_eq!(&*f.render(), "game_type = (0,4,8,9)");
    }

    #[test]
    fn filter_all_of() {
        let f = Condition::<Game>::all_of(&GameFields::Genres, [1u32, 2, 3]);
        assert_eq!(&*f.render(), "genres = [1,2,3]");
    }

    #[test]
    fn filter_exclusive() {
        let f = Condition::<Game>::exclusive(&GameFields::Genres, [1u32, 2]);
        assert_eq!(&*f.render(), "genres = {1,2}");
    }

    #[test]
    fn filter_none_of() {
        let f = Condition::<Game>::none_of(&GameFields::Genres, [1u32, 2, 3]);
        assert_eq!(&*f.render(), "genres != (1,2,3)");
    }

    #[test]
    fn filter_and_chain() {
        let a = Condition::<Game>::eq(&GameFields::Id, 1u32);
        let b = Condition::<Game>::eq(&GameFields::Id, 2u32);
        let c = Condition::<Game>::eq(&GameFields::Id, 3u32);
        let f = a.and(b).and(c);
        assert_eq!(&*f.render(), "id = 1 & id = 2 & id = 3");
    }

    #[test]
    fn filter_or_chain() {
        let a = Condition::<Game>::eq(&GameFields::Id, 1u32);
        let b = Condition::<Game>::eq(&GameFields::Id, 2u32);
        let c = Condition::<Game>::eq(&GameFields::Id, 3u32);
        let f = a.or(b).or(c);
        assert_eq!(&*f.render(), "id = 1 | id = 2 | id = 3");
    }

    #[test]
    fn filter_or_inside_and() {
        let a = Condition::<Game>::eq(&GameFields::Id, 1u32);
        let b = Condition::<Game>::eq(&GameFields::Id, 2u32);
        let c = Condition::<Game>::eq(&GameFields::Id, 3u32);
        // (a | b).and(c) => "(a | b) & c"
        let f = a.or(b).and(c);
        assert_eq!(&*f.render(), "(id = 1 | id = 2) & id = 3");
    }

    #[test]
    fn filter_and_inside_or() {
        let a = Condition::<Game>::eq(&GameFields::Id, 1u32);
        let b = Condition::<Game>::eq(&GameFields::Id, 2u32);
        let c = Condition::<Game>::eq(&GameFields::Id, 3u32);
        // (a & b).or(c) => "a & b | c" (no extra parens needed)
        let f = a.and(b).or(c);
        assert_eq!(&*f.render(), "id = 1 & id = 2 | id = 3");
    }

    #[test]
    fn filter_not() {
        let a = Condition::<Game>::eq(&GameFields::Id, 1u32);
        let f = a.not();
        assert_eq!(&*f.render(), "!(id = 1)");
    }

    #[test]
    fn field_path_nested() {
        let path = FieldPath::nested(&GameFields::Cover, "image_id");
        assert_eq!(path.as_str(), "cover.image_id");
    }

    #[test]
    fn field_path_then() {
        let path = FieldPath::from_field(&GameFields::Cover)
            .then("image_id")
            .then("url");
        assert_eq!(path.as_str(), "cover.image_id.url");
    }

    #[test]
    fn filter_eq_i64() {
        let f = Condition::<Game>::eq(&GameFields::Id, 42_i64);
        assert_eq!(&*f.render(), "id = 42");
    }
}
