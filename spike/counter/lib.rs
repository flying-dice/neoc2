fn increment(value: f64) -> f64 {
    value + 1.0
}
neoc_module::export!(|| neoc_module::Module::new().function("increment", increment));
