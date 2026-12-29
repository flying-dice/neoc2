//! Offers native modules no function of neoc.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    minimal_host::run(&[])
}
