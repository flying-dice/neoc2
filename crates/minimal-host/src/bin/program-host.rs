//! Offers native modules the functions of neoc that a program needs for its input, its output and its end.

use luau_vm::NativeOffer;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    minimal_host::run(&[
        NativeOffer::FLUSH_OUTPUT,
        NativeOffer::EXIT,
        NativeOffer::READ_INPUT,
        NativeOffer::SHARE_INPUT,
    ])
}
