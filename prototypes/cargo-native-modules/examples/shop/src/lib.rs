#[neoc_rs::module]
mod shop {
    /// Adds two numbers.
    pub fn add(a: u32, b: u32) -> u32 {
        a + b
    }

    /// The first word of a text.
    pub fn first_word(text: &str) -> Option<&str> {
        text.split_whitespace().next()
    }

    /// Reads a whole file.
    pub fn read(path: &str) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub fn greet(name: &str, title: Option<&str>) -> String {
        format!("Hello, {} {name}", title.unwrap_or("dear"))
    }
}
