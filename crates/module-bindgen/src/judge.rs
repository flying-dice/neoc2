//! Asks rustc about the paths and the calls that the rules propose.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    io::Write,
    iter,
    process::{Command, Output, Stdio},
};

use rustdoc_types::ItemEnum;
use serde_json::Value;

use crate::plan::{Binding, ErrorCode, Gives, Location, in_rust};

/// What to ask, in parts. Each has lines of its own, so the line of an error tells what is refused.
pub struct Question(Vec<(Part, String)>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The path, or the call with its arguments and its result.
    Itself,
    /// That what it fails with implements `Error`.
    Error,
    /// The use of the error's `kind()`.
    Kind,
}

#[derive(Clone)]
pub struct Refusal {
    pub part: Part,
    /// Whether the compiled crate has nothing of that name, whatever rustdoc says.
    pub is_missing: bool,
    /// In rustc's words.
    pub reason: String,
}

/// The compiler, and how it finds the crate.
pub struct Rustc<'a> {
    pub crate_name: &'a str,
    pub arguments: &'a [OsString],
}

/// How rustc names a source that it reads from its standard input.
const SOURCE: &str = "<anon>";

/// What rustc's metadata starts with.
const METADATA: &[u8] = b"rust";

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
        let mut source = Source::new(self.crate_name);
        for (index, question) in questions.iter().enumerate() {
            source.add(index, question);
        }
        let output = self.compile(&source.text)?;
        let messages = String::from_utf8_lossy(&output.stderr);
        let errors: Vec<Message> = messages.lines().filter_map(Message::read).collect();
        for error in &errors {
            for &line in &error.lines {
                let Some((index, part)) = source.asked_in(line) else {
                    return Err(format!("rustc failed:\n{}", error.text).into());
                };
                let known = refusals.get(&index);
                if known.is_none_or(|known| part < known.part) {
                    let refusal = Refusal {
                        part,
                        is_missing: error.is_missing,
                        reason: error.reason.clone(),
                    };
                    refusals.insert(index, refusal);
                }
            }
        }
        if !output.status.success() && refusals.is_empty() {
            let texts: Vec<&str> = errors.iter().map(|error| &*error.text).collect();
            return Err(format!("rustc failed:\n{}", texts.join("\n")).into());
        }
        Ok(refusals)
    }

    fn compile(&self, source: &str) -> Result<Output, Box<dyn Error>> {
        let mut rustc = Command::new("rustc")
            .args(["--edition=2024", "--crate-type=lib", "--emit=metadata=-"])
            .args(["--error-format=json", "-Awarnings"])
            // Else it shortens long types in its messages, and leaves files with the whole ones here.
            .arg("--diagnostic-width=10000")
            .args(self.arguments)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot run rustc: {error}"))?;
        // It is dropped at once, which tells rustc that this is all. If that fails, rustc says why.
        let written = rustc
            .stdin
            .take()
            .map(|mut stdin| stdin.write_all(source.as_bytes()));
        let output = rustc.wait_with_output()?;
        if output.status.success() {
            written.transpose()?;
            // Such as `--print=cfg` makes rustc do something else.
            if !output.stdout.starts_with(METADATA) {
                return Err(
                    "rustc has compiled nothing: an argument tells it to stop before".into(),
                );
            }
        }
        Ok(output)
    }
}

impl Question {
    /// Whether another crate can use the path for this item.
    pub fn path(location: &Location, item: &ItemEnum) -> Self {
        let path = location.in_rust();
        let itself = match item {
            // A function can have the same path.
            ItemEnum::Module(_) => format!("use {path}::{{self as _}};"),
            // rustdoc may have told the wrong one.
            ItemEnum::Primitive(primitive) => format!(
                "const _: () = {{ fn same(value: &{path}) -> &{} {{ value }} }};",
                primitive.name
            ),
            _ => format!("use {path} as _;"),
        };
        Self(vec![(Part::Itself, itself)])
    }

    /// Whether another crate can call the function there with what a script has.
    pub fn call(location: &Location, binding: &Binding) -> Self {
        let names = 0..binding.parameters.len();
        let names: Vec<String> = names.map(|index| format!("a{index}")).collect();
        let parameters = iter::zip(&names, &binding.parameters);
        let parameters = parameters.map(|(name, takes)| format!("{name}: {takes}"));
        let parameters = parameters.collect::<Vec<_>>().join(", ");
        let call = format!("{}({})", location.in_rust(), names.join(", "));
        let result = match &binding.result {
            // A crate can have a `String` of its own.
            Gives::Text => "std::string::String".to_owned(),
            other => other.to_string(),
        };
        let start = format!("const _: () = {{ fn call({parameters}) {{");
        let Some(code) = &binding.error else {
            let itself = format!("{start} let result: {result} = {call}; }} }};");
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
            parts.push((Part::Kind, kind.to_owned()));
        }
        parts.push((Part::Itself, "} } } };".to_owned()));
        Self(parts)
    }
}

/// What rustc compiles: one line about the crate, and then the questions.
struct Source {
    text: String,
    /// What each line is about: a part of the question with this index. The first one is about none.
    lines: Vec<Option<(usize, Part)>>,
}

impl Source {
    fn new(crate_name: &str) -> Self {
        Self {
            text: format!("extern crate {};\n", in_rust(crate_name)),
            lines: vec![None],
        }
    }

    fn add(&mut self, index: usize, Question(parts): &Question) {
        for (part, text) in parts {
            self.text += text;
            self.text.push('\n');
            let lines = text.lines().map(|_| Some((index, *part)));
            self.lines.extend(lines);
        }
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
    /// Whether it says that there is nothing of that name.
    is_missing: bool,
    /// What is wrong, in one line.
    reason: String,
    /// All that rustc has to say about it.
    text: String,
}

impl Message {
    /// `None` for a message below an error. A line that is no message is kept, as when an argument is
    /// wrong.
    fn read(line: &str) -> Option<Self> {
        let Ok(json) = serde_json::from_str::<Value>(line) else {
            return Some(Self {
                lines: Vec::new(),
                is_missing: false,
                reason: line.to_owned(),
                text: line.to_owned(),
            });
        };
        if !json["level"].as_str()?.starts_with("error") {
            return None;
        }
        let spans = json["spans"].as_array().into_iter().flatten();
        let here = spans.filter(|span| span["file_name"] == SOURCE && span["is_primary"] == true);
        let lines = here.filter_map(|span| span["line_start"].as_u64()?.try_into().ok());
        let words = json["message"].as_str()?.split_whitespace();
        let reason = words.collect::<Vec<_>>().join(" ");
        Some(Self {
            lines: lines.collect(),
            is_missing: is_missing(&json),
            reason,
            text: json["rendered"].as_str()?.to_owned(),
        })
    }
}

/// Whether the error says that there is nothing of that name.
fn is_missing(error: &Value) -> bool {
    match error["code"]["code"].as_str() {
        Some("E0423" | "E0425" | "E0432" | "E0433") => true,
        // Of what only another type has, rustc says that it "exists", or in a note where it "was found".
        Some("E0599") => {
            let message = error["message"].as_str().unwrap_or_default();
            let notes = error["children"].to_string();
            message.starts_with("no ") && !notes.contains(" was found for ")
        }
        _ => false,
    }
}
