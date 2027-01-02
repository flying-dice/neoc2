#[neoc_rs::module]
mod extra {
    use chrono::Datelike;

    impl chrono::NaiveDate {
        pub fn year(&self) -> i32 {
            Datelike::year(self)
        }

        pub fn format(&self, format: &str) -> String {
            self.format(format).to_string()
        }

        /// The day after this one.
        pub fn tomorrow(&self) -> Option<Self> {
            self.succ_opt()
        }
    }
}
