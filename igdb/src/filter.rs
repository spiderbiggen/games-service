use igdb_core::kind::{Bool, List, Text};
use igdb_core::{AsStr, Elements, Field, Operand, Ordered, Scalar, push_string_literal};
use std::borrow::Cow;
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
    fn new(node: FilterNode<Q>) -> Self {
        Self {
            node,
            _phantom: PhantomData,
        }
    }

    fn leaf(expr: String) -> Self {
        Self::new(FilterNode::Leaf(expr.into_boxed_str()))
    }

    /// Combines two filters with `&`, flattening adjacent AND nodes.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        let mut children = match self.node {
            FilterNode::And(v) => v,
            node => vec![Self::new(node)],
        };
        match other.node {
            FilterNode::And(v) => children.extend(v),
            node => children.push(Self::new(node)),
        }
        Self::new(FilterNode::And(children))
    }

    /// Combines two filters with `|`, flattening adjacent OR nodes.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        let mut children = match self.node {
            FilterNode::Or(v) => v,
            node => vec![Self::new(node)],
        };
        match other.node {
            FilterNode::Or(v) => children.extend(v),
            node => children.push(Self::new(node)),
        }
        Self::new(FilterNode::Or(children))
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
        Self::new(FilterNode::Not(Box::new(self)))
    }
}

/// Factory for individual filter conditions.
///
/// A condition takes a typed field, such as `GameFields::name`, rather than a
/// field name such as `GameFields::Name`. The field's type decides which
/// conditions and values it accepts, and ties the filter to its entity.
///
/// A condition on a nested field, such as `cover.image_id`, has to be written
/// with [`QueryBuilder::filter_raw`](crate::QueryBuilder::filter_raw).
///
/// ```
/// use igdb::models::{Game, GameFields, GenreId};
/// use igdb::{Condition, Filter};
///
/// let filter: Filter<Game> = Condition::eq(GameFields::slug, "doom")
///     .and(Condition::gt(GameFields::rating, 80))
///     .and(Condition::any_of(GameFields::genres, [GenreId(5), GenreId(12)]));
///
/// assert_eq!(
///     &*filter.render(),
///     r#"slug = "doom" & rating > 80 & genres = (5,12)"#
/// );
/// ```
///
/// A value has to fit the field:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::eq(GameFields::name, 5);
/// ```
///
/// IDs of different types don't mix:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::{GameFields, GenreId};
/// Condition::any_of(GameFields::platforms, [GenreId(5)]);
/// ```
///
/// Not even for fields that hold the same kind of entity as a differently named one:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::{GameFields, ThemeId};
/// Condition::any_of(GameFields::game_modes, [ThemeId(1)]);
/// ```
///
/// A plain number isn't an ID either:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::any_of(GameFields::genres, [5]);
/// ```
///
/// Only numbers, times and IDs are ordered:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::gt(GameFields::name, "a");
/// ```
///
/// IGDB rejects decimals, even for fields that hold them:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::gt(GameFields::rating, 80.5);
/// ```
///
/// A list can't be ordered, or compared with a single value:
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::gt(GameFields::genres, 5);
/// ```
///
/// ```compile_fail,E0277
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::eq(GameFields::genres, 5);
/// ```
///
/// Text can only be matched in a text field:
///
/// ```compile_fail,E0308
/// # use igdb::Condition;
/// # use igdb::models::GameFields;
/// Condition::contains_ignore_case(GameFields::hypes, "a");
/// ```
///
/// A filter only takes the fields of its own entity:
///
/// ```compile_fail,E0308
/// # use igdb::Condition;
/// # use igdb::models::{Game, GenreFields, GenreId};
/// Condition::<Game>::eq(GenreFields::id, GenreId(5));
/// ```
pub struct Condition<Q> {
    _phantom: PhantomData<fn() -> Q>,
}

impl<Q> Condition<Q> {
    fn scalar<K>(field: Field<Q, K>, op: &str, value: impl Operand<K>) -> Filter<Q> {
        let mut expr = format!("{} {op} ", field.name());
        value.push_to(&mut expr);
        Filter::leaf(expr)
    }

    fn collection<K, E>(
        field: Field<Q, K>,
        op: &str,
        open: char,
        close: char,
        values: impl IntoIterator<Item: Operand<E>>,
    ) -> Filter<Q> {
        let mut expr = format!("{} {op} {open}", field.name());
        for (i, value) in values.into_iter().enumerate() {
            if i != 0 {
                expr.push(',');
            }
            value.push_to(&mut expr);
        }
        expr.push(close);
        Filter::leaf(expr)
    }

    /// Matches text with `~`, which ignores case, with a wildcard on the chosen
    /// sides of it.
    fn pattern(field: Field<Q, Text>, text: &str, before: &str, after: &str) -> Filter<Q> {
        let mut expr = format!("{} ~ {before}", field.name());
        push_string_literal(&mut expr, text);
        expr.push_str(after);
        Filter::leaf(expr)
    }

