//! Offers native modules every function of neoc, and asks on stderr for a module that it may not load, in every VM. So it shows what a
//! package that says that another program gets the input does to a question, which `neoc` cannot show: it asks nothing once there is
//! another VM.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    minimal_host::run_asking(luau_vm::NativeOffer::ALL)
}
