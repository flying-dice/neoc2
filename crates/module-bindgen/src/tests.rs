//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    ffi::OsString,
    fs, iter,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

use rustdoc_types::{ItemEnum, ItemKind};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    Plan,
    crates::{Crates, Place, members},
    file::parse,
    functions::{Attempt, Proposal, propose},
    judge::{Cause, Question, Rustc},
    modules::is_public,
    plan,
    plan::{
        Answer, Binding, ErrorCode, Item, Location, MOST_PARAMETERS, Missing, NUMBERS, Never,
        Offer, in_one_line,
    },
    public::{Found, public_items},
    types::{Meanings, Reader},
};

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");

/// Fails when a rule or rustc changes an answer, so that the review shows what that does. To accept
/// the change, run it with `ACCEPT=1`.
#[test]
fn every_case_has_the_answer_that_is_written_down() {
    with_each_sample(|name, sample| {
        let report = sample.plan().to_string();
        let file = format!("expected-{name}.md");
        let expected = Path::new(SAMPLE).join(&file);
        if env::var_os("ACCEPT").is_some_and(|accept| accept == "1") {
            fs::write(&expected, &report).unwrap();
        }
        let expected = fs::read_to_string(expected).unwrap().replace("\r\n", "\n");
        assert_eq!(
            report, expected,
            "an answer has changed: ACCEPT=1 writes the new ones to {file}, to review them in git"
        );
    });
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    with_each_sample(|_, mut sample| {
        let expected = sample.plan().to_string();
        assert_eq!(sample.plan().to_string(), expected);
        // The first file is the crate to make a module of. The order of the others says nothing.
        sample.files[1..].reverse();
        assert_eq!(sample.plan().to_string(), expected);
    });
}

#[test]
fn every_public_item_of_the_samples_has_an_answer() {
    with_each_sample(|_, sample| {
        Checked::new(&sample.files, &sample.rustc_arguments).assert_right(&[]);
    });
}

/// Each module and type of `written_in_two_ways` has the same function twice.
#[test]
fn one_signature_has_one_answer_in_whatever_way_it_is_written() {
    let plan = Sample::new("signatures").plan();
    let mut signatures: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for item in &plan.items {
        let (container, _) = item.location.path.rsplit_once("::").unwrap_or_default();
        if item.kind == ItemKind::Function
            && container.starts_with("signatures::written_in_two_ways::")
        {
            signatures.entry(container).or_default().push(item);
        }
    }
    assert!(!signatures.is_empty());
    let mut different = String::new();
    for (signature, functions) in signatures {
        let [one, other] = functions[..] else {
            panic!("{signature} has not two functions");
        };
        if one.answer != other.answer {
            different += &format!("{one}\n{other}\n");
        }
    }
    assert_eq!(different, "");
}

/// Following every way would never end.
#[test]
fn many_ways_lead_to_one_module() {
    let mut source = String::new();
    // Each of these offers all others.
    for number in 0..12 {
        source += &format!("pub mod m{number} {{ pub use super::*; pub fn f{number}() {{}} }}\n");
    }
    // Each pair doubles the ways to what is below it.
    for number in 0..30 {
        let below = number + 1;
        for side in ["left", "right"] {
            source += &format!(
                "mod {side}{number} {{ pub use super::{{left{below}::*, right{below}::*}}; }}\n"
            );
        }
    }
    source += "mod left30 { pub fn last() {} } mod right30 { pub use super::left30::*; }\n";
    source += "pub use left0::*;";
    let report = report_of("maze", &source);
    for path in ["maze::m11::f11", "maze::last"] {
        let line = format!("- function `{path}`: offered as `() -> ()`");
        assert!(
            report.lines().any(|other| other.starts_with(&line)),
            "{report}"
        );
    }
}

/// As when the new version of a crate passes on what the old one has.
#[test]
fn a_crate_can_use_another_version_of_itself() {
    let sample = Sample::new("paths");
    let library = sample.prices().with_file_name("libprices.rmeta");
    let mut arguments = sample.rustc_arguments.clone();
    arguments.push(format!("--extern=prices={}", library.display()).into());
    let report = plan(&[sample.prices()], &arguments).unwrap().to_string();
    for answer in [
        // The conditions of the crate's root hold for all of it.
        "- function `prices::price` (only on `feature = \"prices\"`): offered as `() -> i32`\n",
        "- re-export `prices::old_price` (only on `feature = \"prices\"`): not available yet: rustdoc's JSON",
    ] {
        assert!(report.contains(answer), "{report}");
    }
}