    /// `field = value`. Text has to match exactly, including its case.
    ///
    /// IGDB doesn't find text that contains a backslash this way. Use
    /// [`eq_ignore_case`](Self::eq_ignore_case) for such text.
    pub fn eq<K: Scalar>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, "=", value)
    }

    /// `field != value`
    pub fn ne<K: Scalar>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, "!=", value)
    }

    /// `field > value`
    pub fn gt<K: Ordered>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, ">", value)
    }

    /// `field >= value`
    pub fn gte<K: Ordered>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, ">=", value)
    }

    /// `field < value`
    pub fn lt<K: Ordered>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, "<", value)
    }

    /// `field <= value`
    pub fn lte<K: Ordered>(field: Field<Q, K>, value: impl Operand<K>) -> Filter<Q> {
        Self::scalar(field, "<=", value)
    }

    /// `field ~ "text"`: the text, ignoring case.
    #[must_use]
    pub fn eq_ignore_case(field: Field<Q, Text>, text: &str) -> Filter<Q> {
        Self::pattern(field, text, "", "")
    }

    /// `field ~ "text"*`: starts with the text, ignoring case.
    #[must_use]
    pub fn starts_with_ignore_case(field: Field<Q, Text>, text: &str) -> Filter<Q> {
        Self::pattern(field, text, "", "*")
    }

    /// `field ~ *"text"`: ends with the text, ignoring case.
    #[must_use]
    pub fn ends_with_ignore_case(field: Field<Q, Text>, text: &str) -> Filter<Q> {
        Self::pattern(field, text, "*", "")
    }

    /// `field ~ *"text"*`: contains the text, ignoring case.
    #[must_use]
    pub fn contains_ignore_case(field: Field<Q, Text>, text: &str) -> Filter<Q> {
        Self::pattern(field, text, "*", "*")
    }

    /// `field = null`
    #[must_use]
    pub fn is_null<K>(field: Field<Q, K>) -> Filter<Q> {
        Filter::leaf(format!("{} = null", field.name()))
    }

    /// `field != null`
    #[must_use]
    pub fn is_not_null<K>(field: Field<Q, K>) -> Filter<Q> {
        Filter::leaf(format!("{} != null", field.name()))
    }

    /// `field = true`
    #[must_use]
    pub fn is_true(field: Field<Q, Bool>) -> Filter<Q> {
        Self::eq(field, true)
    }

    /// `field = false`
    #[must_use]
    pub fn is_false(field: Field<Q, Bool>) -> Filter<Q> {
        Self::eq(field, false)
    }

    /// `field = (v1,v2,…)`: is, or for a list contains, at least one of these
    /// values.
    pub fn any_of<K: Elements>(
        field: Field<Q, K>,
        values: impl IntoIterator<Item: Operand<K::Element>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '(', ')', values)
    }

    /// `field != (v1,v2,…)`: is, or for a list contains, none of these values.
    pub fn none_of<K: Elements>(
        field: Field<Q, K>,
        values: impl IntoIterator<Item: Operand<K::Element>>,
    ) -> Filter<Q> {
        Self::collection(field, "!=", '(', ')', values)
    }

    /// `field = [v1,v2,…]`: the list contains all of these values.
    pub fn all_of<K>(
        field: Field<Q, List<K>>,
        values: impl IntoIterator<Item: Operand<K>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '[', ']', values)
    }

    /// `field = {v1,v2,…}`: the list contains exactly these values.
    pub fn exclusive<K>(
        field: Field<Q, List<K>>,
        values: impl IntoIterator<Item: Operand<K>>,
    ) -> Filter<Q> {
        Self::collection(field, "=", '{', '}', values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};
    use igdb_types::{FranchiseId, Game, GameFields, GameId, GameModeId, GameTypeId, GenreId};
    use std::num::NonZeroU32;
    use std::ops::Not;

    fn time(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    #[test]
    fn filter_text_comparisons_escape_the_text() {
        let text = r#"a"\*"#;
        for (filter, rendered) in [
            (Condition::eq(GameFields::name, text), r#"name = "a\"\\*""#),
            (Condition::ne(GameFields::name, text), r#"name != "a\"\\*""#),
            (
                Condition::eq_ignore_case(GameFields::name, text),
                r#"name ~ "a\"\\*""#,
            ),
            (
                Condition::starts_with_ignore_case(GameFields::name, text),
                r#"name ~ "a\"\\*"*"#,
            ),
            (
                Condition::ends_with_ignore_case(GameFields::name, text),
                r#"name ~ *"a\"\\*""#,
            ),
            (
                Condition::contains_ignore_case(GameFields::name, text),
                r#"name ~ *"a\"\\*"*"#,
            ),
        ] {
            assert_eq!(&*filter.render(), rendered);
        }
    }

    #[test]
    fn filter_text_values_can_be_listed() {
        let slugs = ["doom".to_owned(), r#"say-"hi""#.to_owned()];

        let filter = Condition::any_of(GameFields::slug, &slugs);

        assert_eq!(&*filter.render(), r#"slug = ("doom","say-\"hi\"")"#);
    }

    /// A game ID, which can't be 0.
    fn game(id: u32) -> GameId {
        GameId(NonZeroU32::new(id).unwrap())
    }

    #[test]
    fn filter_ids_take_their_own_type() {
        for (filter, rendered) in [
            (Condition::eq(GameFields::id, game(7)), "id = 7"),
            (
                Condition::eq(GameFields::game_type, GameTypeId(4)),
                "game_type = 4",
            ),
            (
                Condition::all_of(GameFields::genres, [GenreId(5), GenreId(12)]),
                "genres = [5,12]",
            ),
            (
                Condition::any_of(GameFields::game_modes, [GameModeId(2), GameModeId(3)]),
                "game_modes = (2,3)",
            ),
            (
                Condition::any_of(GameFields::similar_games, [game(1)]),
                "similar_games = (1)",
            ),
            (
                Condition::eq(GameFields::franchise, FranchiseId(9)),
                "franchise = 9",
            ),
            (Condition::gt(GameFields::id, game(100)), "id > 100"),
        ] {
            assert_eq!(&*filter.render(), rendered);
        }
    }

    #[test]
    fn filter_number_comparisons() {
        for (filter, rendered) in [
            (Condition::gt(GameFields::rating, 80), "rating > 80"),
            (Condition::gte(GameFields::rating, -1), "rating >= -1"),
            (Condition::lte(GameFields::hypes, 3), "hypes <= 3"),
            (
                Condition::ne(GameFields::rating_count, 0u32),
                "rating_count != 0",
            ),
        ] {
            assert_eq!(&*filter.render(), rendered);
        }
    }

    #[test]
    fn filter_eq_int() {
        let f = Condition::<Game>::eq(GameFields::id, game(55));
        assert_eq!(&*f.render(), "id = 55");
    }

    #[test]
    fn filter_lt() {
        let f = Condition::<Game>::lt(GameFields::first_release_date, time(1_234_567_890));
        assert_eq!(&*f.render(), "first_release_date < 1234567890");
    }

    #[test]
    fn filter_is_null() {
        let f = Condition::<Game>::is_null(GameFields::version_parent);
        assert_eq!(&*f.render(), "version_parent = null");
    }

    #[test]
    fn filter_is_not_null() {
        let f = Condition::<Game>::is_not_null(GameFields::version_parent);
        assert_eq!(&*f.render(), "version_parent != null");
    }

    #[test]
    fn filter_any_of() {
        let f = Condition::<Game>::any_of(GameFields::game_type, [0, 4, 8, 9].map(GameTypeId));
        assert_eq!(&*f.render(), "game_type = (0,4,8,9)");
    }

    #[test]
    fn filter_all_of() {
        let f = Condition::<Game>::all_of(GameFields::genres, [1, 2, 3].map(GenreId));
        assert_eq!(&*f.render(), "genres = [1,2,3]");
    }

    #[test]
    fn filter_exclusive() {
        let f = Condition::<Game>::exclusive(GameFields::genres, [1, 2].map(GenreId));
        assert_eq!(&*f.render(), "genres = {1,2}");
    }

    #[test]
    fn filter_none_of() {
        let f = Condition::<Game>::none_of(GameFields::genres, [1, 2, 3].map(GenreId));
        assert_eq!(&*f.render(), "genres != (1,2,3)");
    }

    #[test]
    fn filter_and_chain() {
        let a = Condition::<Game>::eq(GameFields::id, game(1));
        let b = Condition::<Game>::eq(GameFields::id, game(2));
        let c = Condition::<Game>::eq(GameFields::id, game(3));
        let f = a.and(b).and(c);
        assert_eq!(&*f.render(), "id = 1 & id = 2 & id = 3");
    }

    #[test]
    fn filter_or_chain() {
        let a = Condition::<Game>::eq(GameFields::id, game(1));
        let b = Condition::<Game>::eq(GameFields::id, game(2));
        let c = Condition::<Game>::eq(GameFields::id, game(3));
        let f = a.or(b).or(c);
        assert_eq!(&*f.render(), "id = 1 | id = 2 | id = 3");
    }

    #[test]
    fn filter_or_inside_and() {
        let a = Condition::<Game>::eq(GameFields::id, game(1));
        let b = Condition::<Game>::eq(GameFields::id, game(2));
        let c = Condition::<Game>::eq(GameFields::id, game(3));
        // (a | b).and(c) => "(a | b) & c"
        let f = a.or(b).and(c);
        assert_eq!(&*f.render(), "(id = 1 | id = 2) & id = 3");
    }

    #[test]
    fn filter_and_inside_or() {
        let a = Condition::<Game>::eq(GameFields::id, game(1));
        let b = Condition::<Game>::eq(GameFields::id, game(2));
        let c = Condition::<Game>::eq(GameFields::id, game(3));
        // (a & b).or(c) => "a & b | c" (no extra parens needed)
        let f = a.and(b).or(c);
        assert_eq!(&*f.render(), "id = 1 & id = 2 | id = 3");
    }

    #[test]
    fn filter_not() {
        let a = Condition::<Game>::eq(GameFields::id, game(1));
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
        let f = Condition::<Game>::eq(GameFields::hypes, 42_i64);
        assert_eq!(&*f.render(), "hypes = 42");
    }
}
