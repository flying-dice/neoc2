//! Asks rustc about the paths and the calls that the rules propose.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    io::Write,
    iter,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

use crate::plan::{Binding, ErrorCode, Gives, Location};

pub struct Question<'a> {
    pub location: Location,
    pub usage: Usage<'a>,
}

#[derive(Clone, Copy)]
pub enum Usage<'a> {
    /// Whether the conditions of the path hold here, and another crate can use it.
    Path,
    /// Like [`Self::Path`], and whether it leads to a module. A function can have the same path.
    Module,
    /// Like [`Self::Path`], and whether it leads to the primitive type of this name.
    Primitive(&'a str),
    /// Whether it can call the function there with what a script has.
    Call(&'a Binding),
}

pub struct Refusal {
    pub part: Part,
    /// In rustc's words.
    pub reason: String,
}

/// The parts of a question. Each has lines of its own, so the line of an error tells what is refused.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The conditions of the path. They can be about the system, or about the features of the crate.
    Conditions,
    /// The path, or the call with its arguments and its result.
    Itself,
    /// That what it fails with implements `Error`.
    Error,
    /// The use of the error's `kind()`.
    Kind,
}

/// The compiler, and how it finds the crate.
pub struct Rustc<'a> {
    pub crate_name: &'a str,
    pub arguments: &'a [OsString],
}

/// How rustc names a source that it reads from its standard input.
const SOURCE: &str = "<anon>";

impl Rustc<'_> {
    /// What rustc refuses, by the position of the question. While there is something, that can hide
    /// more: rustc has only accepted the questions that it is asked together without a refusal.
    pub fn refusals(
        &self,
        questions: &[Question],
    ) -> Result<BTreeMap<usize, Refusal>, Box<dyn Error>> {
        if questions.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut source = format!("extern crate {};\n", self.crate_name);
        // What each line is about. rustc counts from 1, and that line is about the crate.
        let mut lines = vec![None, None];
        for (index, question) in questions.iter().enumerate() {
            for (part, text) in question.parts() {
                source += &text;
                source.push('\n');
                lines.resize(lines.len() + text.lines().count(), Some((index, part)));
            }
        }
        let output = self.compile(&source)?;
        let messages = String::from_utf8_lossy(&output.stderr);
        let messages: Vec<Message> = messages.lines().filter_map(Message::read).collect();
        let mut refusals: BTreeMap<usize, Refusal> = BTreeMap::new();
        for error in &messages {
            let about = error.lines.iter().filter_map(|&line| *lines.get(line)?);
            for (index, part) in about {
                let known = refusals.get(&index);
                if known.is_none_or(|known| part < known.part) {
                    let reason = error.reason.clone();
                    refusals.insert(index, Refusal { part, reason });
                }
            }
        }
        if !output.status.success() && refusals.is_empty() {
            let texts: Vec<&str> = messages.iter().map(|error| &*error.text).collect();
            return Err(format!("rustc failed:\n{}", texts.join("\n")).into());
        }
        Ok(refusals)
    }

    fn compile(&self, source: &str) -> Result<Output, Box<dyn Error>> {
        let mut rustc = Command::new("rustc")
            .args([
                "--edition=2024",
                "--crate-type=lib",
                "--crate-name=questions",
            ])
            .args(["--emit=metadata=-", "--error-format=json", "-Awarnings"])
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
        }
        Ok(output)
    }
}

impl Question<'_> {
    fn parts(&self) -> Vec<(Part, String)> {
        let path = self.location.in_rust();
        match self.usage {
            Usage::Path => self.parts_of_path(&format!("use {path} as _;")),
            Usage::Module => self.parts_of_path(&format!("use {path}::{{self as _}};")),
            Usage::Primitive(name) => self.parts_of_path(&format!(
                "let _: std::marker::PhantomData<{path}> = std::marker::PhantomData::<{name}>;"
            )),
            Usage::Call(binding) => parts_of_call(&path, binding),
        }
    }

    fn parts_of_path(&self, use_of_path: &str) -> Vec<(Part, String)> {
        let conditions = format!("all({})", self.location.only_on.join(", "));
        // The wrong type is refused where the conditions do not hold.
        let holds = format!("#[cfg(not({conditions}))] const _: () = 0;");
        let itself = format!("#[cfg({conditions})] const _: () = {{ {use_of_path} }};");
        vec![(Part::Conditions, holds), (Part::Itself, itself)]
    }
}

fn parts_of_call(path: &str, binding: &Binding) -> Vec<(Part, String)> {
    let names = (0..).map(|index| format!("a{index}"));
    let arguments: Vec<String> = names.take(binding.parameters.len()).collect();
    let parameters = iter::zip(&arguments, &binding.parameters);
    let parameters: Vec<String> = parameters
        .map(|(name, takes)| format!("{name}: {takes}"))
        .collect();
    let start = format!("const _: () = {{ fn call({}) {{", parameters.join(", "));
    let call = format!("{path}({})", arguments.join(", "));
    let result = match &binding.result {
        // A crate can have a `String` of its own.
        Gives::Text => "std::string::String".to_owned(),
        other => other.to_string(),
    };
    let Some(code) = &binding.error else {
        return vec![(
            Part::Itself,
            format!("{start} let result: {result} = {call}; }} }};"),
        )];
    };
    let mut parts = vec![
        (
            Part::Itself,
            format!(
                "{start} match {call} {{ Ok(value) => {{ let result: {result} = value; }} \
                 Err(mut error) => {{"
            ),
        ),
        (
            Part::Error,
            "let _: &dyn std::error::Error = &error;".to_owned(),
        ),
    ];
    if let ErrorCode::Kind = code {
        let kind = "let _: &dyn std::fmt::Debug = &error.kind();";
        parts.push((Part::Kind, kind.to_owned()));
    }
    parts.push((Part::Itself, "} } } };".to_owned()));
    parts
}

/// An error, as rustc prints it.
struct Message {
    /// The lines of the questions that it is about, counted from 1.
    lines: Vec<usize>,
    /// What is wrong, in one line.
    reason: String,
    /// All that rustc has to say about it.
    text: String,
}

impl Message {
    /// `None` for what is no error.
    fn read(line: &str) -> Option<Self> {
        let Ok(json) = serde_json::from_str::<Value>(line) else {
            // As when an argument is wrong.
            return Some(Self {
                lines: Vec::new(),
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
        Some(Self {
            lines: lines.collect(),
            reason: words.collect::<Vec<_>>().join(" "),
            text: json["rendered"].as_str()?.to_owned(),
        })
    }
}