/// rustdoc lists a primitive type in the root of the crate that documents it. Only a `use` gives it a path.
#[test]
fn a_primitive_type_can_have_a_path_in_the_root() {
    let source = r#"
        #![feature(doc_cfg, rustc_attrs)]
        #![allow(internal_features)]
        #[rustc_doc_primitive = "char"]
        /// The primitive type.
        const _: () = ();
        pub use self::letters::*;
        mod letters { pub use char; }
        pub mod back { pub use super::*; #[doc(cfg(windows))] pub use super::letters::*; }
    "#;
    let report = report_of("letters", source);
    let answer = "- primitive type `letters::char`: offered; also `letters::back::char`\n";
    assert!(report.contains(answer), "{report}");
}

/// No module offers the type, but Rust source has its name, unlike that of `array`.
#[test]
fn what_a_primitive_type_has_is_asked_about_too() {
    let source = r#"
        #![feature(rustc_attrs)]
        #![allow(internal_features)]
        #[rustc_doc_primitive = "bool"]
        /// The primitive type.
        const _: () = ();
        #[cfg(doc)]
        impl bool {
            #[rustc_allow_incoherent_impl]
            pub fn check() -> bool { true }
        }
    "#;
    let report = report_of("checks", source);
    let answer =
        "- function `bool::check`: not available yet: it uses a `bool`, and the compiled crate";
    assert!(report.contains(answer), "{report}");
}

/// The way without a condition is so long that the last module has already taken the function with one.
#[test]
fn a_long_way_can_end_a_condition() {
    // rustdoc counts items in the order in which it finds them, so `last` is read before `both`.
    let source = "
        #![feature(doc_cfg)]
        pub mod first { pub use super::last::*; }
        pub mod last { pub use super::both::*; }
        pub mod both { #[doc(cfg(windows))] pub use super::item::*; pub use super::far1::*; }
        mod far1 { pub use super::far2::*; }
        mod far2 { pub use super::far3::*; }
        mod far3 { pub use super::item::*; }
        pub mod item { pub fn f() {} }
    ";
    let report = report_of("ways", source);
    let paths = "also `ways::first::f`; also `ways::item::f`; also `ways::last::f`\n";
    let answer = format!("- function `ways::both::f`: offered as `() -> ()`; {paths}");
    assert!(report.contains(&answer), "{report}");
}

/// What rustdoc calls such a `*` is no name in Rust, and nothing uses it.
#[test]
fn a_star_can_bring_the_whole_crate() {
    let source = "
        macro_rules! prelude {
            () => { pub mod prelude { pub use $crate::*; } };
        }
        prelude!();
        pub fn f() {}
    ";
    let report = report_of("whole", source);
    let answer = "- function `whole::f`: offered as `() -> ()`; also `whole::prelude::f`\n";
    assert!(report.contains(answer), "{report}");
}

/// Private items explain more, but give nobody more.
#[test]
fn private_items_can_be_described() {
    let dir = TempDir::new().unwrap();
    let arguments = [format!("-L{}", dir.path().display()).into()];
    let private = ["--document-private-items"];
    let json = compile(&source("private"), dir.path(), &arguments, &private);
    let report = plan(&[json], &arguments).unwrap().to_string();
    let items = report.lines().filter(|line| line.starts_with("- "));
    let expected = [
        "- module `private`: offered",
        "- struct `private::Closed`: not available yet: it is or uses a Rust object",
        "- function `private::Closed`: not available yet: another item has the same path",
        "- struct `private::Open`: not available yet: it is or uses a Rust object",
        "- function `private::constructor`: offered as `() -> ()`",
        // The rules see nothing wrong with the type, so rustc has to refuse it.
        "- function `private::fail`: not available: rustc refuses it: type `private::Broken` is private",
        "- function `private::name`: offered as `() -> ()`",
    ];
    assert_eq!(items.collect::<Vec<_>>(), expected);
}

/// The rules offer what `luau-vm` can take, and it has no list of that.
#[test]
fn luau_vm_takes_what_the_rules_offer() {
    let mut vm = luau_vm::Vm::new().unwrap();
    macro_rules! offer_numbers {
        ($($Number:ident)*) => {{
            $(vm.offer(c"number", |number: $Number| number).unwrap();)*
            [$(stringify!($Number)),*]
        }};
    }
    macro_rules! offer_with_parameters {
        ($($name:ident)*) => {{
            vm.offer(c"most", |$($name: &str),*| { let _ = [$($name),*]; }).unwrap();
            [$(stringify!($name)),*].len()
        }};
    }
    fn borrow(text: &str) -> &str {
        text
    }
    vm.offer(c"borrow", borrow).unwrap();
    vm.offer(c"own", |text: &str| text.to_owned()).unwrap();
    let numbers = offer_numbers!(f64 i8 i16 i32 i64 isize u8 u16 u32 u64 usize);
    assert_eq!(numbers, NUMBERS);
    let parameters = offer_with_parameters!(a b c d e f g h);
    assert_eq!(parameters, MOST_PARAMETERS);
}

/// rustc refuses such an alias, so only a damaged file can have one.
#[test]
fn an_alias_of_itself_in_a_damaged_file_stops_nothing() {
    let sample = Sample::new("signatures");
    let itself = |alias: &Value, arguments: Value| {
        let arguments = json!({ "angle_bracketed": { "args": arguments, "constraints": [] } });
        json!({ "resolved_path": { "path": "", "id": alias["id"], "args": arguments } })
    };
    let has_no_argument = |item: &Value| item["name"] == "Lent";
    change_item(&sample.files[0], has_no_argument, |alias| {
        // Each time that it leads to itself, it would bring all others again.
        let mut parts = vec![json!({ "primitive": "u8" }); 10_000];
        parts[0] = itself(alias, json!([]));
        alias["inner"]["type_alias"]["type"] = json!({ "tuple": parts });
    });
    let has_argument = |item: &Value| item["name"] == "Twice";
    change_item(&sample.files[0], has_argument, |alias| {
        let same = json!([{ "type": { "generic": "T" } }]);
        alias["inner"]["type_alias"]["type"] = itself(alias, same);
    });
    let report = sample.plan().to_string();
    for function in ["offered::text_through_an_alias", "not_yet::big"] {
        let answer = format!("`signatures::{function}`: not available yet: rustdoc's JSON");
        assert!(report.contains(&answer), "{function}");
    }
}

/// rustdoc gives all in one attribute, without line breaks.
#[test]
fn several_attributes_can_tell_the_features_of_a_processor() {
    let sample = Sample::new("signatures");
    let expected = sample.plan().to_string();
    let needs_features = |item: &Value| item["name"] == "processor";
    change_item(&sample.files[0], needs_features, |item| {
        item["attrs"] = json!([
            { "target_feature": { "enable": ["\naes"] } },
            { "target_feature": { "enable": ["sm4"] } },
        ]);
    });
    assert_eq!(sample.plan().to_string(), expected);
}

/// rustdoc gives each in one line.
#[test]
fn a_condition_can_have_several_lines() {
    let sample = Sample::new("paths");
    let expected = sample.plan().to_string();
    let has_condition = |item: &Value| item["attrs"][0]["other"] == "#[doc(cfg(windows))]";
    change_item(&sample.files[0], has_condition, |item| {
        item["attrs"][0]["other"] = "#[doc(cfg(\n    windows\n))]".into();
    });
    assert_eq!(sample.plan().to_string(), expected);
    let condition = "all(\r\n    windows,\n    feature = \"a  b\")";
    assert_eq!(in_one_line(condition), "all( windows, feature = \"a  b\")");
}

/// The names get into source, and rustc would compile the rest of such a one.
#[test]
fn no_kind_of_name_can_be_source() {
    let sample = Sample::new("paths");
    // The sample has no primitive type, but `base` has.
    let kinds = [
        (0, "function", "/name"),
        (0, "use", "/inner/use/name"),
        (0, "extern_crate", "/inner/extern_crate/name"),
        (0, "struct_field", "/name"),
        (1, "primitive", "/inner/primitive/name"),
    ];
    let wrong_names = |kind| ["a; mod b", "", "+0"].map(|wrong| (kind, wrong));
    for ((file, kind, name), wrong) in kinds.iter().flat_map(wrong_names) {
        let file = &sample.files[*file];
        let before = fs::read_to_string(file).unwrap();
        // Nothing uses what rustdoc calls a `*`.
        let is_of_kind = |item: &Value| {
            let item = item["inner"].get(kind);
            item.is_some_and(|item| item["is_glob"] != true)
        };
        change_item(file, is_of_kind, |item| {
            *item.pointer_mut(name).unwrap() = wrong.into();
        });
        let refused = plan(&[file], &[]).err().unwrap().to_string();
        let error = format!("`{wrong}` cannot be a name");
        assert!(refused.contains(&error), "{kind}: {refused}");
        fs::write(file, before).unwrap();
    }
}

/// Else everything outside of that module would be missing in silence.
#[test]
fn a_file_with_a_module_as_its_root_is_refused() {
    let sample = Sample::new("paths");
    change_item(
        &sample.files[0],
        |item| item["name"] == "paths",
        |root| {
            root["inner"]["module"]["is_crate"] = false.into();
        },
    );
    let refused = plan(&sample.files, &[]).err().unwrap().to_string();
    assert!(refused.contains("does not describe"), "{refused}");
}

/// The rules know the types of Rust's own by their paths.
#[test]
fn a_crate_called_like_one_of_rusts_own_is_refused() {
    let dir = TempDir::new().unwrap();
    let library = dir.path().join("liballoc.rmeta");
    let mut arguments: Vec<OsString> = Vec::new();
    for (name, source) in [
        ("alloc", "pub mod string { pub struct String; }"),
        ("user", "pub fn f(_: alloc::string::String) {}"),
    ] {
        let json = describe(dir.path(), name, source, &arguments);
        let refused = plan(&[json], &arguments).err().unwrap().to_string();
        assert!(refused.contains("not Rust's own"), "{refused}");
        arguments.push(format!("--extern=alloc={}", library.display()).into());
    }
}

/// Such a folder is there after `cargo doc --workspace` with a member called `core`. Then rustdoc does not
/// tell where the documentation of Rust's own `core` is.
#[test]
fn a_folder_called_like_one_of_rusts_own_changes_nothing() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("core")).unwrap();
    let arguments = [format!("-L{}", dir.path().display()).into()];
    let json = describe(dir.path(), "shop", "pub fn f() {}", &arguments);
    let report = plan(&[json], &arguments).unwrap().to_string();
    assert!(report.contains("`shop::f`: offered"), "{report}");
}

