//! `neoc bundle` and `neoc build`.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};

use super::{
    Bundle, MAX_SIZE,
    collect::{Program, collect},
    executable::{IS_SUPPORTED, program_with},
    read_within,
};
use crate::{arguments::About, question::visible};

/// What comes out of a program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// For another `neoc`.
    Bundle,
    /// For the system itself.
    Executable,
}

#[derive(Debug, PartialEq)]
enum Asked {
    About(About),
    /// What is in this bundle.
    Show(PathBuf),
    Make(Request),
}

#[derive(Debug, Default, PartialEq)]
struct Request {
    program: Program,
    /// Without one, it is called like the script, and comes into the current folder.
    output: Option<PathBuf>,
    /// Whether the output can take the place of a file that is there.
    replaces: bool,
}

const HELP_FOR_BOTH: &str = "\
Takes in each file that a `require` names as a constant, and the configurations with their aliases. Fails if something is missing, or is a native module.

flags:
  --asset PATH     takes in a file with data, or a folder of them. `require(\"./fruits.json\")` gives a script the content of `fruits.json` as a text.
  --include FILE   takes in a Luau file that no `require` names, and all that it loads
  --root FOLDER    the folder that all files are in, instead of that with the nearest `loom.config.luau` or `neoc.json`, or else that of the script
  --output FILE    where the result goes
  --force          replaces a file that is there
  -h, --help       shows this
  -V, --version    shows the version";

impl Form {
    /// As the first argument, this word is the command.
    pub fn of_command(word: &OsStr) -> Option<Self> {
        [Self::Bundle, Self::Executable]
            .into_iter()
            .find(|form| word == form.command())
    }

    pub const fn command(self) -> &'static str {
        match self {
            Self::Bundle => "bundle",
            Self::Executable => "build",
        }
    }

    fn usage(self) -> String {
        let command = self.command();
        let make = format!(
            "usage: neoc {command} [--asset PATH]... [--include FILE]... [--root FOLDER] [--output FILE] [--force] FILE"
        );
        let show = match self {
            Self::Bundle => "\n       neoc bundle --show BUNDLE",
            Self::Executable => "",
        };
        format!("{make}{show}\n       neoc {command} -h | --help | -V | --version")
    }

    fn help(self) -> String {
        let (what, show) = match self {
            Self::Bundle => (
                "Puts a script and all that it needs into one file, which `neoc FILE` runs.",
                "\n  --show BUNDLE    lists what is in a bundle, and runs nothing",
            ),
            Self::Executable => (
                "Makes a program of a script and all that it needs, for this system. It runs without neoc, and all of its arguments are for the script.",
                "",
            ),
        };
        format!("{what}\n\n{}\n\n{HELP_FOR_BOTH}{show}", self.usage())
    }

    /// The name of the result if the user does not say one.
    fn name_for(self, script: &Path) -> PathBuf {
        let mut name = script.file_stem().unwrap_or_default().to_owned();
        name.push(match self {
            Self::Bundle => ".neoc",
            Self::Executable => env::consts::EXE_SUFFIX,
        });
        name.into()
    }
}

/// Does what the arguments behind the command ask for. Its thread needs as much stack as for a script.
pub fn run(form: Form, arguments: impl Iterator<Item = OsString>) -> Result<(), String> {
    let asked = parse(form, arguments).map_err(|problem| format!("{problem}\n{}", form.usage()))?;
    let lines = match asked {
        Asked::About(About::Help) => vec![form.help()],
        Asked::About(About::Version) => vec![format!("neoc {}", env!("CARGO_PKG_VERSION"))],
        Asked::Show(file) => show(&file).map_err(|problem| visible_lines(&problem))?,
        Asked::Make(request) => make(form, &request).map_err(|problem| visible_lines(&problem))?,
    };
    // The file is written, also if nobody reads this.
    let _ = writeln!(io::stdout(), "{}", lines.join("\n"));
    Ok(())
}

