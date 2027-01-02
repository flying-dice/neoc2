#[neoc_rs::module]
mod extra {
    impl uuid::Uuid {
        pub fn to_text(&self) -> String {
            self.to_string()
        }
    }
}