/// rustdoc only tells the name that `--extern` gave to a crate.
#[test]
fn a_crate_with_another_name_is_not_the_one_that_is_called_so() {
    let dir = TempDir::new().unwrap();
    let library = dir.path().join("libfirst.rmeta");
    let arguments = [
        format!("-L{}", dir.path().display()).into(),
        format!("--extern=second={}", library.display()).into(),
    ];
    describe(dir.path(), "first", "", &[]);
    let second = describe(dir.path(), "second", "pub mod unrelated {}", &[]);
    let user = describe(dir.path(), "user", "pub extern crate second;", &arguments);
    let report = plan(&[user, second], &arguments).unwrap().to_string();
    assert!(!report.contains("unrelated"), "{report}");
}

/// Every later step can go as deep as the types, and has no more than the usual stack for that.
#[test]
fn a_file_with_too_many_levels_is_refused() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("deep.json");
    for (levels, error) in [(512, "missing field"), (513, "more than 512 levels deep")] {
        let list = "[".repeat(levels - 1) + &"]".repeat(levels - 1);
        // What is in a text does not count.
        fs::write(&file, format!(r#"{{ "\"[[": {list} }}"#)).unwrap();
        let refused = plan(&[&file], &[]).err().unwrap().to_string();
        assert!(refused.contains(error), "{refused}");
    }
}

#[test]
fn nothing_can_follow_the_json() {
    assert!(parse::<Value>("{}").is_ok());
    assert!(parse::<Value>("{} {}").is_err());
}

/// Else rustc would seem to have accepted all.
#[test]
fn what_keeps_rustc_from_judging_stops_everything() {
    let unknown = ["--no-such-argument".into()];
    let other_task = ["--print=cfg".into()];
    // This prints a name that starts like rustc's metadata.
    let like_metadata = ["--print=crate-name", "--crate-name=rusty"].map(OsString::from);
    for (crate_name, arguments, error) in [
        // rustc goes on after this name, and refuses the path too.
        ("self", &[][..], "extern crate"),
        ("core", &unknown, "no-such-argument"),
        ("core", &other_task, "compiled nothing"),
        ("core", &like_metadata, "compiled nothing"),
    ] {
        let rustc = Rustc {
            crate_name,
            arguments,
        };
        let path = Location {
            path: "core::nothing".to_owned(),
            only_on: Vec::new(),
        };
        let question = |path: &Location| Question::path(path, None);
        let settled = rustc.settle(vec![path], question, |_, _| None);
        let stopped = settled.err().unwrap().to_string();
        assert!(stopped.contains(error), "{stopped}");
    }
}

/// Takes a minute and a half, 1.3 GB of memory and the component `rust-src`.
#[test]
#[ignore = "describes all of std, which is slow"]
fn every_public_item_of_std_has_an_answer() {
    let [core, alloc, std] = describe_std();
    // Its prelude takes everything from core's with `*`, but has a `panic!` of its own.
    let hidden_in_std = ["panic in v1"];
    for (files, hidden) in [
        (vec![&core], &[][..]),
        (vec![&alloc, &core], &[]),
        (vec![&std, &core, &alloc], &hidden_in_std),
    ] {
        let checked = Checked::new(&files, &[]);
        checked.assert_right(hidden);
        let report = checked.plan.to_string();
        assert_eq!(report, plan(&files, &[]).unwrap().to_string());
        // core adds these to primitive types. std's file repeats them, and alloc has no such types.
        for function in ["::primitive::bool::then`: ", " `slice::first`: "] {
            let times = report.matches(function).count();
            assert_eq!(times, usize::from(files[0] != &alloc), "{function}");
        }
        fs::write(files[0].with_extension("md"), report).unwrap();
        println!("{}", files[0].with_extension("md").display());
    }
}

/// Checks both samples at the same time: `paths` has the cases of which items a script finds, and `signatures`
/// those of what it gets for one.
fn with_each_sample(check: impl Fn(&str, Sample) + Sync) {
    thread::scope(|scope| {
        for name in ["paths", "signatures"] {
            let check = &check;
            scope.spawn(move || check(name, Sample::new(name)));
        }
    });
}

/// The report of a crate that needs no other one.
fn report_of(name: &str, source: &str) -> String {
    let dir = TempDir::new().unwrap();
    let arguments = [format!("-L{}", dir.path().display()).into()];
    let json = describe(dir.path(), name, source, &arguments);
    plan(&[json], &arguments).unwrap().to_string()
}

/// Compiles and describes a crate of this source.
fn describe(dir: &Path, name: &str, source: &str, arguments: &[OsString]) -> PathBuf {
    let file = dir.join(name).with_extension("rs");
    fs::write(&file, source).unwrap();
    compile(&file, dir, arguments, &[])
}

/// Changes one item in a file of rustdoc's.
fn change_item(file: &Path, is_meant: impl Fn(&Value) -> bool, change: impl FnOnce(&mut Value)) {
    let mut description: Value = parse(&fs::read_to_string(file).unwrap()).unwrap();
    let mut items = description["index"].as_object_mut().unwrap().values_mut();
    change(items.find(|item| is_meant(item)).unwrap());
    fs::write(file, description.to_string()).unwrap();
}

fn source(name: &str) -> PathBuf {
    Path::new(SAMPLE).join(name).with_extension("rs")
}

/// One of the samples and the crates that it uses, compiled and described.
struct Sample {
    _dir: TempDir,
    /// The sample's own is the first.
    files: Vec<PathBuf>,
    rustc_arguments: Vec<OsString>,
}

impl Sample {
    fn new(sample: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let mut files = Vec::new();
        let mut rustc_arguments = vec![format!("-L{}", dir.path().display()).into()];
        // Two versions of one crate, of which only the new one uses the other.
        for version in ["old", "new"] {
            let folder = dir.path().join(version);
            let mut arguments = rustc_arguments.clone();
            arguments.push(format!("--cfg={version}").into());
            arguments.push(format!("-Cmetadata={version}").into());
            let file = compile(&source("prices"), &folder, &arguments, &[]);
            if version == "new" {
                files.push(file); // Two files of one crate are refused.
            }
            rustc_arguments.push(format!("-L{}", folder.display()).into());
            let library = folder.join("libprices.rmeta");
            rustc_arguments.push(format!("--extern={version}={}", library.display()).into());
        }
        // A crate comes after those it uses.
        for name in ["hashbrown", "lower", "base", sample] {
            let mut arguments = rustc_arguments.clone();
            arguments.push("--cfg=feature=\"on\"".into());
            let only_described = ["--cfg=feature=\"off\""];
            let file = compile(&source(name), dir.path(), &arguments, &only_described);
            files.insert(0, file);
            let library = dir.path().join(format!("lib{name}.rmeta"));
            rustc_arguments.push(format!("--extern={name}={}", library.display()).into());
        }
        Self {
            _dir: dir,
            files,
            rustc_arguments,
        }
    }

    /// The file of the new `prices`.
    fn prices(&self) -> &Path {
        self.files.last().unwrap()
    }

    fn plan(&self) -> Plan {
        plan(&self.files, &self.rustc_arguments).unwrap()
    }
}

/// Compiles a crate into the folder, and describes it. This gives rustdoc's file.
fn compile(
    source: &Path,
    dir: &Path,
    rustc_arguments: &[OsString],
    rustdoc_arguments: &[&str],
) -> PathBuf {
    let json = [&RUSTDOC_JSON, rustdoc_arguments].concat();
    for (program, output) in [("rustc", &["--emit=metadata"][..]), ("rustdoc", &json)] {
        run(Command::new(program)
            .args(["--edition=2024", "--crate-type=lib", "--cap-lints=allow"])
            .arg(source)
            .args(output)
            .args(rustc_arguments)
            .arg("--out-dir")
            .arg(dir)
            .env("RUSTC_BOOTSTRAP", "1"));
    }
    let name = source.file_stem().unwrap();
    dir.join(name).with_extension("json")
}

const RUSTDOC_JSON: [&str; 3] = ["-Zunstable-options", "--output-format", "json"];

/// The files for core, alloc and std.
fn describe_std() -> [PathBuf; 3] {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let sysroot = String::from_utf8(sysroot.stdout).unwrap();
    let library = Path::new(sysroot.trim()).join("lib/rustlib/src/rust/library");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/std");
    ["core", "alloc", "std"].map(|name| {
        let mut command = Command::new(env!("CARGO"));
        command.args(["rustdoc", "--package", name]);
        if name == "std" {
            // Without a way to panic, std does not compile.
            command.args(["--features", "panic-unwind,backtrace"]);
        }
        run(command
            .arg("--")
            .args(RUSTDOC_JSON)
            .current_dir(&library)
            .env("CARGO_TARGET_DIR", &target)
            .env("RUSTC_BOOTSTRAP", "1"));
        target.join("doc").join(name).with_extension("json")
    })
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}

/// A crate with all that the search finds of it, and with the report's answers.
struct Checked<'a> {
    crates: Crates,
    rustc_arguments: &'a [OsString],
    found: BTreeMap<Place, Found>,
    plan: Plan,
}

