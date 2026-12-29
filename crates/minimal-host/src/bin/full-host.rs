//! Offers native modules every function of neoc.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    minimal_host::run(luau_vm::NativeOffer::ALL)
}
