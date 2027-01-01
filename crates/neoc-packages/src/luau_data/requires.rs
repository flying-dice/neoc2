//! Finds what a file of Luau loads, without running it.

use std::iter;

use super::{Mistake, Reader};

/// The names of all aliases that the file gives to `require` as a constant text, as in `require("@pears/seeds")`. What it
/// computes stays unknown, and so does everything behind a mistake.
///
/// Limit: this finds calls as people write them, and not each that Luau takes, such as `(require)("@pears")`. A function of the
/// file that is called `require` too counts as well. It is for a warning, which
/// helps an author who has forgotten something, and promises nothing.
pub fn required_names(file: &str) -> impl Iterator<Item = String> {
    let mut search = Search::new(file);
    let uses = iter::from_fn(move || search.next().ok().flatten());
    uses.filter_map(|(_, text)| {
        let text = text?;
        let name = text.strip_prefix('@')?.split('/').next()?;
        Some(name.to_owned())
    })
}

/// A place where a file uses `require`.
#[derive(Debug, PartialEq)]
pub struct Require {
    /// The first line is 1.
    pub line: usize,
    /// What it gets there. `None` if that is no constant text, as in `require(name)` and `pcall(require, "./pears")`.
    pub path: Option<String>,
}

/// Every place where the file has the word `require`, in their order. Unlike [`required_names`], this hides nothing: what it
/// cannot read is there without a path, and a mistake is an error with its line.
///
/// Limit: a member with this name is taken for another function, as in `shop.require`. So `getfenv().require` is not found.
pub fn requires(file: &str) -> Result<Vec<Require>, String> {
    let lines_in = |part: &str| part.bytes().filter(|byte| *byte == b'\n').count();
    let mut search = Search::new(file);
    let mut found = Vec::new();
    // Each place is counted from the one before, because a file can have very many.
    let (mut counted, mut line) = (0, 1);
    loop {
        match search.next() {
            Ok(Some((at, path))) => {
                line += lines_in(&file[counted..at]);
                counted = at;
                found.push(Require { line, path });
            }
            Ok(None) => return Ok(found),
            Err(Mistake { at, what }) => {
                return Err(format!("line {}: {what}", lines_in(&file[..at]) + 1));
            }
        }
    }
}

/// What a `{` belongs to.
enum Brace {
    Code,
    /// Between two backticks, where it begins code.
    Text,
}

struct Search<'a> {
    reader: Reader<'a>,
    /// Those that are open.
    braces: Vec<Brace>,
}

impl<'a> Search<'a> {
    fn new(file: &'a str) -> Self {
        Self {
            reader: Reader::new(file, 0),
            braces: Vec::new(),
        }
    }