impl<'a> Checked<'a> {
    fn new(files: &[impl AsRef<Path>], rustc_arguments: &'a [OsString]) -> Self {
        let crates = Crates::read(files).unwrap();
        let rustc = Rustc {
            crate_name: crates.name(),
            arguments: rustc_arguments,
        };
        let found = public_items(&crates, &rustc).unwrap();
        let plan = plan(files, rustc_arguments).unwrap();
        Self {
            crates,
            rustc_arguments,
            found,
            plan,
        }
    }

    /// `hidden` are the public items without an answer, because something else hides them.
    fn assert_right(&self, hidden: &[&str]) {
        let none: [String; 0] = [];
        assert_eq!(self.without_answer(), hidden);
        assert_eq!(self.miscounted_paths(), none);
        assert_eq!(self.repeated_paths(), none);
        assert_eq!(self.wrongly_refused(), none);
        assert_eq!(self.wrongly_called(), none);
        assert_eq!(self.wrongly_shared(), none);
    }

    /// Every path in the report, with its item.
    fn listed(&self) -> impl Iterator<Item = (&Location, &Item)> {
        let items = self.plan.items.iter();
        items.flat_map(|item| {
            let locations = iter::once(&item.location).chain(&item.also);
            locations.map(move |location| (location, item))
        })
    }

