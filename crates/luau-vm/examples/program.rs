//! A program with functions for scripts:
//! `program [--time MS] [--memory MIB] [--request MS] low-level|typed FILE...` runs the files, one after the
//! other in one VM.

use std::{
    env,
    error::Error,
    ffi::CString,
    fmt, fs, io,
    iter::Peekable,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::Duration,
};

use luau_vm::{
    CountingAllocator, ErrorCode, Everything, Files, Limits, Module, Object, Vm, request_functions,
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

type Outcome<T = ExitCode> = Result<T, Box<dyn Error + Send + Sync>>;

fn main() -> Outcome {
    let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
    thread.spawn(run)?.join().unwrap()
}

fn run() -> Outcome {
    let mut vm = Vm::new()?;
    let mut arguments = env::args().skip(1).peekable();
    vm.limit(limits_from(&mut arguments)?);
    match arguments.next().as_deref() {
        Some("low-level") => register_low_level(&mut vm)?,
        Some("typed") => offer_typed(&mut vm)?,
        _ => {
            return Err(
                "usage: program [--time MS] [--memory MIB] [--request MS] low-level|typed FILE..."
                    .into(),
            );
        }
    }

    let mut status = ExitCode::SUCCESS;
    for file in arguments {
        let name = CString::new(format!("@{file}"))?;
        if let Err(error) = vm.run(&name, &fs::read(file)?) {
            eprintln!("{error}");
            status = ExitCode::FAILURE;
        }
    }
    Ok(status)
}

/// Takes the flags at the start of the arguments.
fn limits_from(arguments: &mut Peekable<impl Iterator<Item = String>>) -> Outcome<Limits> {
    let mut limits = Limits::default();
    while let Some(flag) = arguments.next_if(|argument| argument.starts_with("--")) {
        let value = arguments.next().ok_or("a limit needs a value")?;
        match &*flag {
            "--time" => limits.time = Some(Duration::from_millis(value.parse()?)),
            "--request" => limits.request = Some(Duration::from_millis(value.parse()?)),
            "--memory" => {
                let bytes = value.parse::<usize>()?.checked_mul(1 << 20);
                limits.memory = Some(bytes.ok_or("the limit is more than memory can be")?);
            }
            _ => return Err(format!("no limit {flag}").into()),
        }
    }
    Ok(limits)
}

/// A program would keep this for its own Luau files.
const REQUESTS: Module = Module {
    name: c"@program/requests",
    functions: request_functions,
    modules: Vec::new,
    refused: Vec::new,
    methods_of: None,
};

/// Scripts can load the modules, and no files.
struct NoFiles;

impl Files for NoFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.to_owned())
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, _: &Path) -> Option<PathBuf> {
        None
    }

    fn is_directory(&self, _: &Path) -> bool {
        false
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn offer_typed(vm: &mut Vm) -> Result<(), luau_vm::Error> {
    vm.add_require(NoFiles, &[REQUESTS], Everything)?;
    vm.offer(c"copies", copies)?;
    vm.offer(c"load", load)?;
    vm.offer(c"broken", broken)?;
    vm.offer(c"opposite", |answer: bool| !answer)?;
    vm.offer(c"reversed", reversed)?;
    vm.offer(c"words", words)?;
    vm.offer(c"joined", joined)?;
    vm.offer(c"largest", || u64::MAX)?;
    vm.offer(c"smallest", || i64::MIN)?;
    vm.offer(c"half", |count: u64| count / 2)?;
    vm.offer(c"basket", || Object::new(Basket(Vec::new())))?;
    vm.offer(c"put", |basket: &mut Basket, fruit: &str| {
        basket.0.push(fruit.to_owned())
    })?;
    vm.offer(c"count", |basket: &Basket| basket.0.len())?;
    vm.offer(c"first", Basket::first)?;
    vm.offer(c"pour", |from: &mut Basket, into: &mut Basket| {
        into.0.append(&mut from.0)
    })?;
    vm.offer(c"same", |one: &Basket, other: &Basket| one.0 == other.0)?;
    vm.offer(c"sell", |basket: Object<Basket>, price: u32| {
        basket.into_inner().0.len() * price as usize
    })?;
    // Beyond 2^53, so a script that calls it gets an error.
    vm.offer(c"last_position", || usize::MAX)?;
    vm.offer_async(c"fetch", fetch)
}

async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError> {
    tokio::time::sleep(Duration::from_millis(milliseconds.into())).await;
    if name == "figs" {
        return Err(LoadError(name.to_owned()));
    }
    Ok(format!("fresh {name}"))
}

/// With the names of fruits.
struct Basket(Vec<String>);

impl Basket {
    fn first(&self) -> &str {
        self.0.first().expect("it is empty")
    }
}

fn copies(text: &str, count: u32) -> String {
    text.repeat(count as usize)
}

fn reversed(text: &[u8]) -> Vec<u8> {
    text.iter().rev().copied().collect()
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn joined(words: Vec<&str>, separator: Option<&str>) -> String {
    /// Luau's own limit for a text, `MAXSSIZE`.
    const MAX_SIZE: usize = 1 << 30;

    let separator = separator.unwrap_or(" ");
    // A script can name one long text many times. As with any panic, it gets an error.
    let separators = separator.len().checked_mul(words.len().saturating_sub(1));
    let mut sizes = words.iter().map(|word| word.len());
    let size = separators.and_then(|size| sizes.try_fold(size, usize::checked_add));
    let size = size
        .filter(|&size| size <= MAX_SIZE)
        .expect("the text would be too long");
    let mut text = String::new();
    text.try_reserve_exact(size)
        .expect("there is no memory for the text");
    for (place, word) in words.iter().enumerate() {
        if place > 0 {
            text += separator;
        }
        text += word;
    }
    text
}

fn load(name: &str) -> Result<String, LoadError> {
    Err(LoadError(name.to_owned()))
}

struct LoadError(String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "there are no {}", self.0)
    }
}

impl ErrorCode for LoadError {
    fn code(&self) -> &str {
        "not_found"
    }
}

fn broken() {
    panic!("a bug")
}

/// Functions that read their arguments one by one.
fn register_low_level(vm: &mut Vm) -> Result<(), luau_vm::Error> {
    vm.register(c"add", |state| {
        let sum = state.number(1) + state.number(2);
        state.return_number(sum)
    })?;
    vm.register(c"size", |state| {
        let size = state.text(1).len();
        state.return_number(size as f64)
    })?;
    vm.register(c"fail", |state| state.raise("not today"))?;
    vm.register(c"broken", |_| panic!("a bug"))
}
