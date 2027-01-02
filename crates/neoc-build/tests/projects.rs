//! Builds projects as their authors do, with `cargo build` alone, and runs scripts with what comes out. The numbers such as P5 are those of the bugs
//! in `prototypes/cargo-native-modules/README.md`.

use std::{
    cell::RefCell,
    env,
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use luau_vm::{Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use tempfile::TempDir;

const WORKSPACE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The dependencies are built once for all tests. Each project has a name of its own, and so its own files there.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/projects");

struct Project {
    folder: TempDir,
    name: &'static str,
}

impl Project {
    /// With this text in the attribute's module.
    fn new(name: &'static str, module: &str) -> Self {
        let folder = TempDir::new().unwrap();
        let project = Self { folder, name };
        project.write_manifest("crate-type = ['cdylib']", "");
        // Its crates are in cargo's cache already.
        let lock = Path::new(WORKSPACE).join("Cargo.lock");
        fs::copy(lock, project.path("Cargo.lock")).unwrap();
        project.write("build.rs", "fn main() {\n    neoc_build::setup();\n}\n");
        project.write_module(module);
        project
    }

    fn write_manifest(&self, library: &str, more: &str) {
        let name = self.name;
        let [build, module] = ["neoc-build", "neoc-module"]
            .map(|name| Path::new(WORKSPACE).join("crates").join(name));
        let manifest = format!(
            "[package]\nname = {name:?}\nversion = '0.1.0'\nedition = '2024'\n\n[workspace]\n\n[lib]\n{library}\n\n\
             [build-dependencies]\nneoc-build = {{ path = {build:?} }}\n\n\
             [dependencies]\nneoc-module = {{ path = {module:?} }}\n{more}\n"
        );
        self.write("Cargo.toml", &manifest);
    }

    /// The module begins in the third line.
    fn write_module(&self, module: &str) {
        let text = format!("#[neoc_module::module]\nmod own {{\n{module}\n}}\n");
        self.write("src/lib.rs", &text);
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn cargo(&self, arguments: &[&str]) -> Command {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args(arguments).current_dir(self.folder.path());
        cargo.env("CARGO_TARGET_DIR", TARGET);
        cargo.env_remove("RUSTFLAGS");
        cargo
    }

    fn build_well(&self, arguments: &[&str]) -> String {
        succeed(self.cargo(&[&["build"], arguments].concat()))
    }

    /// What cargo says about a build that fails.
    fn build_badly(&self) -> String {
        let output = self.cargo(&["build"]).output().unwrap();
        let text = stderr(&output);
        assert!(!output.status.success(), "{text}");
        text
    }

    /// The folder of the module after `cargo build`.
    fn module(&self) -> PathBuf {
        self.module_in("debug")
    }

    fn module_in(&self, profile: &str) -> PathBuf {
        Path::new(TARGET).join(profile).join("neoc").join(self.name)
    }

    /// Where neoc finds the library.
    fn library(&self) -> PathBuf {
        library_of(&self.module())
    }

    fn types(&self) -> String {
        fs::read_to_string(self.module().join("native.luau")).unwrap()
    }

    fn run(&self, script: &str) {
        run(&self.module(), script).unwrap();
    }

    /// The script is right for both of Luau's type checkers.
    fn check(&self, script: &str) {
        let types = self.types();
        self.write("checked/own/native.luau", &types);
        let script = format!("--!strict\nlocal own = require('./own/native')\n{script}");
        self.write("checked/main.luau", &script);
        for solver in ["--solver=new", "--solver=old"] {
            let mut checker = Command::new(env!("CARGO"));
            checker.args(["run", "--quiet", "--locked", "--package=luau-analyze"]);
            checker.arg("--manifest-path");
            checker.arg(Path::new(WORKSPACE).join("Cargo.toml"));
            checker.args(["--", solver, "main.luau", "own/native.luau"]);
            let output = checker.current_dir(self.path("checked")).output().unwrap();
            let said = format!(
                "{}{}",
                stderr(&output),
                String::from_utf8_lossy(&output.stdout)
            );
            assert!(output.status.success(), "{solver}: {said}\n{types}");
        }
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn succeed(mut command: Command) -> String {
    let output = command.output().unwrap();
    let text = stderr(&output);
    assert!(output.status.success(), "{text}");
    text
}

fn library_of(module: &Path) -> PathBuf {
    let location = fs::read_to_string(module.join("native.library")).unwrap();
    module.join(location)
}

/// Runs a script for which `own` is the module in this folder. Returns what it prints.
fn run(module: &Path, script: &str) -> Result<Vec<String>, String> {
    let name = module.file_name().unwrap().to_str().unwrap();
    let script = format!("local own = require('../{name}/native')\n{script}");
    run_beside(module, &script)
}

/// From a folder beside that of the module.
fn run_beside(module: &Path, script: &str) -> Result<Vec<String>, String> {
    let folder = TempDir::new_in(module.parent().unwrap()).unwrap();
    run_file(&folder.path().join("main.luau"), script)
}

/// What tells a process of this test to run a script, and where to write what came out.
const SCRIPT: &str = "NEOC_BUILD_TEST_SCRIPT";

/// In a process of its own, since a library stays loaded, and a later build of it would count for nothing.
fn run_file(file: &Path, script: &str) -> Result<Vec<String>, String> {
    fs::write(file, script).unwrap();
    let mut test = Command::new(env::current_exe().unwrap());
    test.args(["--exact", "runs_the_script_of_another_test"]);
    succeed({
        test.env(SCRIPT, file);
        test
    });
    let result = fs::read_to_string(file.with_extension("txt")).unwrap();
    let (is_right, said) = result.split_once('\n').unwrap();
    if is_right == "true" {
        Ok(said.lines().map(str::to_owned).collect())
    } else {
        Err(said.to_owned())
    }
}

thread_local! {
    static PRINTED: RefCell<String> = const { RefCell::new(String::new()) };
}

#[test]
fn runs_the_script_of_another_test() {
    let Some(file) = env::var_os(SCRIPT).map(PathBuf::from) else {
        return;
    };
    let script = fs::read(&file).unwrap();
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[], Everything).unwrap();
    let note = |line: &str| PRINTED.with_borrow_mut(|all| *all += &format!("{line}\n"));
    vm.offer(c"note", note).unwrap();
    let result = match vm.run(&name, &script) {
        Ok(()) => format!("true\n{}", PRINTED.take()),
        Err(error) => format!("false\n{error}"),
    };
    fs::write(file.with_extension("txt"), result).unwrap();
}

const EVERY_KIND: &str = r#"
    //! All that a function can have.

    pub fn nothing() {}
    pub fn not(one: bool) -> bool { !one }
    pub fn half(one: f64) -> f64 { one / 2.0 }
    pub fn small(a: u8, b: u16, c: u32, d: i8, e: i16, f: i32) -> i32 {
        i32::from(a) + i32::from(b) + c as i32 + i32::from(d) + i32::from(e) + f
    }
    pub fn size(one: usize, other: isize) -> isize { one as isize + other }
    pub fn next_u64(one: u64) -> u64 { one + 1 }
    pub fn next_i64(one: Option<i64>) -> Option<i64> { one.map(|one| one + 1) }
    /** Takes what it
        is given. */
    pub fn joined(text: String, others: Vec<String>, last: Option<String>) -> String {
        format!("{text}{}{}", others.concat(), last.unwrap_or_default())
    }
    pub fn borrowed<'a>(texts: Vec<&'a str>, _: &str) -> Vec<&'a str> { texts }
    pub fn longest(texts: Vec<&str>) -> Option<&str> { texts.into_iter().max_by_key(|one| one.len()) }
    pub fn bytes(one: &[u8], other: Vec<u8>, more: Option<Vec<Vec<u8>>>) -> Vec<u8> {
        [one, &other, &more.unwrap_or_default().concat()].concat()
    }
    pub fn rest(text: &[u8]) -> &[u8] { &text[1..] }
    /// It is borrowed from the one that is not copied.
    pub fn part(prefix: String, text: &str) -> Option<&str> { text.strip_prefix(&*prefix) }
    pub fn version() -> &'static str { "1.0" }
    pub fn names() -> (Vec<&'static str>, Option<&'static str>) { (vec!["a", "b"], Some("c")) }
    pub fn split(text: &str) -> Option<(&str, u32)> { text.split_once(':').map(|(name, _)| (name, 1)) }
    pub fn some(there: bool) -> (Option<u64>, bool) { (there.then_some(7), there) }
    pub fn eight(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32) -> (u32, u32, u32, u32, u32, u32, u32, u32) {
        (a, b, c, d, e, f, g, h)
    }
    pub fn fail(how: &str) -> Result<(), String> { Err(how.to_owned()) }
    pub fn panic() { panic!("no pears") }
"#;

const TYPES_OF_EVERY_KIND: &str = "
--- All that a function can have.
return (nil :: any) :: {
    nothing: () -> (),
    [\"not\"]: (one: boolean) -> boolean,
    half: (one: number) -> number,
    small: (a: number, b: number, c: number, d: number, e: number, f: number) -> number,
    size: (one: number, other: number) -> number,
    next_u64: (one: number | u64) -> u64,
    next_i64: (one: (number | i64)?) -> i64?,
    --- Takes what it
    --- is given.
    joined: (text: string, others: {string}, last: string?) -> string,
    borrowed: (texts: {string}, _: string) -> {string},
    longest: (texts: {string}) -> string?,
    bytes: (one: string, other: string, more: {string}?) -> string,
    rest: (text: string) -> string,
    --- It is borrowed from the one that is not copied.
    part: (prefix: string, text: string) -> string?,
    version: () -> string,
    names: () -> ({string}, string?),
    split: (text: string) -> (string?, number?),
    some: (there: boolean) -> (u64?, boolean),
    eight: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) -> \
(number, number, number, number, number, number, number, number),
    fail: (how: string) -> (),
    panic: () -> (),
}
";

/// P4 is `split`, and the 64-bit integers are here too.
#[test]
fn a_script_gets_every_kind_of_value() {
    let project = Project::new("every-kind", EVERY_KIND);
    project.build_well(&[]);
    let types = project.types();
    let (_, functions) = types.split_once("}))\n\nexport").unwrap_or(("", &types));
    assert!(functions.ends_with(TYPES_OF_EVERY_KIND), "{types}");
    assert!(types.contains("export type u64 ="), "{types}");

    let script = r##"
        own.nothing()
        assert(own["not"](false) and own.half(3) == 1.5)
        assert(own.small(1, 2, 3, -4, -5, 6) == 3 and own.size(3, -5) == -2)
        assert(tostring(own.next_u64(own.next_u64(1))) == "3")
        local big = own.next_i64(5)
        assert(big and tostring(own.next_i64(big)) == "7" and own.next_i64() == nil)
        assert(own.joined("a", { "b", "c" }, "d") == "abcd" and own.joined("a", {}) == "a")
        assert(table.concat(own.borrowed({ "x", "y" }, ""), "+") == "x+y")
        assert(own.longest({ "a", "bcd", "ef" }) == "bcd")
        assert(own.bytes("\xff", "b", { "c", "\0" }) == "\xffbc\0" and own.rest("\xffab") == "ab")
        assert(own.part("re", "red") == "d" and own.part("x", "red") == nil)
        assert(own.version() == "1.0")
        local names, last = own.names()
        assert(table.concat(names) == "ab" and last == "c")
        local name, count = own.split("pears:3")
        assert(name == "pears" and count == 1)
        local seven, is_there = own.some(true)
        assert(seven and tostring(seven) == "7" and is_there)
        assert(select("#", own.eight(1, 2, 3, 4, 5, 6, 7, 8)) == 8)
    "##;
    project.check(script);
    project.run(script);
    project.run(
        r##"
        -- Luau sees one nil for both.
        assert(select("#", own.split("pears")) == 1)
        local ok, problem = pcall(own.fail, "sold out")
        assert(not ok and problem.code == "error" and problem.message == "sold out")
        local ok, problem = pcall(own.panic)
        assert(not ok and tostring(problem):find("no pears"))
        local ok = pcall(own.half, {})
        assert(not ok)
    "##,
    );
}

#[test]
fn names_and_conditions_are_those_of_luau_and_of_rustc() {
    let here = env::consts::OS;
    // P1, P2 and P3.
    let project = Project::new(
        "names",
        &format!(
            "
    pub fn end(r#type: u32, r#in: u32, function: u32) -> u32 {{ r#type + r#in + function }}
    pub fn r#type() {{}}
    #[cfg(target_os = {here:?})]
    pub fn size() -> u32 {{ 1 }}
    #[cfg(not(target_os = {here:?}))]
    pub fn size() -> NotThere {{ 2 }}
    #[cfg(not(target_os = {here:?}))]
    pub struct NotThere;
    #[cfg_attr(all(), doc = \"Only here.\", inline)]
    #[cfg(feature = \"more\")]
    pub fn more() {{}}
    /// Inside.
    pub mod repeat {{
        #![cfg(all())]
        pub fn inner() -> u32 {{ super::hidden() + deeper::deepest() }}
        pub mod deeper {{ pub fn deepest() -> u32 {{ 1 }} }}
        pub mod later {{}}
        mod private {{ pub fn hidden() {{}} }}
    }}
    #[cfg(any())]
    pub mod gone {{ pub fn lost() {{}} }}
    pub(crate) struct Inside;
    fn hidden() -> u32 {{ 3 }}
    thread_local! {{ static COUNT: u32 = 1; }}"
        ),
    );
    project.write_manifest(
        "crate-type = ['cdylib', 'rlib']",
        "[features]\ndefault = ['more']\nmore = []",
    );
    project.build_well(&[]);
    let expected = "return (nil :: any) :: {
    [\"end\"]: (type: number, number, number) -> number,
    type: () -> (),
    size: () -> number,
    --- Only here.
    more: () -> (),
    --- Inside.
    [\"repeat\"]: {
        inner: () -> number,
        deeper: {
            deepest: () -> number,
        },
        later: {
        },
    },
}
";
    let types = project.types();
    assert!(types.ends_with(expected), "{types}");
    let script =
        "assert(own['end'](1, 2, 3) == 6 and own.size() == 1 and own['repeat'].inner() == 4)
own.more()
own.type()";
    project.check(script);
    project.run(script);
}

/// What one line of a module is refused for.
const REFUSED: &[(&str, &str)] = &[
    (
        "pub const MOST: u32 = 1;",
        "scripts cannot get a constant yet",
    ),
    ("pub static MOST: u32 = 1;", "scripts cannot get a static"),
    (
        "pub struct Basket;",
        "scripts cannot get a type of one's own yet",
    ),
    (
        "pub enum Fruit { Pear }",
        "scripts cannot get a type of one's own yet",
    ),
    (
        "pub type Name = String;",
        "scripts cannot get a type of one's own yet",
    ),
    ("pub trait Ripe {}", "scripts cannot get a trait"),
    (
        "pub use std::fs::read;",
        "scripts cannot get what is named here",
    ),
    (
        "unsafe extern \"C\" { pub safe fn abs(one: i32) -> i32; }",
        "scripts cannot get a foreign item",
    ),
    (
        "include!(\"more.rs\");",
        "this does not see what a macro makes",
    ),
    (
        "macro_rules! make { () => { pub fn made() {} } } make!();",
        "this does not see what a macro makes",
    ),
    (
        "thread_local! { pub static COUNT: u32 = 1; }",
        "this does not see what a macro makes",
    ),
    (
        "pub fn f(one: char) {}",
        "scripts have `&str` or `String` for this",
    ),
    ("pub fn f(one: f32) {}", "scripts have `f64` for this"),
    (
        "pub fn f() -> std::time::Duration { todo!() }",
        "scripts have no type for this",
    ),
    (
        "pub fn f(one: &mut String) {}",
        "scripts have no type for this",
    ),
    (
        "pub fn f(one: &'static str) {}",
        "only there during the call",
    ),
    (
        "pub fn f(one: (u32, u32)) {}",
        "write an argument for each value",
    ),
    (
        "pub fn f((one, other): (u32, u32)) {}",
        "scripts need a name for this argument",
    ),
    ("pub fn f() -> Vec<u32> { vec![] }", "a list of texts"),
    (
        "pub fn f() -> Option<Option<u32>> { None }",
        "scripts cannot tell this from what is around it",
    ),
    (
        "pub fn f() -> Option<Result<u32, String>> { None }",
        "can only be around all",
    ),
    (
        "pub fn f() -> std::fmt::Result { Ok(()) }",
        "write `Result<T, E>`",
    ),
    ("pub fn f() -> (u32,) { (1,) }", "up to 8 results"),
    ("pub fn f<T>(one: T) {}", "a generic function"),
    ("pub async fn f() {}", "an `async` function yet"),
    ("pub unsafe fn f() {}", "an `unsafe` function"),
    ("pub extern \"C\" fn f() {}", "an `extern` function"),
    ("pub extern fn f() {}", "an `extern` function"),
    (
        "pub fn f(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8, i: u8) {}",
        "up to 8 arguments",
    ),
    ("pub fn f() {} pub mod f {}", "scripts have one `f`"),
    (
        "#[doc = include_str!(\"lib.rs\")] pub fn f() {}",
        "documentation that is written here",
    ),
    (
        "pub fn f(#[cfg(all())] one: u32) {}",
        "put the condition on the whole function",
    ),
];

/// What only rustc finds, which it does if there is no other error.
const REFUSED_BY_RUSTC: &[(&str, &str)] = &[
    (
        "pub fn f() -> Result<(), ()> { Ok(()) }",
        "scripts cannot be told about the error `()`",
    ),
    (
        "pub(crate) struct String; pub fn f(one: String) {}",
        "mismatched types",
    ),
];

/// P1: nothing is missing in silence.
#[test]
fn what_cannot_be_offered_is_an_error_at_its_place() {
    // Each line is a module of its own in here, and all are told at once.
    let lines = REFUSED.iter().enumerate();
    let lines = lines.map(|(index, (line, _))| format!("    pub mod m{index} {{ {line} }}"));
    let project = Project::new("refused", &lines.collect::<Vec<_>>().join("\n"));
    project.write("src/more.rs", "pub fn more() {}");
    refuses(&project, REFUSED);
    for refused in REFUSED_BY_RUSTC {
        project.write_module(refused.0);
        refuses(&project, &[*refused]);
    }
    // P9: what only the module uses does not seem unused after an error.
    project.write_manifest("crate-type = ['cdylib']", "heck = '0.5'");
    project.write_module("use heck::ToSnakeCase as _;\npub fn f(one: &str) -> String { one.to_snake_case() }\npub fn g(_: char) {}");
    let text = project.build_badly();
    assert!(
        !text.contains("unused_dependencies") && !text.contains("heck"),
        "{text}"
    );
}

/// The module has these from its first line on, one in each.
fn refuses(project: &Project, refused: &[(&str, &str)]) {
    let output = project
        .cargo(&["check", "--message-format=short"])
        .output()
        .unwrap();
    let text = stderr(&output);
    assert!(!output.status.success(), "{text}");
    for (index, (line, expected)) in refused.iter().enumerate() {
        let place = format!("lib.rs:{}:", index + 3);
        let mut errors = text
            .lines()
            .filter(|said| said.contains(&place) && said.contains("error"));
        assert!(errors.any(|said| said.contains(expected)), "{line}: {text}");
    }
}

#[test]
fn a_project_that_is_not_complete_says_what_is_missing() {
    let project = Project::new("incomplete", "pub fn f() {}");
    project.write("build.rs", "fn main() {}");
    let text = project.build_badly();
    assert!(text.contains("calls `neoc_build::setup()`"), "{text}");

    project.write("build.rs", "fn main() { neoc_build::setup(); }");
    project.write_manifest("", "");
    let text = project.build_badly();
    assert!(text.contains("crate-type = [\"cdylib\"]"), "{text}");

    project.write_manifest("crate-type = ['cdylib']", "");
    project.write("src/lib.rs", "#[neoc_module::module(own)] mod own {}");
    let text = project.build_badly();
    assert!(
        text.contains("the only option is `own_allocator`"),
        "{text}"
    );

    let twice = "#[neoc_module::module] mod a {}\nmod b { #[neoc_module::module] mod c {} }";
    project.write("src/lib.rs", twice);
    let text = project.build_badly();
    assert!(
        text.contains("multiple global allocators") && text.contains("mod c"),
        "{text}"
    );
}

/// Or a panic would end the program.
#[test]
fn a_build_that_aborts_on_a_panic_is_refused() {
    let project = Project::new("aborting", "pub fn f() {}");
    let profile = "[profile.dev]\npanic = 'abort'";
    project.write_manifest("crate-type = ['cdylib']", profile);
    let text = project.build_badly();
    assert!(
        text.contains("neoc-module needs panic = \"unwind\""),
        "{text}"
    );
}

/// P8: as the bindgen gives them.
#[test]
fn an_error_has_the_code_of_its_kind_or_its_type() {
    let project = Project::new(
        "codes",
        r#"
    use std::{error::Error, fmt, num::{ParseFloatError, ParseIntError}};
    pub fn read(path: &str) -> std::io::Result<String> { std::fs::read_to_string(path) }
    pub fn whole(text: &str) -> Result<u32, ParseIntError> { text.parse() }
    pub fn number(text: &str) -> Result<f64, ParseFloatError> { text.parse() }
    pub fn any(text: &str) -> Result<bool, Box<dyn Error>> { Ok(text.parse()?) }
    pub(crate) struct SoldOut;
    impl fmt::Display for SoldOut {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("no pears") }
    }
    impl neoc_module::ErrorCode for SoldOut {
        fn code(&self) -> &str { "sold_out" }
    }
    pub fn buy() -> Result<(), SoldOut> { Err(SoldOut) }
    pub(crate) struct Spoiled;
    impl fmt::Display for Spoiled {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("old pears") }
    }
    pub fn eat() -> Result<(), Spoiled> { Err(Spoiled) }
    pub fn buy_boxed() -> Result<(), Box<SoldOut>> { Err(Box::new(SoldOut)) }
    pub fn whole_boxed(text: &str) -> Result<u32, Box<ParseIntError>> { Ok(text.parse()?) }
    pub fn number_boxed(text: &str) -> Result<f64, Box<ParseFloatError>> { Ok(text.parse()?) }"#,
    );
    project.build_well(&[]);
    project.run(
        r#"
        local function code(f, ...)
            local ok, problem = pcall(f, ...)
            assert(not ok)
            return problem.code
        end
        assert(code(own.read, "missing.txt") == "not_found")
        assert(code(own.whole, "") == "empty" and code(own.whole, "x") == "invalid_digit")
        assert(code(own.number, "x") == "parse_float_error")
        assert(code(own.any, "x") == "error")
        assert(code(own.buy) == "sold_out")
        assert(code(own.eat) == "spoiled")
        -- A box changes nothing.
        assert(code(own.buy_boxed) == "sold_out")
        assert(code(own.whole_boxed, "x") == "invalid_digit")
        assert(code(own.number_boxed, "x") == "parse_float_error")
    "#,
    );
}

/// P7: neoc sees what the library holds.
#[test]
fn the_library_counts_what_it_holds() {
    let module = "
    pub fn hold(size: usize) { std::mem::forget(std::hint::black_box(Vec::<u8>::with_capacity(size))); }
    pub fn held() -> isize { neoc_module::held().load(std::sync::atomic::Ordering::Relaxed) }";
    let holds = "local before = own.held()
own.hold(1000000)
assert((own.held() - before >= 1000000) == ";
    let project = Project::new("counted", module);
    project.build_well(&[]);
    project.run(&format!("{holds}true)"));

    let project = Project::new("uncounted", "");
    let text = format!(
        "#[global_allocator]\nstatic OWN: std::alloc::System = std::alloc::System;\n\
         #[neoc_module::module(own_allocator)]\nmod own {{ {module} }}"
    );
    project.write("src/lib.rs", &text);
    project.build_well(&[]);
    project.run(&format!("{holds}false)"));
}

#[test]
fn a_build_without_a_change_does_nothing() {
    let project = Project::new("unchanged", "pub fn one() -> u32 { 1 }");
    project.build_well(&[]);
    for _ in 0..2 {
        let text = project.build_well(&[]);
        assert!(!text.contains("Compiling"), "{text}");
    }
    // P5: what is gone comes back.
    let names = ["native.luau", "native.library"];
    let read = || names.map(|name| fs::read_to_string(project.module().join(name)).unwrap());
    let before = read();
    for name in names {
        fs::remove_file(project.module().join(name)).unwrap();
        project.build_well(&[]);
        assert_eq!(read(), before);
    }
    fs::remove_dir_all(project.module()).unwrap();
    project.build_well(&[]);
    assert_eq!(read(), before);
    project.run("assert(own.one() == 1)");
    let text = project.build_well(&[]);
    assert!(!text.contains("Compiling"), "{text}");
}

/// P6. The types are those of the library, or neoc does not take them.
#[test]
fn the_types_fit_the_library() {
    let project = Project::new(
        "fitting",
        "pub fn one() -> u32 { 1 }\n#[cfg(feature = \"more\")] pub fn more() {}",
    );
    project.write_manifest("crate-type = ['cdylib']", "[features]\nmore = []");
    project.build_well(&[]);
    let before = project.types();

    // Neither makes a library.
    project.write_module(
        "pub fn one() -> u32 { 1 }\n#[cfg(test)] pub fn only_in_a_test() {}\npub fn two() {}",
    );
    succeed(project.cargo(&["check"]));
    succeed(project.cargo(&["test", "--no-run"]));
    let types = project.types();
    assert!(!types.contains("only_in_a_test"), "{types}");

    let library = project.library();
    let good = fs::read(&library).unwrap();
    // After any failed build, there is no library. Cargo deletes it first.
    for wrong in [
        "pub fn two() -> char { '2' }",
        "pub fn two() -> u32 { \"\" }",
    ] {
        project.write_module(wrong);
        project.build_badly();
        let problem = run(&project.module(), "").unwrap_err();
        assert!(
            problem.contains("is not there. Run `cargo build`"),
            "{problem}"
        );
    }
    // As on Windows, which deletes none that a program has loaded. What counts is what the file with the types says.
    fs::write(&library, good).unwrap();
    let problem = run(&project.module(), "").unwrap_err();
    assert!(problem.contains("built with other types"), "{problem}");
    fs::write(project.module().join("native.luau"), &before).unwrap();
    project.run("assert(own.one() == 1)");

    // Another build of the same library, and back. Cargo has both.
    project.write_module("pub fn one() -> u32 { 1 }\n#[cfg(feature = \"more\")] pub fn more() {}");
    for _ in 0..2 {
        project.build_well(&["--features=more"]);
        project.run("own.more()");
        project.build_well(&[]);
        project.run("assert(own.one() == 1 and not pcall(function() own.more() end))");
    }
    assert_eq!(project.types(), before);
}

/// P10 and P12: the folder is found wherever cargo builds, and neoc finds the library without a link to it.
#[test]
fn a_module_is_found_wherever_cargo_builds() {
    let project = Project::new("anywhere", "pub fn one() -> u32 { 1 }");
    project.write_manifest(
        "crate-type = ['cdylib']",
        "[profile.dist]\ninherits = 'release'",
    );
    project.build_well(&["--profile=dist"]);
    run(&project.module_in("dist"), "assert(own.one() == 1)").unwrap();

    let host = host();
    project.build_well(&["--target", &host]);
    let module = project.module_in(&format!("{host}/debug"));
    run(&module, "assert(own.one() == 1)").unwrap();

    // Cargo's own folder, and another one for what it builds on the way.
    let mut cargo = project.cargo(&["build"]);
    cargo.env_remove("CARGO_TARGET_DIR");
    cargo.env("CARGO_BUILD_BUILD_DIR", project.path("elsewhere"));
    succeed(cargo);
    let module = project.path("target/debug/neoc/anywhere");
    run(&module, "assert(own.one() == 1)").unwrap();

    // All of it under another path.
    let moved = project.path("moved");
    let mut cargo = project.cargo(&["build", "--target-dir", "before"]);
    cargo.env_remove("CARGO_TARGET_DIR");
    succeed(cargo);
    fs::rename(project.path("before"), &moved).unwrap();
    run(&moved.join("debug/neoc/anywhere"), "assert(own.one() == 1)").unwrap();

    // The library is gone.
    let module = moved.join("debug/neoc/anywhere");
    fs::remove_file(library_of(&module)).unwrap();
    let problem = run(&module, "").unwrap_err();
    assert!(
        problem.contains("is not there. Run `cargo build`"),
        "{problem}"
    );
}

fn host() -> String {
    let output = Command::new("rustc").arg("-vV").output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let host = text.lines().find_map(|line| line.strip_prefix("host: "));
    host.unwrap().to_owned()
}

/// The example says behind `-->` what each line prints.
#[test]
fn the_example_does_what_it_says() {
    let example = Path::new(WORKSPACE).join("examples/shop");
    let read = |name: &str| fs::read_to_string(example.join(name)).unwrap();
    let project = Project::new("shop", "");
    let crates = Path::new(WORKSPACE).join("crates").canonicalize().unwrap();
    // TOML takes `/` in a path on every system, but Windows not behind the start of a full path that it gives.
    let crates = crates
        .to_str()
        .unwrap()
        .replace("\\\\?\\", "")
        .replace('\\', "/");
    project.write(
        "Cargo.toml",
        &read("Cargo.toml").replace("../../crates", &crates),
    );
    project.write("build.rs", &read("build.rs"));
    project.write("src/lib.rs", &read("src/lib.rs"));
    // As the example says for where `CARGO_TARGET_DIR` is set, which it is here.
    project.build_well(&["--target-dir", "target"]);
    let script = read("main.luau");
    let expected = script.lines().filter_map(|line| line.split_once("--> "));
    let expected: Vec<_> = expected.map(|(_, printed)| printed).collect();
    let print = "local function print(...)
    local all = table.pack(...)
    for index = 1, all.n do all[index] = tostring(all[index]) end
    note(table.concat(all, ' '))
end\n";
    let printed = run_file(&project.path("main.luau"), &format!("{print}{script}"));
    assert_eq!(printed.unwrap(), expected);
}