    /// The public items that the search missed. It takes one step from everything that was found, instead
    /// of following paths as the search does: what is in something public is public.
    fn without_answer(&self) -> Vec<String> {
        let Self { crates, found, .. } = self;
        let places = found.keys().flat_map(|&place| crates.every_place(place));
        let mut containers: Vec<Place> = places.collect();
        let mut seen = HashSet::new();
        let mut missed = Vec::new();
        while let Some(container) = containers.pop() {
            if !seen.insert(container) {
                continue;
            }
            for place in contents(crates, container) {
                let target = crates.leads_to(place);
                match (&crates.item(place).inner, target) {
                    // The module need not be public, but what is in there is.
                    (ItemEnum::Use(reexport), Some(module)) if reexport.is_glob => {
                        containers.push(module);
                    }
                    // rustdoc does not tell which primitive type this is, so only the name counts.
                    (ItemEnum::Use(reexport), None)
                        if self.is_listed(container, &reexport.name) => {}
                    _ if found.contains_key(&target.unwrap_or(place)) => {}
                    _ if is_repeated(crates, container, place, found) => {}
                    _ => {
                        let [item, container] =
                            [place, container].map(|place| crates.name_in_module(place).unwrap());
                        missed.push(format!("{item} in {container}"));
                    }
                }
            }
        }
        missed
    }

