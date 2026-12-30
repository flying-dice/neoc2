//! Apart from what builds the libraries, because `features.rs` uses only this.

/// The `init.luau` and the `native.luau` of the package that this example of `neoc-module` is.
pub fn luau_files(example: &str) -> [&'static str; 2] {
    match example {
        "hive" => [
            include_str!("../../../neoc-module/examples/hive.luau"),
            include_str!("../../../neoc-module/examples/hive-native.luau"),
        ],
        "ledger" => [
            include_str!("../../../neoc-module/examples/ledger.luau"),
            include_str!("../../../neoc-module/examples/ledger-native.luau"),
        ],
        "nursery" => [
            include_str!("../../../neoc-module/examples/nursery.luau"),
            include_str!("../../../neoc-module/examples/nursery-native.luau"),
        ],
        "oven" => [
            include_str!("../../../neoc-module/examples/oven.luau"),
            include_str!("../../../neoc-module/examples/oven-native.luau"),
        ],
        "sluice" => [
            include_str!("../../../neoc-module/examples/sluice.luau"),
            include_str!("../../../neoc-module/examples/sluice-native.luau"),
        ],
        _ => panic!("no Luau files are known for {example}"),
    }
}
