//! All of `regex`, and what its borrowed results keep from scripts.
#[neoc_rs::module]
mod extra {
    use std::borrow::Cow;

    impl regex::Regex {
        /// The first match.
        pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
            self.find(text).map(|found| found.as_str())
        }

        /// Where the first match starts and ends, in bytes from 0.
        pub fn find_range(&self, text: &str) -> Option<(usize, usize)> {
            self.find(text).map(|found| (found.start(), found.end()))
        }

        /// The whole match and then each group, which is empty if it took no part.
        pub fn captures(&self, text: &str) -> Option<Vec<String>> {
            let found = self.captures(text)?;
            Some(
                found
                    .iter()
                    .map(|group| group.map_or("", |group| group.as_str()).to_owned())
                    .collect(),
            )
        }

        pub fn replace_all(&self, text: &str, with: &str) -> Cow<'_, str> {
            self.replace_all(text, with).into_owned().into()
        }

        pub fn split(&self, text: &str) -> Vec<String> {
            self.split(text).map(str::to_owned).collect()
        }

        /// In place of the crate's own.
        pub fn as_str(&self) -> String {
            format!("/{}/", self.as_str())
        }

        /// Ignores the case of letters.
        pub fn ignoring_case(pattern: &str) -> Result<regex::Regex, regex::Error> {
            regex::RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
        }
    }

    /// Whether the pattern matches, without a `Regex` to keep.
    pub fn matches(pattern: &str, text: &str) -> Result<bool, regex::Error> {
        Ok(regex::Regex::new(pattern)?.is_match(text))
    }
}
