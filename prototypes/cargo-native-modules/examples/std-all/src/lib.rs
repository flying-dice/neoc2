#[neoc_rs::module]
mod extra {
    impl std::time::Duration {
        /// As `1.5s`.
        pub fn to_text(&self) -> String {
            format!("{self:?}")
        }
        /// In place of Rust's.
        pub fn as_secs(&self) -> f64 {
            self.as_secs_f64()
        }
    }
    impl std::fs::File {
        /// The whole rest of the file.
        pub fn read_all(&mut self) -> std::io::Result<String> {
            let mut text = String::new();
            std::io::Read::read_to_string(self, &mut text)?;
            Ok(text)
        }
    }
    /// The names in a folder, in order.
    pub fn list(folder: &str) -> std::io::Result<Vec<String>> {
        let mut names = std::fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }
}
