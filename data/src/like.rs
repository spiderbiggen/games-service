//! `LIKE` patterns.

/// The pattern that matches any text containing `value`, taken literally.
pub(crate) fn containing(value: &str) -> String {
    format!("%{}%", escape(value))
}

/// Escapes the characters that have a special meaning in a `LIKE` pattern.
fn escape(value: &str) -> String {
    value
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(escape("100%"), r"100\%");
        assert_eq!(escape("a_b"), r"a\_b");
    }

    #[test]
    fn escape_character_is_escaped_once() {
        assert_eq!(escape(r"a\b"), r"a\\b");
        assert_eq!(escape(r"\%_"), r"\\\%\_");
    }

    #[test]
    fn ordinary_names_are_unchanged() {
        assert_eq!(escape(""), "");
        assert_eq!(escape("Baldur's Gate III: é"), "Baldur's Gate III: é");
    }

    #[test]
    fn a_pattern_matches_the_value_anywhere() {
        assert_eq!(containing("50%"), r"%50\%%");
    }
}
