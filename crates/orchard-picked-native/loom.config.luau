-- The package that `native-release` stages, with one native module for each system of rust-toolchain.toml.
return {
	package = { name = "orchard", version = "0.1.0" },
	native = {
		systems = {
			"aarch64-apple-darwin",
			"aarch64-pc-windows-msvc",
			"aarch64-unknown-linux-gnu",
			"x86_64-apple-darwin",
			"x86_64-pc-windows-msvc",
			"x86_64-unknown-linux-gnu",
		},
		needs = {
			"anything",
			"can_ask",
			"items",
			"listed_results",
			"loops",
			"objects",
			"objects_in_results",
			"optional_integers",
			"optional_objects",
			"several_in_loops",
			"several_results",
		},
	},
}
