//! Projects that export a whole crate, and add to it. P9, P11 and P13 are bugs of `prototypes/cargo-native-modules/README.md`.

mod support;

use std::fs;

use support::{Project, stderr, succeed};

/// Exports the crate. `more` are lines of `Cargo.toml` behind the dependencies.
fn exporting(name: &'static str, crate_name: &str, module: &str, more: &str) -> Project {
    let project = Project::new(name, module);
    write_manifest(&project, crate_name, more);
    project
}

fn write_manifest(project: &Project, crate_name: &str, more: &str) {
    let library =
        format!("crate-type = ['cdylib']\n\n[package.metadata.neoc]\nexport = {crate_name:?}");
    project.write_manifest(&library, more);
}

/// How many lines of the types have this in them.
fn count(project: &Project, text: &str) -> usize {
    project
        .types()
        .lines()
        .filter(|line| line.contains(text))
        .count()
}

const REGEX: &str = r##"
    use regex::bytes::Regex;
    use std::borrow::Cow;

    impl regex::Regex {
        /// The first match.
        pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
            self.find(text).map(|found| found.as_str())
        }

        /// In place of the crate's own.
        pub fn as_str(&self) -> String {
            format!("/{}/", self.as_str())
        }

        /// Ignores the case of letters.
        pub fn ignoring_case(pattern: &str) -> Result<Self, regex::Error> {
            builder(pattern).case_insensitive(true).build()
        }

        pub fn replace_all(&self, text: &str, mut with: String) -> String {
            with.push('!');
            let all: Cow<'_, str> = self.replace_all(text, &*with);
            all.into_owned()
        }

        pub fn first_pattern<'a>(&'a self, _: &Self) -> &'a str { regex::Regex::as_str(self) }
        pub fn and_pattern(mut self) -> (Self, String) {
            let pattern = self.hidden();
            self = self.clone();
            (self, pattern)
        }
        pub fn maybe(self, wanted: bool) -> Option<Self> { wanted.then_some(self) }

        #[cfg(any())]
        pub fn gone(&self) -> NotThere {}

        fn hidden(&self) -> String { self.as_str().to_owned() }
        const MOST: usize = 2;
        pub fn most() -> usize { regex::Regex::MOST }
    }

    /// Of bytes, as the `use` says.
    impl Regex {
        pub fn count(&self, text: &[u8]) -> usize { self.find_iter(text).count() }
        /// Only for values.
        pub fn is_match() -> bool { true }
    }

    #[cfg(any())]
    impl regex::RegexSet { pub fn lost(&self) {} }

    #[cfg_attr(all(), cfg(any()))]
    use crate::RegexBuilder;
    #[cfg(not(any()))]
    use regex::RegexBuilder;
    impl RegexBuilder { pub fn of_digits() -> Self { RegexBuilder::new("[0-9]") } }

    #[cfg(all())]
    struct Season;
    #[cfg(any())]
    use regex::Regex as Season;
    impl Season { pub(crate) fn name() -> &'static str { "summer" } }
    pub fn season() -> &'static str { Season::name() }

    struct Inside;
    impl Inside { pub fn pattern(&self) -> &'static str { "a" } }

    fn builder(pattern: &str) -> regex::RegexBuilder { regex::RegexBuilder::new(pattern) }

    /// Whether the pattern matches, without a `Regex` to keep.
    pub fn matches(pattern: &str, text: &str) -> Result<bool, regex::Error> {
        Ok(regex::Regex::new(pattern)?.is_match(text))
    }
    pub fn same(one: &regex::Regex, other: &mut regex::Regex) -> bool { one.as_str() == other.as_str() }
    pub fn inside() -> Regex { Regex::new(Inside.pattern()).unwrap() }

    /// More for the crate's module.
    pub mod bytes {
        pub fn all(text: &str) -> Option<regex::bytes::Regex> { regex::bytes::Regex::new(text).ok() }
    }
    pub mod more {
        use regex as re;
        pub fn digits() -> re::Regex { re::Regex::new("[0-9]+").unwrap() }
    }
    /// In place of the function of the crate.
    pub mod escape { pub fn all() {} }
"##;

/// P11 and P13.
#[test]
fn an_author_adds_to_the_crate() {
    let project = exporting("with-regex", "regex", REGEX, "regex = '1'");
    project.build_well(&[]);
    let script = r##"
        local mail = own.Regex.new("(\\w+)@(\\w+)")
        assert(mail:find("to ada@home now") == "ada@home" and own.Regex.find(mail, "x") == nil)
        assert(mail:is_match("a@b") and mail:captures_len() == 3)
        assert(mail:as_str() == "/(\\w+)@(\\w+)/")
        assert(own.Regex.ignoring_case("ADA"):is_match("ada"))
        assert(mail:replace_all("a@b c@d", "x") == "x! x!")
        assert(mail:first_pattern(own.more.digits()) == "(\\w+)@(\\w+)")
        local same, pattern = mail:and_pattern()
        assert(pattern == same:first_pattern(same) and own.Regex.most() == 2)
        local kept = same:maybe(true)
        assert(kept and own.same(kept, own.Regex.new(pattern)))
        assert(own.matches("a+", "caat"))
        assert(own.RegexBuilder.of_digits():build():is_match("7") and own.season() == "summer")
        assert(own.inside():count("banana") == 3 and own.bytes.Regex.is_match())
        local bytes = own.bytes.all("n")
        assert(bytes and bytes:count("banana") == 2)
        own.escape.all()
    "##;
    project.check(script);
    project.run(script);
    project.run(
        r##"
        local one = own.Regex.new("a")
        one:maybe(false)
        assert(not pcall(one.is_match, one, "a"))
        local ok, problem = pcall(own.Regex.ignoring_case, "(")
        assert(not ok and problem.code == "error")
        assert(own.Regex.gone == nil and own.RegexSet.lost == nil)
        -- There is one `is_match` of this type, and it takes no object.
        assert(not pcall(function() return own.inside():is_match("a") end))
    "##,
    );
    // In the type's table and among its methods.
    assert_eq!(
        count(&project, " find: (self: Regex, text: string) -> string?,"),
        2
    );
    assert_eq!(count(&project, " as_str: (self: Regex) -> string,"), 2);
    assert_eq!(count(&project, " In place of the crate's own."), 2);
    assert_eq!(
        count(&project, " ignoring_case: (pattern: string) -> Regex,"),
        1
    );
    assert_eq!(count(&project, " escape: "), 1);
    let report = fs::read_to_string(project.module().join("native.md")).unwrap();
    assert!(report.contains("regex::Regex::find"), "{report}");
    // The checker knows it too: only the table of the type has it.
    let types = project.types();
    let (_, bytes) = types.split_once("export type bytes_Regex = ").unwrap();
    let (bytes, _) = bytes.split_once("}))").unwrap();
    assert!(
        bytes.contains(" count: ") && !bytes.contains(" is_match: "),
        "{bytes}"
    );
    project
        .check("own.inside():count('a')\nlocal wrong: number = own.Regex.new('a'):captures_len()");
}

#[test]
fn a_build_plans_again_only_after_a_change() {
    let project = exporting("planned", "pears", "", "pears = { path = 'pears' }");
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    project.write(
        "pears/Cargo.toml",
        "[package]\nname = 'pears'\nversion = '1.0.0-beta'\nedition = '2024'\n",
    );
    project.write("pears/src/lib.rs", "pub fn price() -> u32 { 3 }\n");
    // With nothing made yet, which cargo sees as a change each time.
    succeed(project.cargo(&["check"]));
    let made = || {
        let out = project.out("neoc-export/bindings.rs");
        out.metadata().unwrap().modified().unwrap()
    };
    let before = made();
    succeed(project.cargo(&["check"]));
    project.build_well(&[]);
    assert_eq!(made(), before);
    project.check("local price: number = own.price()");
    project.run("assert(own.price() == 3)");
    let text = project.build_well(&[]);
    assert!(!text.contains("Compiling"), "{text}");

    project.write(
        "pears/src/lib.rs",
        "pub fn weight(of: u32) -> u32 { of * 2 }\n",
    );
    project.build_well(&[]);
    project.run("assert(own.weight(4) == 8 and (own :: any).price == nil)");
    assert!(made() > before);

    fs::remove_dir_all(project.module()).unwrap();
    project.build_well(&[]);
    assert!(project.module().join("native.md").exists());
    project.run("assert(own.weight(4) == 8)");
}

/// The report is that of the library, which `cargo check` does not make.
#[test]
fn a_build_plans_again_after_a_change_of_what_a_crate_depends_on() {
    let project = exporting("watching", "figs", "", "figs = { path = 'figs' }");
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    project.write(
        "figs/Cargo.toml",
        "[package]\nname = 'figs'\nversion = '1.0.0'\nedition = '2024'\n",
    );
    project.write(
        "figs/build.rs",
        r#"fn main() {
            println!("cargo::rerun-if-env-changed=NEOC_TEST_FIGS");
            println!("cargo::rerun-if-changed=../season.txt");
            println!("cargo::rustc-check-cfg=cfg(ripe, summer)");
            if std::env::var_os("NEOC_TEST_FIGS").is_some() { println!("cargo::rustc-cfg=ripe"); }
            if std::fs::read_to_string("../season.txt").unwrap() == "summer" { println!("cargo::rustc-cfg=summer"); }
        }"#,
    );
    project.write(
        "figs/src/lib.rs",
        "#[cfg(ripe)] pub fn eat() {}\n#[cfg(not(ripe))] pub fn wait() {}\n#[cfg(summer)] pub fn dry() {}\n",
    );
    project.write("season.txt", "winter");
    let build = |is_ripe: bool| {
        let mut cargo = project.cargo(&["build"]);
        if is_ripe {
            cargo.env("NEOC_TEST_FIGS", "1");
        }
        succeed(cargo)
    };
    build(false);
    project.run("assert(own.wait and (own :: any).eat == nil)");
    let text = build(false);
    assert!(!text.contains("Compiling"), "{text}");
    build(true);
    project.run("assert(own.eat and (own :: any).wait == nil and (own :: any).dry == nil)");
    project.write("season.txt", "summer");
    build(true);
    project.run("assert(own.eat and own.dry)");
    build(false);
    project.run("assert(own.wait and own.dry and (own :: any).eat == nil)");
}

#[test]
fn the_report_fits_the_library() {
    let project = exporting("reported", "pears", "", "pears = { path = 'pears' }");
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    project.write(
        "pears/Cargo.toml",
        "[package]\nname = 'pears'\nversion = '1.0.0'\nedition = '2024'\n",
    );
    project.write("pears/src/lib.rs", "pub fn price() -> u32 { 3 }\n");
    project.build_well(&[]);
    let report = project.module().join("native.md");
    let read = || fs::read_to_string(&report).unwrap();
    let good = read();
    fs::remove_file(&report).unwrap();
    project.build_well(&[]);
    assert_eq!(read(), good);
    project.write("pears/src/lib.rs", "pub fn weight() -> u32 { 4 }\n");
    succeed(project.cargo(&["check"]));
    assert_eq!(read(), good);
    project.build_well(&[]);
    assert!(read().contains("weight"));
}

/// The crate is optional and on by default, its library has another name than its package and lies beside `Cargo.toml`, and it has more
/// features on another system and more functions with a flag for rustc. The project also uses a crate that links a library of C, beside another
/// one that uses that too: cargo takes it only once.
#[test]
fn scripts_get_what_this_build_has_of_the_crate() {
    let other_system = if cfg!(windows) { "unix" } else { "windows" };
    let more = format!(
        "my-shop = {{ path = 'shop', default-features = false, optional = true }}\n\
         threads = {{ version = '1', package = 'rayon' }}\nrayon-core = '1'\n\n\
         [target.'cfg({other_system})'.dependencies]\nmy-shop = {{ path = 'shop', features = ['elsewhere'] }}\n\n\
         [features]\ndefault = ['dep:my-shop', 'my-shop/sale']\n\n\
         [profile.dist]\ninherits = 'release'\ndebug-assertions = true\n\n\
         [package.metadata.module-bindgen.functions-left-out]\n'market::secret' = 'it is a secret'\n"
    );
    let module = "pub fn twice() -> u32 { market::price() * 2 }";
    let project = exporting("market", "market", module, &more);
    project.write(
        "shop/Cargo.toml",
        "[package]\nname = 'my-shop'\nversion = '0.1.0'\nedition = '2024'\n\n[lib]\nname = 'market'\npath = 'lib.rs'\n\n\
         [features]\ndefault = ['full']\nfull = []\nsale = []\nelsewhere = []\n",
    );
    project.write(
        "shop/lib.rs",
        "#[cfg(feature = \"sale\")]\npub fn price() -> u32 { 3 }\n\
         #[cfg(feature = \"full\")]\npub fn full_price() -> u32 { 4 }\n\
         #[cfg(feature = \"elsewhere\")]\npub fn far() -> u32 { 5 }\n\
         #[cfg(shelf)]\npub fn shelves() -> u32 { 6 }\n\
         #[cfg(debug_assertions)]\npub fn checked() {}\n\
         #[cfg(not(debug_assertions))]\npub fn unchecked() {}\n\
         pub fn secret() {}\n",
    );
    let output = project
        .cargo(&["build", "--no-default-features"])
        .output()
        .unwrap();
    let text = stderr(&output);
    let expected = "the project does not use a crate `market`: run `cargo add market`, or correct its name in `export`. If it is optional, its feature is not on";
    assert!(
        !output.status.success() && text.contains(expected),
        "{text}"
    );

    let mut build = project.cargo(&["build"]);
    succeed({
        build.env("RUSTFLAGS", "--cfg=shelf");
        build
    });
    let script = "local own: any = own
        assert(own.price() == 3 and own.twice() == 6 and own.shelves() == 6)
        assert(own.full_price == nil and own.far == nil and own.secret == nil)
        own.checked()";
    project.run(script);

    project.build_well(&["--release"]);
    support::run(
        &project.module_in("release"),
        "own.unchecked() assert(own.shelves == nil and own.checked == nil)",
    )
    .unwrap();
    project.build_well(&["--profile=dist"]);
    support::run(
        &project.module_in("dist"),
        "own.checked() assert(own.unchecked == nil)",
    )
    .unwrap();
}

/// What one line of a module that adds to `regex` is refused for.
const REFUSED: &[(&str, &str)] = &[
    (
        "use regex::Regex as _; impl Regex { pub fn f(&self) {} }",
        "write the path of the type from its crate: `regex::Regex` or `regex::bytes::Regex`",
    ),
    (
        "impl regex::RegexBuilderr { pub fn f(&self) {} }",
        "no function of the exported crate takes or gives this type",
    ),
    (
        "impl regex::Regex { pub const ONE: u32 = 1; }",
        "scripts cannot get a constant yet",
    ),
    (
        "impl regex::Regex { make!(); }",
        "this does not see what a macro makes",
    ),
    (
        "impl regex::Regex { pub fn f(self: &Self) {} }",
        "scripts have objects for `&self`",
    ),
    (
        "impl regex::Regex { pub fn f(self, one: Option<u32>) {} }",
        "take the object as `&T`",
    ),
    (
        "impl regex::Regex { pub fn f(&self) -> &Self { self } }",
        "return one that is its own",
    ),
    (
        "impl regex::Regex { pub fn twice() {} } impl regex::Regex { pub fn twice() {} }",
        "scripts have one `twice` of this type",
    ),
    (
        "pub fn f(one: Option<&regex::Regex>) {}",
        "scripts cannot leave out an object",
    ),
    (
        "pub fn f(one: &'static regex::Regex) {}",
        "an object is only there during the call",
    ),
    (
        "pub fn f() -> Vec<regex::Regex> { vec![] }",
        "a list of texts",
    ),
    (
        "pub fn f(one: &Regex) {}",
        "write the path of the type from its crate",
    ),
    (
        "pub fn f(one: regex::Match<'_>) {}",
        "scripts have no type for this",
    ),
];

#[test]
fn what_cannot_be_added_is_an_error_at_its_place() {
    let lines = REFUSED.iter().enumerate();
    let lines = lines.map(|(index, (line, _))| format!("    pub mod m{index} {{ {line} }}"));
    let project = exporting(
        "refused-additions",
        "regex",
        &lines.collect::<Vec<_>>().join("\n"),
        "regex = '1'",
    );
    project.refuses(REFUSED);

    // P13: rustc finds a name that is not what it seems.
    for (line, expected) in [
        ("pub fn f(_: regex::Regex) {}", "mismatched types"),
        (
            "impl regex::Regex { pub fn f(&self) {} }",
            "is not satisfied",
        ),
    ] {
        let line = format!("mod regex {{ pub struct Regex; }} {line}");
        project.write_module(&line);
        project.refuses(&[(&*line, expected)]);
    }

    // P9: the crate does not seem unused after an error.
    project.write_module("pub fn f(_: char) {}");
    let text = project.build_badly();
    assert!(
        text.contains("scripts have `&str`") && !text.contains("unused_dependencies"),
        "{text}"
    );
}

#[test]
fn a_project_that_cannot_export_says_why() {
    let project = exporting("not-exported", "std", "", "");
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    project.write_manifest("crate-type = ['cdylib']", "");
    let text = project.build_badly();
    assert!(
        text.contains("there is no crate to export: write `export = \"NAME\"`"),
        "{text}"
    );
    project.write_manifest(
        "crate-type = ['cdylib']\n\n[package.metadata.neoc]\nexport = ['std']",
        "",
    );
    let text = project.build_badly();
    assert!(text.contains("write the name of one crate"), "{text}");
}

#[test]
fn scripts_get_all_of_std_and_more() {
    let project = exporting(
        "with-std",
        "std",
        r#"
    use std::{fs::File, io::Read, time::Duration};
    impl Duration {
        /// As `1.5s`.
        pub fn to_text(self) -> String { format!("{self:?}") }
        /// In place of Rust's.
        pub fn as_secs(&self) -> f64 { self.as_secs_f64() }
        pub fn longer(self, by: &Duration) -> Duration { self + *by }
    }
    impl File {
        pub fn read_all(&mut self) -> std::io::Result<String> {
            let mut text = String::new();
            self.read_to_string(&mut text)?;
            Ok(text)
        }
    }"#,
        "",
    );
    project.build_well(&[]);
    let script = r#"
        local time = own.time.Duration.from_millis(1500)
        assert(time:to_text() == "1.5s" and time:as_secs() == 1.5)
        -- Rust copies it, so the script still has it.
        assert(time:longer(time):to_text() == "3s" and own.time.Duration.to_text(time) == "1.5s")
        assert(own.cmp.max("pear", "plum") == "plum")
        own.fs.write("note.txt", "red pears")
        assert(own.fs.File.open("note.txt"):read_all() == "red pears")
        own.fs.remove_file("note.txt")
    "#;
    project.check(script);
    project.run(script);
}

#[test]
fn scripts_get_alloc_and_tokio() {
    let project = exporting("with-alloc", "alloc", "", "");
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    project.build_well(&[]);
    project.run("assert(own.vec.Vec.new():len() == 0)");

    // `luau-vm`, which is only there to plan, uses `tokio` with more features than a project needs for it.
    let project = exporting(
        "with-tokio",
        "tokio",
        "",
        "tokio = { version = '1', default-features = false }",
    );
    project.write("src/lib.rs", "neoc_module::export_crate!();\n");
    let manifest = fs::read_to_string(project.path("Cargo.toml")).unwrap();
    // Without them, the plan would have more than the project.
    let text = project.build_badly();
    assert!(
        text.contains("give `tokio` the features") && text.contains("`time`"),
        "{text}"
    );
    // Those of tests are not in the library.
    let of_tests = format!(
        "{manifest}\n[dev-dependencies]\ntokio = {{ version = '1', features = ['full'] }}\n"
    );
    project.write("Cargo.toml", &of_tests);
    let text = project.build_badly();
    assert!(text.contains("give `tokio` the features"), "{text}");
    let with_async = manifest.replace("neoc-module' }", "neoc-module', features = ['async'] }");
    let with_async = with_async.replace("neoc-module\" }", "neoc-module\", features = ['async'] }");
    assert_ne!(with_async, manifest);
    project.write("Cargo.toml", &with_async);
    project.build_well(&[]);
    project.run("assert(own.time)");
}

/// Each has shown another gap.
#[test]
fn scripts_get_other_crates_and_more() {
    let project = exporting(
        "with-chrono",
        "chrono",
        r#"
    use chrono::Datelike;
    impl chrono::NaiveDate {
        pub fn year(&self) -> i32 { Datelike::year(self) }
        pub fn format(&self, format: &str) -> String { self.format(format).to_string() }
        /// The day after this one.
        pub fn tomorrow(&self) -> Option<Self> { self.succ_opt() }
    }"#,
        "chrono = { version = '0.4', default-features = false, features = ['std'] }",
    );
    project.build_well(&[]);
    let script = r#"
        local day = own.NaiveDate.from_ymd_opt(2027, 1, 2)
        assert(day and day:year() == 2027 and day:format("%d.%m.") == "02.01.")
        local next = day:tomorrow()
        assert(next and next:format("%d") == "03")
    "#;
    project.check(script);
    project.run(script);

    let project = exporting(
        "with-uuid",
        "uuid",
        "impl uuid::Uuid { pub fn to_text(&self) -> String { self.to_string() } }",
        "uuid = '1'",
    );
    project.build_well(&[]);
    let script = "assert(own.Uuid['nil']():to_text() == '00000000-0000-0000-0000-000000000000')";
    project.check(script);
    project.run(script);

    let project = exporting(
        "with-url",
        "url",
        "impl url::Url { pub fn with_port(mut self, port: Option<u16>) -> Option<Self> { self.set_port(port).ok()?; Some(self) } }",
        "url = '2'",
    );
    assert!(project.build_badly().contains("take the object as `&T`"));
    project.write_module(
        "impl url::Url { pub fn change_port(&mut self, port: Option<u16>) -> bool { self.set_port(port).is_ok() } }",
    );
    project.build_well(&[]);
    let script = "local url = own.Url.parse('http://example.com/a')
        assert(url:change_port(81) and url:as_str() == 'http://example.com:81/a')";
    project.check(script);
    project.run(script);
}
