//! Asks rustc about the paths and the calls that the rules propose.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    io::Write,
    iter,
    process::{Command, Output, Stdio},
};

use rustdoc_types::ItemKind;
use serde_json::Value;

use crate::{
    functions::Attempt,
    plan::{ErrorCode, Gives, Location, Missing, Never, Takes, in_one_line, in_rust},
};

/// What to ask, in parts. Each has lines of its own, so the line of an error tells what is refused.
pub struct Question(Vec<(Part, String)>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The path, or the call with its arguments and its result.
    Itself,
    /// That what it fails with implements `Error`, and has a `kind()` to print if the binding uses that.
    Error,
}

pub struct Refusal {
    /// The first part that is refused.
    pub part: Part,
    /// Whether that about the error is refused, whatever the first one is.
    pub is_error_refused: bool,
    pub cause: Cause,
    /// What rustc says.
    pub message: String,
}

#[derive(Clone)]
pub enum Cause {
    /// The compiled crate has nothing of that name, whatever rustdoc says.
    NotFound,
    /// It is there, but not for everybody, or rustc cannot tell which one is meant.
    Path(Never),
    /// The type has several functions of that name, and the path does not tell which one is meant.
    Several,
    /// It is there, and something else is wrong.
    Other,
}

/// The compiler, and how it finds the crate.
pub struct Rustc<'a> {
    pub crate_name: &'a str,
    pub arguments: &'a [OsString],
}

/// How rustc names a source that it reads from its standard input.
const SOURCE: &str = "<anon>";

/// What rustc's metadata starts with, before the number of its version.
const METADATA: &[u8] = b"rust\0\0\0";

impl Rustc<'_> {
    /// Asks about all items together, until rustc refuses nothing any more. What it refuses can hide
    /// other errors, so it has only accepted the items of the last round, which are the result.
    ///
    /// `refused` can give an item back, changed, to ask about it again.
    pub fn settle<T>(
        &self,
        mut items: Vec<T>,
        question: impl Fn(&T) -> Question,
        mut refused: impl FnMut(T, Refusal) -> Option<T>,
    ) -> Result<Vec<T>, Box<dyn Error>> {
        loop {
            let questions: Vec<Question> = items.iter().map(&question).collect();
            let mut refusals = self.refusals(&questions)?;
            if refusals.is_empty() {
                return Ok(items);
            }
            let asked = items.into_iter().enumerate();
            let left = asked.filter_map(|(index, item)| match refusals.remove(&index) {
                None => Some(item),
                Some(refusal) => refused(item, refusal),
            });
            items = left.collect();
        }
    }

    /// What rustc refuses, by the index of the question.
    fn refusals(&self, questions: &[Question]) -> Result<BTreeMap<usize, Refusal>, Box<dyn Error>> {
        let mut refusals: BTreeMap<usize, Refusal> = BTreeMap::new();
        if questions.is_empty() {
            return Ok(refusals);
        }
        let source = Source::new(self.crate_name, questions);
        let output = self.compile(&source.text)?;
        let messages = String::from_utf8_lossy(&output.stderr);
        let mut errors: Vec<Message> = messages.lines().filter_map(Message::read).collect();
        // Of several errors in the first part, one about the path counts.
        errors.sort_by_key(|error| (error.lines.clone(), matches!(error.cause, Cause::Other)));
        for error in &errors {
            for &line in &error.lines {
                let Some((index, part)) = source.asked_in(line) else {
                    return Err(format!("rustc failed:\n{}", error.rendered).into());
                };
                let refusal = refusals.entry(index).or_insert_with(|| Refusal {
                    part,
                    is_error_refused: false,
                    cause: error.cause.clone(),
                    message: error.summary.clone(),
                });
                refusal.is_error_refused |= part == Part::Error;
            }
        }
        if !output.status.success() && refusals.is_empty() {
            let texts: Vec<&str> = errors.iter().map(|error| &*error.rendered).collect();
            return Err(format!("rustc failed:\n{}", texts.join("\n")).into());
        }
        Ok(refusals)
    }

    fn compile(&self, source: &str) -> Result<Output, Box<dyn Error>> {
        let mut rustc = Command::new("rustc")
            .args(["--edition=2024", "--crate-type=lib", "--emit=metadata=-"])
            .args(["--error-format=json", "-Awarnings"])
            // Without this, it shortens long types in its messages, and leaves files with the whole ones.
            .arg("--diagnostic-width=10000")
            .args(self.arguments)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot run rustc: {error}"))?;
        // The input is dropped at once, which tells rustc that this is all. If rustc has not read all of it,
        // it says why. The writing cannot hang: rustc reads all of its input before it prints more than a pipe
        // holds.
        let input = rustc.stdin.take();
        let written = input.map(|mut input| input.write_all(source.as_bytes()));
        let output = rustc.wait_with_output()?;
        if output.status.success() {
            written.transpose()?;
            // An argument such as `--print=cfg` makes rustc do something else.
            if !output.stdout.starts_with(METADATA) {
                return Err("rustc has compiled nothing: an argument made it stop early".into());
            }
        }
        Ok(output)
    }
}

