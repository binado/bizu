use std::collections::HashSet;

/// Generates GitHub-style heading anchor slugs, deduplicating repeated headings
/// with `-1`, `-2`, ... suffixes.
#[derive(Default)]
pub(crate) struct Slugger {
    seen: HashSet<String>,
}

impl Slugger {
    pub(crate) fn slug(&mut self, value: &str) -> String {
        let base: String = value
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                '-' | '_' => Some(c),
                c if c.is_alphanumeric() => Some(c),
                _ => None,
            })
            .collect();

        let mut candidate = base.clone();
        let mut suffix = 0usize;
        while self.seen.contains(&candidate) {
            suffix += 1;
            candidate = format!("{base}-{suffix}");
        }
        self.seen.insert(candidate.clone());
        candidate
    }

    /// Reserve an explicit `{#id}` so that later slugs do not repeat it.
    pub(crate) fn claim(&mut self, id: &str) -> String {
        self.seen.insert(id.to_owned());
        id.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::Slugger;

    #[test]
    fn basic_slugs() {
        let mut slugger = Slugger::default();
        assert_eq!(slugger.slug("Figure 2"), "figure-2");
        assert_eq!(slugger.slug("Data Prep & Cleaning"), "data-prep--cleaning");
        assert_eq!(slugger.slug("step_1-alpha"), "step_1-alpha");
        assert_eq!(slugger.slug("Café résumé"), "café-résumé");
    }

    #[test]
    fn deduplicates_repeated_and_colliding_headings() {
        let mut slugger = Slugger::default();
        assert_eq!(slugger.slug("Setup"), "setup");
        assert_eq!(slugger.slug("Setup"), "setup-1");
        assert_eq!(slugger.slug("Setup"), "setup-2");

        assert_eq!(slugger.slug("Foo"), "foo");
        assert_eq!(slugger.slug("Foo 1"), "foo-1");
        assert_eq!(slugger.slug("Foo"), "foo-2");
    }
}