/// Names of files and texts of configurations can be from packages that nobody has looked at.
fn visible_lines(text: &str) -> String {
    Vec::from_iter(text.lines().map(visible)).join("\n")
}

/// Unlike for a script, flags can also come behind the file.
fn parse(form: Form, mut arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let mut request = Request::default();
    let mut script = None;
    while let Some(argument) = arguments.next() {
        if !argument.as_encoded_bytes().starts_with(b"-") {
            set(&mut script, argument.into(), "only one FILE can be named")?;
            continue;
        }
        let flag = argument.to_string_lossy();
        // A flag is no value. `./-name` names a file that is called like one.
        let mut value = || {
            let value = arguments.next();
            value
                .filter(|value| !value.is_empty() && !value.as_encoded_bytes().starts_with(b"-"))
                .map(PathBuf::from)
                .ok_or_else(|| format!("{flag}: nothing is named"))
        };
        match &*flag {
            "-h" | "--help" => return Ok(Asked::About(About::Help)),
            "-V" | "--version" => return Ok(Asked::About(About::Version)),
            "--show" if form == Form::Bundle => {
                let bundle = value()?;
                let is_alone =
                    script.is_none() && request == Request::default() && arguments.next().is_none();
                return if is_alone {
                    Ok(Asked::Show(bundle))
                } else {
                    Err("--show takes one BUNDLE and nothing else".to_owned())
                };
            }
            "--asset" => request.program.assets.push(value()?),
            "--include" => request.program.includes.push(value()?),
            "--root" => set(&mut request.program.root, value()?, "--root is there twice")?,
            "--output" => set(&mut request.output, value()?, "--output is there twice")?,
            "--force" => request.replaces = true,
            other => {
                // As for `neoc` itself, the value is left out.
                return Err(match other.split_once('=') {
                    Some((name, _)) => format!("there is no option `{name}=…`"),
                    None => format!("there is no option `{other}`"),
                });
            }
        }
    }
    request.program.script = script.ok_or("no FILE is named")?;
    Ok(Asked::Make(request))
}

fn set(place: &mut Option<PathBuf>, value: PathBuf, problem: &str) -> Result<(), String> {
    if place.replace(value).is_some() {
        return Err(problem.to_owned());
    }
    Ok(())
}

fn show(file: &Path) -> Result<Vec<String>, String> {
    let failed = |problem: String| format!("{}: {problem}", file.display());
    let bytes = fs::File::open(file).and_then(|file| read_within(MAX_SIZE, Vec::new(), file));
    let bytes = bytes.map_err(|error| failed(error.to_string()))?;
    let bundle = Bundle::parse(bytes).map_err(failed)?;
    Ok(report(file, &bundle))
}

fn make(form: Form, request: &Request) -> Result<Vec<String>, String> {
    if form == Form::Executable && !IS_SUPPORTED {
        return Err("neoc cannot build programs for this system yet, only bundles".to_owned());
    }
    let program = &request.program;
    let output = request.output.clone();
    let output = output.unwrap_or_else(|| form.name_for(&program.script));
    // Before the work, and again with it.
    expect_free(&output, request.replaces)?;
    let collected = collect(program)?;
    let is_input = fs::canonicalize(&output).is_ok_and(|output| collected.inputs.contains(&output));
    if is_input {
        return Err(format!(
            "{}: it is a file of the program itself",
            output.display()
        ));
    }
    let bundle = &collected.bundle;
    match form {
        Form::Bundle => write(&output, bundle.bytes(), form, request.replaces)?,
        Form::Executable => write(&output, &program_with(bundle)?, form, request.replaces)?,
    }
    let mut lines = report(&output, bundle);
    lines.extend(collected.notes.iter().map(|note| visible(note)));
    Ok(lines)
}