    /// Whether the report has something of this name in the module. If only a `*` leads there, the module has
    /// no path.
    fn is_listed(&self, module: Place, name: &str) -> bool {
        let module = self.found.get(&module).map(|found| found.best_route());
        let path = module.map(|route| route.clone().step(name).location().path);
        self.listed().any(|(location, _)| match &path {
            Some(path) => location.path == *path,
            None => location.name() == name,
        })
    }

    /// The paths that the report has more or less often than the search has found them.
    fn miscounted_paths(&self) -> Vec<String> {
        let mut times: BTreeMap<String, isize> = BTreeMap::new();
        for (&place, found) in &self.found {
            let kind = self.crates.item(place).inner.item_kind();
            for location in found.locations() {
                *times
                    .entry(format!("{kind:?} {}", location.path))
                    .or_default() += 1;
            }
        }
        for (location, item) in self.listed() {
            let entry = format!("{:?} {}", item.kind, location.path);
            *times.entry(entry).or_default() -= 1;
        }
        let wrong = times.into_iter().filter(|(_, times)| *times != 0);
        let wrong = wrong.map(|(entry, times)| {
            let what = if times > 0 { "missing" } else { "too many" };
            format!("{entry}: {} {what}", times.abs())
        });
        wrong.collect()
    }

    /// The paths that the line of one item has more than once.
    fn repeated_paths(&self) -> Vec<String> {
        let repeated = self.plan.items.iter().filter_map(|item| {
            let mut paths = HashSet::from([&item.location.path]);
            item.also.iter().find(|other| !paths.insert(&other.path))
        });
        repeated.map(|location| location.path.clone()).collect()
    }

