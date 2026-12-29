//! Offers native modules the functions of neoc that schedule.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    minimal_host::run(luau_vm::NativeOffer::TASKS)
}