/// For whoever makes the file and whoever gets it.
fn report(file: &Path, bundle: &Bundle) -> Vec<String> {
    let mut lines = vec![format!("{}:", visible(&file.to_string_lossy()))];
    lines.extend(bundle.lines().iter().map(|line| visible(line)));
    lines.push("It has no native module, so it needs no permission.".to_owned());
    lines
}

fn expect_free(output: &Path, replaces: bool) -> Result<(), String> {
    if !replaces && fs::symlink_metadata(output).is_ok() {
        return Err(is_there(output));
    }
    Ok(())
}

fn is_there(output: &Path) -> String {
    format!(
        "{}: it is there already. --force replaces it, and --output names another file",
        output.display()
    )
}

/// Gives the finished file its name. Without `replaces`, the system itself refuses a name that is taken,
/// so nothing is lost if another process takes it at the same time. The temporary name can stay.
fn place(temporary: &Path, output: &Path, replaces: bool) -> Result<(), String> {
    let placed = if replaces {
        fs::rename(temporary, output)
    } else {
        fs::hard_link(temporary, output)
    };
    placed.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists if !replaces => is_there(output),
        _ => format!("{}: {error}", output.display()),
    })
}

/// Nobody finds half of a file under this name, also if the disk is full. A link there is replaced, and not what it leads to.
fn write(output: &Path, bytes: &[u8], form: Form, replaces: bool) -> Result<(), String> {
    let failed = |error: io::Error| format!("{}: {error}", output.display());
    let name = output.file_name();
    let name = name.ok_or_else(|| format!("{}: it names no file", output.display()))?;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}", process::id()));
    let temporary = output.with_file_name(temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if form == Form::Executable {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o777);
    }
    #[cfg(not(unix))]
    let _ = form;
    let mut file = options.open(&temporary).map_err(failed)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written
        .map_err(failed)
        .and_then(|()| place(&temporary, output, replaces));
    if result.is_err() || !replaces {
        // Nothing can be done if this fails too.
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_line(form: Form, line: &str) -> Result<Asked, String> {
        parse(form, line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn flags_can_be_on_both_sides_of_the_file() {
        let line =
            "--asset data --root . main.luau --asset more --include plugin.luau --output a --force";
        let expected = Request {
            program: Program {
                script: "main.luau".into(),
                root: Some(".".into()),
                includes: vec!["plugin.luau".into()],
                assets: vec!["data".into(), "more".into()],
            },
            output: Some("a".into()),
            replaces: true,
        };
        assert_eq!(parse_line(Form::Bundle, line), Ok(Asked::Make(expected)));
        assert_eq!(
            parse_line(Form::Bundle, "--show a.neoc"),
            Ok(Asked::Show("a.neoc".into()))
        );
        assert_eq!(
            parse_line(Form::Executable, "main.luau --help"),
            Ok(Asked::About(About::Help))
        );
    }

    #[test]
    fn a_wrong_line_is_an_error() {
        for (line, problem) in [
            ("", "no FILE is named"),
            ("a.luau b.luau", "only one FILE can be named"),
            ("a.luau --asset", "--asset: nothing is named"),
            ("a.luau --output --force", "--output: nothing is named"),
            ("a.luau --output -h", "--output: nothing is named"),
            ("--root --output b a.luau", "--root: nothing is named"),
            ("--include --force a.luau", "--include: nothing is named"),
            ("--asset --force a.luau", "--asset: nothing is named"),
            ("--root a --root b c.luau", "--root is there twice"),
            ("--token=secret a.luau", "there is no option `--token=…`"),
            ("-A a.luau", "there is no option `-A`"),
            ("--show a.neoc", "there is no option `--show`"),
        ] {
            assert_eq!(
                parse_line(Form::Executable, line),
                Err(problem.to_owned()),
                "{line}"
            );
        }
    }

    #[test]
    fn a_file_that_is_there_stays_without_force() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("a.neoc");
        let write = |bytes: &[u8], replaces| write(&output, bytes, Form::Bundle, replaces);
        write(b"first", false).unwrap();
        assert!(write(b"second", false).unwrap_err().contains("--force"));
        assert_eq!(fs::read(&output).unwrap(), b"first");
        write(b"third", true).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"third");
        // Nothing else is left.
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_value_can_start_with_a_dash_behind_its_folder() {
        assert_eq!(
            parse_line(Form::Bundle, "--show ./-a.neoc"),
            Ok(Asked::Show("./-a.neoc".into()))
        );
        assert_eq!(
            parse_line(Form::Bundle, "--show --help"),
            Err("--show: nothing is named".to_owned())
        );
    }

    #[test]
    fn show_stands_alone() {
        for line in [
            "main.luau --show a.neoc",
            "main.luau --output new.neoc --show a.neoc",
            "--asset data --show a.neoc",
            "--include plugin.luau --show a.neoc",
            "--root . --show a.neoc",
            "--force --show a.neoc",
            "--show a.neoc main.luau",
            "--show a.neoc --force",
            "--show a.neoc --show b.neoc",
            "--show a.neoc --token=secret",
            "--show a.neoc --help",
        ] {
            assert_eq!(
                parse_line(Form::Bundle, line),
                Err("--show takes one BUNDLE and nothing else".to_owned()),
                "{line}"
            );
        }
        assert_eq!(
            parse_line(Form::Bundle, "--show"),
            Err("--show: nothing is named".to_owned())
        );
    }

    /// Each has finished its file before any of them takes the name, so no earlier look at it can help.
    #[test]
    fn only_one_of_many_gets_a_name_without_force() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("a.neoc");
        let temporaries = Vec::from_iter((0..8).map(|index| {
            let temporary = folder.path().join(format!("{index}"));
            fs::write(&temporary, format!("{index}")).unwrap();
            temporary
        }));
        let barrier = std::sync::Barrier::new(temporaries.len());
        let results = std::thread::scope(|scope| {
            let threads = Vec::from_iter(temporaries.iter().map(|temporary| {
                let (barrier, output) = (&barrier, &output);
                scope.spawn(move || {
                    barrier.wait();
                    place(temporary, output, false)
                })
            }));
            Vec::from_iter(threads.into_iter().map(|thread| thread.join().unwrap()))
        });
        let winners = Vec::from_iter((0..results.len()).filter(|&index| results[index].is_ok()));
        assert_eq!(winners.len(), 1, "{results:?}");
        let winner = winners[0].to_string();
        assert_eq!(fs::read_to_string(&output).unwrap(), winner);
        for problem in results.into_iter().filter_map(Result::err) {
            assert!(problem.contains("--force"), "{problem}");
        }
        place(&temporaries[(winners[0] + 1) % 8], &output, true).unwrap();
        assert_ne!(fs::read_to_string(&output).unwrap(), winner);
    }

    /// The device has no end, so this only returns if the limit counts while it is read.
    #[cfg(unix)]
    #[test]
    fn what_is_too_large_is_not_shown() {
        let problem = show(Path::new("/dev/zero")).unwrap_err();
        assert!(problem.contains("is larger than"), "{problem}");
    }

    #[test]
    fn a_source_is_never_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("main.luau");
        fs::write(&script, "return 1").unwrap();
        let request = Request {
            program: Program {
                script: script.clone(),
                ..Program::default()
            },
            output: Some(script.clone()),
            replaces: true,
        };
        let problem = make(Form::Bundle, &request).unwrap_err();
        assert!(problem.contains("of the program itself"), "{problem}");
        assert_eq!(fs::read(&script).unwrap(), b"return 1");
    }

    #[test]
    fn the_result_is_called_like_the_script() {
        let name = |form: Form| form.name_for(Path::new("src/shop.luau"));
        assert_eq!(name(Form::Bundle), Path::new("shop.neoc"));
        let program = format!("shop{}", env::consts::EXE_SUFFIX);
        assert_eq!(name(Form::Executable), Path::new(&program));
    }
}