    /// The paths that rustc accepts, although the report says that it refuses them. A function that neoc can
    /// call is not here, but in [`Self::wrongly_called`].
    fn wrongly_refused(&self) -> Vec<String> {
        let answers = self.answers();
        let refused = self.ways().filter(|(place, location)| {
            let kind = self.crates.item(*place).inner.item_kind();
            let mut answers = answers[&(&*location.path, kind as u8)].iter();
            kind != ItemKind::Primitive
                && self.calls(*place).is_empty()
                && answers.any(|answer| is_refused(answer))
        });
        let mut wrong = Vec::new();
        let question = |(place, location): &(Place, Location)| {
            let kind = self.crates.item(*place).inner.item_kind();
            Question::path(location, Some(kind))
        };
        let accepted =
            self.rustc()
                .settle(refused.collect(), question, |(_, location), refusal| {
                    // rustc has found the path if something else is wrong.
                    if let Cause::Other = refusal.cause {
                        wrong.push(location.path);
                    }
                    None
                });
        wrong.extend(
            accepted
                .unwrap()
                .into_iter()
                .map(|(_, location)| location.path),
        );
        wrong
    }

    /// The functions of which the report does not offer just the calls that rustc accepts. If another item has
    /// the same path, it offers none.
    fn wrongly_called(&self) -> Vec<String> {
        let ways = self.ways();
        let calls = ways.flat_map(|(place, location)| {
            let calls = self.calls(place).into_iter();
            calls.map(move |call| (place, location.clone(), call))
        });
        let calls: Vec<_> = calls.collect();
        let mut accepted: BTreeMap<(Place, String), Vec<Binding>> = BTreeMap::new();
        for (place, location, _) in &calls {
            accepted.insert((*place, location.path.clone()), Vec::new());
        }
        let question =
            |(_, location, call): &(Place, Location, Attempt)| Question::call(location, call);
        let settled = self.rustc().settle(calls, question, |_, _| None);
        for (place, location, call) in settled.unwrap() {
            let accepted = accepted.get_mut(&(place, location.path)).unwrap();
            accepted.push(call.into_binding().ok().unwrap());
        }
        let answers = self.answers();
        let wrong = accepted.into_iter().filter(|((_, path), accepted)| {
            let is_right = |answer: &&Answer| match answer {
                Answer::Offered(Offer::Function(offered)) => {
                    let offered = offered.iter().map(|call| &call.parameters);
                    offered.eq(accepted.iter().map(|call| &call.parameters))
                }
                _ => accepted.is_empty() != is_missing(answer, Missing::SharedName),
            };
            !answers[&(&**path, ItemKind::Function as u8)]
                .iter()
                .any(is_right)
        });
        wrong.map(|((_, path), _)| path).collect()
    }