impl Question {
    /// Whether another crate can use the path for an item of this kind. Something else can have the same
    /// path, so rustc is asked about types only, or about values only, where source can say that.
    pub fn path(location: &Location, kind: Option<ItemKind>) -> Self {
        let path = location.in_rust();
        let ask = match kind {
            Some(ItemKind::Module | ItemKind::ExternCrate | ItemKind::Enum | ItemKind::Trait) => {
                format!("use {path}::{{self as _}};")
            }
            Some(
                ItemKind::Struct
                | ItemKind::Union
                | ItemKind::TypeAlias
                | ItemKind::ExternType
                | ItemKind::AssocType,
            ) => format!("let _: *const {path};"),
            Some(
                ItemKind::Function | ItemKind::Constant | ItemKind::AssocConst | ItemKind::Static,
            ) => format!("let _ = {path};"),
            Some(ItemKind::StructField) => {
                let (container, field) = path.rsplit_once("::").unwrap_or_default();
                format!("if let {container} {{ {field}: _, .. }} = None.unwrap() {{}}")
            }
            _ => format!("use {path} as _;"),
        };
        // rustc computes no constant for a function that nobody calls. If it cannot, that would be an error in the
        // crate's own source.
        Self(vec![(Part::Itself, format!("fn ask() {{ {ask} }}"))])
    }

    /// Whether the path is that of this primitive type.
    pub fn primitive(path: &str, name: &str) -> Self {
        let (path, name) = (in_rust(path), in_rust(name));
        let itself = format!("fn same(value: &{path}) -> &{name} {{ value }}");
        Self(vec![(Part::Itself, itself)])
    }

    /// Whether another crate can call the function there with what a script has. What neoc does not have is a `!`,
    /// which fits every type.
    pub fn call(location: &Location, attempt: &Attempt) -> Self {
        let names = 0..attempt.parameters.len();
        let names: Vec<String> = names.map(|index| format!("a{index}")).collect();
        let parameters = iter::zip(&names, &attempt.parameters).map(|(name, takes)| {
            let takes = takes.as_ref().map_or("!".to_owned(), Takes::to_string);
            format!("{name}: {takes}")
        });
        let parameters = parameters.collect::<Vec<_>>().join(", ");
        let is_async = attempt.missing.contains(&Missing::Async);
        let header = if is_async { "async fn" } else { "fn" };
        let end = if is_async { ".await" } else { "" };
        let call = format!("{}({}){end}", location.in_rust(), names.join(", "));
        let result = match &attempt.result {
            None => "_".to_owned(),
            // `String` alone can mean a crate of that name.
            Some(Gives::Text) => "std::string::String".to_owned(),
            Some(other) => other.to_string(),
        };
        let start = format!("{header} call({parameters}) {{");
        let Some(code) = &attempt.error else {
            let itself = format!("{start} let result: {result} = {call}; }}");
            return Self(vec![(Part::Itself, itself)]);
        };
        let before = format!(
            "{start} match {call} {{ Ok(value) => {{ let result: {result} = value; }} \
             Err(mut error) => {{"
        );
        let error = "let _: &dyn std::error::Error = &error;";
        let mut parts = vec![(Part::Itself, before), (Part::Error, error.to_owned())];
        if let ErrorCode::Kind { .. } = code {
            let kind = "let _: &dyn std::fmt::Debug = &error.kind();";
            parts.push((Part::Error, kind.to_owned()));
        }
        parts.push((Part::Itself, "} } }".to_owned()));
        Self(parts)
    }
}

