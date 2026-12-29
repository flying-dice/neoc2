// Generated from std by module-bindgen.
#[rustfmt::skip]
neoc_module::export!(|| neoc_module::Module::new().module("cmp", neoc_module::Module::new()
    .function("max", |a0: &str, a1: &str| String::from(::std::cmp::max(a0, a1)))
    .function("min", |a0: &str, a1: &str| String::from(::std::cmp::min(a0, a1)))
));