    fn rustc(&self) -> Rustc<'_> {
        Rustc {
            crate_name: self.crates.name(),
            arguments: self.rustc_arguments,
        }
    }

    /// The answers in the report by the path and the kind. Several items can have both.
    fn answers(&self) -> HashMap<(&str, u8), Vec<&Answer>> {
        let mut answers: HashMap<_, Vec<_>> = HashMap::new();
        for (location, item) in self.listed() {
            let key = (&*location.path, item.kind as u8);
            answers.entry(key).or_default().push(&item.answer);
        }
        answers
    }

    /// Every item with every path, but not what is in a module or a type that is not there: std has 15,000
    /// functions for other processors.
    fn ways(&self) -> impl Iterator<Item = (Place, Location)> {
        let not_there = self.listed().filter(|(_, item)| {
            is_missing(&item.answer, Missing::NotCompiled) && item.kind != ItemKind::Function
        });
        let not_there: HashSet<&str> = not_there.map(|(location, _)| &*location.path).collect();
        let found = self.found.iter();
        let ways = found.flat_map(|(&place, found)| {
            let locations = found.locations();
            locations.map(move |location| (place, location))
        });
        ways.filter(move |(_, location)| {
            let container = location.path.rsplit_once("::");
            !container.is_some_and(|(container, _)| not_there.contains(container))
        })
    }

    /// The calls that the rules propose, if it is a function and nothing is missing. Whether the error has a
    /// `kind()` does not matter here.
    fn calls(&self, place: Place) -> Vec<Attempt> {
        let ItemEnum::Function(function) = &self.crates.item(place).inner else {
            return Vec::new();
        };
        let Proposal::NeedsCheck(mut calls) = propose(&self.crates, place, function) else {
            return Vec::new();
        };
        calls.retain(|call| call.missing.is_empty());
        for call in &mut calls {
            if let Some(ErrorCode::Kind { otherwise }) = &call.error {
                call.error = Some(ErrorCode::Fixed(otherwise.clone()));
            }
        }
        calls
    }

    /// The paths under which only one item would be in a Luau table, although the report says that another one
    /// has the same.
    fn wrongly_shared(&self) -> Vec<String> {
        let mut items_at: HashMap<&str, usize> = HashMap::new();
        for (location, _) in self.listed().filter(|(_, item)| is_in_a_table(item)) {
            *items_at.entry(&location.path).or_default() += 1;
        }
        let shared = self.listed().filter(|(location, item)| {
            is_missing(&item.answer, Missing::SharedName) && items_at[&*location.path] == 1
        });
        shared.map(|(location, _)| location.path.clone()).collect()
    }
}

/// Whether the answer says that rustc refuses the item.
fn is_refused(answer: &Answer) -> bool {
    let is_never = matches!(
        answer,
        Answer::Never(Never::Unstable { .. } | Never::Refused(_))
    );
    is_never || is_missing(answer, Missing::NotCompiled)
}

fn is_missing(answer: &Answer, what: Missing) -> bool {
    matches!(answer, Answer::NotYet(missing) if missing.contains(&what))
}

/// Whether the item has a place in a Luau table, or would have it if no other item had the same path.
fn is_in_a_table(item: &Item) -> bool {
    match item.kind {
        ItemKind::Function => {
            matches!(item.answer, Answer::Offered(_))
                || is_missing(&item.answer, Missing::SharedName)
        }
        ItemKind::StructField
        | ItemKind::Constant
        | ItemKind::AssocConst
        | ItemKind::Static
        | ItemKind::Macro
        | ItemKind::ProcAttribute
        | ItemKind::ProcDerive => false,
        // A `use` can be one of a macro, which is never offered.
        _ => {
            !matches!(item.answer, Answer::Never(_))
                && !is_missing(&item.answer, Missing::NotCompiled)
        }
    }
}

/// Whether the search found what this one repeats: each file has what other crates add to a primitive
/// type, and one of them is enough. The name alone does not tell which method it is: the receiver does,
/// with the place in the source, which is in one crate. Methods that a macro makes can have that in common.
fn is_repeated(
    crates: &Crates,
    primitive: Place,
    method: Place,
    found: &BTreeMap<Place, Found>,
) -> bool {
    let written = |place: Place| {
        let item = crates.item(place);
        let receiver = match crates.block_of(place) {
            Some(ItemEnum::Impl(block)) => Some(&block.for_),
            _ => None,
        };
        let reader = Reader::new(crates, place.krate, Meanings::new());
        let receiver = receiver.map(|receiver| reader.read(receiver));
        let span = item.span.as_ref();
        let source = span.map(|span| (&span.filename, span.begin));
        (&item.name, receiver, source)
    };
    let places = crates.every_place(primitive).into_iter();
    let mut methods = places.flat_map(|place| contents(crates, place));
    let this = written(method);
    crates.item(method).crate_id != 0
        && methods.any(|other| found.contains_key(&other) && written(other) == this)
}

/// The public items that are written in this one or in its `impl` blocks.
fn contents(crates: &Crates, container: Place) -> Vec<Place> {
    let item = &crates.item(container).inner;
    let parts = members(item);
    let mut ids = match item {
        ItemEnum::Module(module) => module.items.clone(),
        _ => parts.own,
    };
    for &id in parts.implementations {
        if let ItemEnum::Impl(block) = &crates.item(Place { id, ..container }).inner
            && block.trait_.is_none()
        {
            ids.extend(&block.items);
        }
    }
    let mut places: Vec<Place> = ids.iter().map(|&id| Place { id, ..container }).collect();
    places.retain(|&place| is_public(crates.item(place)) && crates.name_in_module(place).is_some());
    places
}