/// What rustc compiles: one line about the crate, and then the questions.
struct Source {
    text: String,
    /// What each line is about, if it is about a question: a part of the one with this index.
    lines: Vec<Option<(usize, Part)>>,
}

impl Source {
    /// Each question is in a module, so that its names are free. In a `const _: () = { .. }` they would be too,
    /// but there rustc needs half a minute for the functions of 15,000 questions, and one second here. The name of
    /// the crate is in that of the module, so the two cannot be the same.
    fn new(crate_name: &str, questions: &[Question]) -> Self {
        let mut text = format!("extern crate {};\n", in_rust(crate_name));
        let mut lines = vec![None];
        for (index, Question(parts)) in questions.iter().enumerate() {
            text += &format!("mod {crate_name}_{index} {{ ");
            for (part, line) in parts {
                text += &format!("{line}\n");
                lines.push(Some((index, *part)));
            }
            text += "}\n";
            lines.push(None);
        }
        Self { text, lines }
    }

    /// What is asked in a line. rustc counts them from 1.
    fn asked_in(&self, line: usize) -> Option<(usize, Part)> {
        *self.lines.get(line.checked_sub(1)?)?
    }
}

/// An error, as rustc prints it.
struct Message {
    /// The lines of the questions that it is about, counted from 1.
    lines: Vec<usize>,
    cause: Cause,
    summary: String,
    /// The summary with all that rustc has to say about it.
    rendered: String,
}

impl Message {
    /// `None` for a message below an error. A line that is no message is kept, as when an argument is
    /// wrong.
    fn read(line: &str) -> Option<Self> {
        let Ok(json) = serde_json::from_str::<Value>(line) else {
            return Some(Self {
                lines: Vec::new(),
                cause: Cause::Other,
                summary: line.to_owned(),
                rendered: line.to_owned(),
            });
        };
        if !json["level"].as_str()?.starts_with("error") {
            return None;
        }
        let spans = json["spans"].as_array().into_iter().flatten();
        let here = spans.filter(|span| span["file_name"] == SOURCE && span["is_primary"] == true);
        let lines = here.filter_map(|span| span["line_start"].as_u64()?.try_into().ok());
        let summary = in_one_line(json["message"].as_str()?);
        let rendered = json["rendered"].as_str()?.to_owned();
        Some(Self {
            lines: lines.collect(),
            cause: Cause::read(json["code"]["code"].as_str(), &summary, &rendered),
            summary,
            rendered,
        })
    }
}

impl Cause {
    /// See [`Message`] for the summary and the rendered text.
    fn read(code: Option<&str>, summary: &str, rendered: &str) -> Self {
        match code.unwrap_or_default() {
            // The name leads nowhere, or only to something of another kind. It should be a field (E0026), be a
            // value (E0423, E0425), be in a `use` (E0432) or before `::` (E0433), be a type (E0573), or be in
            // a trait (E0782).
            "E0026" | "E0423" | "E0425" | "E0432" | "E0433" | "E0573" | "E0782" => Self::NotFound,
            "E0034" => Self::Several,
            // The type has no such function. Where the crate has it for other arguments of the type, rustc
            // says that it "exists", or in a note where it "was found".
            "E0599" if summary.starts_with("no ") && !rendered.contains(" was found for") => {
                Self::NotFound
            }
            // It is there, but private (E0603, or E0624 in a type), unstable (E0658), or one of several with this
            // name (E0659). The last one is for several that `*` bring.
            "E0603" | "E0624" | "E0658" | "E0659" | "ambiguous_glob_imports" => {
                let feature = summary.strip_prefix("use of unstable library feature `");
                Self::Path(match feature.and_then(|rest| rest.split_once('`')) {
                    Some((feature, _)) => Never::Unstable {
                        feature: feature.to_owned(),
                    },
                    None => Never::Refused(summary.to_owned()),
                })
            }
            _ => Self::Other,
        }
    }
}
