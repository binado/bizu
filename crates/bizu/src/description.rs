/// The text up to and including the first period that ends the text or is followed by whitespace.
pub fn first_sentence(description: &str) -> &str {
    let mut chars = description.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '.' && chars.peek().is_none_or(|&(_, next)| next.is_whitespace()) {
            return &description[..=i];
        }
    }
    description
}

#[cfg(test)]
mod tests {
    use super::first_sentence;

    #[test]
    fn ends_at_the_first_period_before_whitespace_or_the_end() {
        for (description, sentence) in [
            ("Fit it. Then plot it.", "Fit it."),
            ("Fit it.", "Fit it."),
            ("No final period", "No final period"),
            ("Version 1.5 is used. Next.", "Version 1.5 is used."),
            ("", ""),
        ] {
            assert_eq!(first_sentence(description), sentence);
        }
    }
}