    /// Where the next `require` is, and the text that it gets if that is constant. `None` at the end of the file.
    fn next(&mut self) -> Result<Option<(usize, Option<String>)>, Mistake> {
        // `shop.require` and `shop:require` are other functions.
        let mut is_member = false;
        loop {
            self.reader.skip_space()?;
            let word = self.reader.word();
            if !word.is_empty() {
                let start = self.reader.at;
                self.reader.at += word.len();
                if word == "require" && !is_member {
                    return Ok(Some((start, self.argument()?)));
                }
                is_member = false;
                continue;
            }
            let Some(next) = self.reader.rest().chars().next() else {
                return Ok(None);
            };
            // `..` puts texts together, and `...` stands for arguments.
            if self.reader.take("..") {
                self.reader.take(".");
                is_member = false;
                continue;
            }
            is_member = matches!(next, '.' | ':');
            match next {
                '"' | '\'' => drop(self.reader.bytes()?),
                '[' if self.reader.long_text()?.is_some() => {}
                _ => {
                    self.reader.at += next.len_utf8();
                    match next {
                        '`' => self.skip_text_with_code(),
                        '{' => self.braces.push(Brace::Code),
                        '}' => {
                            if let Some(Brace::Text) = self.braces.pop() {
                                self.skip_text_with_code();
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Reads `("...")`, also with more parentheses, or a text without any. `None` for anything else, of which nothing with a
    /// text in it is skipped.
    fn argument(&mut self) -> Result<Option<String>, Mistake> {
        self.reader.skip_space()?;
        let mut parentheses = 0;
        while self.reader.take("(") {
            parentheses += 1;
            self.reader.skip_space()?;
        }
        let next = self.reader.rest().bytes().next();
        // Luau takes one in backticks only in parentheses.
        let has_quotes =
            matches!(next, Some(b'"' | b'\'')) || next == Some(b'`') && parentheses > 0;
        let text = if has_quotes {
            // What is not UTF-8 is no name either.
            let text = self.reader.bytes()?;
            text.and_then(|text| String::from_utf8(text).ok())
        } else {
            self.reader.long_text()?.map(str::to_owned)
        };
        for _ in 0..parentheses {
            self.reader.skip_space()?;
            if !self.reader.take(")") {
                return Ok(None);
            }
        }
        Ok(text)
    }

    /// Skips what is in backticks, up to their end or the next `{`.
    fn skip_text_with_code(&mut self) {
        while let Some(byte) = self.reader.take_byte() {
            match byte {
                b'`' => return,
                b'{' => return self.braces.push(Brace::Text),
                // Whole letters follow, but only the first byte matters here.
                b'\\' => {
                    self.reader.take_byte();
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_it_cannot_read() {
        let found = |file| {
            let found = requires(file).unwrap().into_iter();
            Vec::from_iter(found.map(|Require { line, path }| (line, path)))
        };
        let file = "--[[\nrequire]] local a = require('./a')\nlocal b = pcall(require, './b')\nreturn require(name)";
        assert_eq!(
            found(file),
            [(2, Some("./a".to_owned())), (3, None), (4, None)]
        );
        for file in [
            "(require)('./a')",
            "local load = require",
            "require('./a' .. name)",
            "require(`./{name}`)",
            "require((('./a') .. name))",
        ] {
            assert_eq!(found(file), [(1, None)], "{file}");
        }
        for file in [
            "shop.require('./a')",
            "print('require')",
            "required('./a')",
            "",
        ] {
            assert!(found(file).is_empty(), "{file}");
        }
        let error = requires("require('./a')\nlocal b = 'b").unwrap_err();
        assert_eq!(error, "line 2: a text has no end");
    }

    #[test]
    fn finds_constant_texts_only() {
        let names = |file| Vec::from_iter(required_names(file));
        for file in [
            "local pears = require(\"@pears\")",
            "local pears = require '@pears/seeds'",
            "require --[[ this ]] ( [[@pears]] )",
            "print(`{ { require(\"@pears\") } } \\``)",
            "print('v' .. require(\"@pears\"))",
            "require([[\n@pears]]) -- and [[\n",
            "require(`./{\nname\n}`) require(`@pe\\u{61}rs`)",
            "local byte = '\\255' require('\\255') require('@pears')",
            "local s = `ä\\{` .. `}` require(\"@pears\")",
        ] {
            assert_eq!(names(file), ["pears"], "{file}");
        }
        for file in [
            "require(\"./pears\")",
            "-- require(\"@pears\")",
            "print('require(\"@pears\")')",
            "print(`require(\"@pears\")`)",
            "print([[require(\"@pears\")]])",
            "shop.require(\"@pears\")",
            "shop:require(\"@pears\")",
            "my_require(\"@pears\")",
            "require(\"@pears\" .. name)",
            "require(name)",
            "require(`@pears/{name}`)",
            "require(`{'@pears'}`)",
            "require((`@pears`) .. name)",
            "local broken = \"",
        ] {
            assert!(names(file).is_empty(), "{file}");
        }
        assert_eq!(
            names("return { require(\"@figs\"), pcall(require, x), require(\"@pears\") }"),
            ["figs", "pears"]
        );
    }
}
