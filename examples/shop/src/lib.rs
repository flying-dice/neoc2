//! A native module for neoc. `cargo build -p shop` makes it, and `main.luau` uses it.

#[neoc_module::module]
mod shop {
    /// The first word of a text.
    pub fn first_word(text: &str) -> Option<&str> {
        text.split_whitespace().next()
    }

    /// Reads a whole file.
    pub fn read(path: &str) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    /// What the shop knows about prices.
    pub mod prices {
        /// The price of some things, and what is left of the money. Nothing if that is not enough.
        pub fn buy(money: u64, price: u32, count: Option<u32>) -> Option<(u32, u64)> {
            let price = price.checked_mul(count.unwrap_or(1))?;
            let left = money.checked_sub(price.into())?;
            Some((price, left))
        }
    }
}
