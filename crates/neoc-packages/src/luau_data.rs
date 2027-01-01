//! Reads and changes files such as `loom.config.luau`: Luau that only returns a table of plain data. Nothing in them is
//! run, because they come with packages that nobody has looked at.
//!
//! [`required_names`] and [`requires`] look into ordinary scripts with the same reader.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

pub use crate::check_parsable;

pub use edit::{apply, insert, key, remove, replace};
pub use requires::{Require, required_names, requires};

mod edit;
mod requires;

/// What went wrong.
type Error = String;

/// The manifest of Lute's package manager, Loom, and of the old neoc.
pub const FILE: &str = "loom.config.luau";

/// Enough for any file that a person writes. A file without a limit could use up the stack.
const DEEPEST: usize = 32;

const KEYWORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

pub struct Value {
    pub kind: Kind,
    /// Where it is in the file.
    pub place: Range<usize>,
}

pub enum Kind {
    Text(String),
    Table(Table),
    /// A number and such, which neoc has no use for.
    Other,
}

#[derive(Default)]
pub struct Table {
    /// In the order of the file.
    pub fields: Vec<Field>,
    /// Where each name is in `fields`, because a file of a package can have very many.
    positions: BTreeMap<String, usize>,
    /// What has no name.
    pub items: Vec<Value>,
    /// Where its `}` is.
    end: usize,
    last_entry: Option<Entry>,
}

pub struct Field {
    pub name: String,
    pub value: Value,
    entry: Entry,
}

/// A field or an item.
#[derive(Clone)]
struct Entry {
    place: Range<usize>,
    /// Where the `,` or `;` behind it is.
    separator: Option<usize>,
}

impl Table {
    pub fn get(&self, name: &str) -> Option<&Value> {
        let position = self.positions.get(name)?;
        Some(&self.fields[*position].value)
    }

    fn add(&mut self, field: Field) -> Result<(), Error> {
        let position = self.fields.len();
        if self
            .positions
            .insert(field.name.clone(), position)
            .is_some()
        {
            return Err(format!("`{}` is there twice", field.name));
        }
        self.fields.push(field);
        Ok(())
    }
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn table(&self) -> Option<&Table> {
        match &self.kind {
            Kind::Table(table) => Some(table),
            _ => None,
        }
    }
}

/// The table that a file returns.
pub fn parse(file: &str) -> Result<Table, Error> {
    check_parsable(file)?;
    let mut reader = Reader::new(file, 0);
    reader.returned_table().map_err(|Mistake { at, what }| {
        let line = file[..at].matches('\n').count() + 1;
        format!("line {line}: {what}")
    })
}

/// The names in `systems` of the table `native` of a manifest: what the native modules are for. There is at least one.
pub fn systems(native: &Table) -> Result<BTreeSet<String>, Error> {
    let systems = native.get("systems").and_then(names_in);
    systems
        .filter(|systems| !systems.is_empty())
        .ok_or_else(|| {
            "`native` needs a list `systems`, such as { \"x86_64-unknown-linux-gnu\" }".to_owned()
        })
}

/// The names in `needs` of the table `native` of a manifest: what the native modules need. Empty without it.
pub fn needs(native: &Table) -> Result<BTreeSet<String>, Error> {
    let Some(needs) = native.get("needs") else {
        return Ok(BTreeSet::new());
    };
    let mistake =
        || "`needs` in `native` is not a list of names, such as { \"objects\" }".to_owned();
    names_in(needs).ok_or_else(mistake)
}

/// `None` if this is not a list of only texts.
fn names_in(list: &Value) -> Option<BTreeSet<String>> {
    let list = list.table().filter(|list| list.fields.is_empty())?;
    let names = list.items.iter();
    names.map(|name| name.text().map(str::to_owned)).collect()
}

struct Mistake {
    /// Where the user finds it. The reader can be further already.
    at: usize,
    what: String,
}

fn mistake(at: usize, what: impl Into<String>) -> Mistake {
    Mistake {
        at,
        what: what.into(),
    }
}

/// Whether Luau takes this for a name without quotes.
fn is_name(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with(|first: char| first.is_ascii_digit())
        && word.bytes().all(is_word_byte)
        && !KEYWORDS.contains(&word)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether Luau takes this for a number: `1_000`, `.5`, `1e-3`, `0xff` or `0b11`.
fn is_number(word: &str) -> bool {
    let start = word.strip_prefix('.').unwrap_or(word);
    if !start.starts_with(|first: char| first.is_ascii_digit()) {
        return false;
    }
    let digits = word.replace('_', "").to_ascii_lowercase();
    let is_all =
        |digits: &str, base| !digits.is_empty() && digits.chars().all(|digit| digit.is_digit(base));
    if let Some(digits) = digits.strip_prefix("0x") {
        is_all(digits, 16)
    } else if let Some(digits) = digits.strip_prefix("0b") {
        is_all(digits, 2)
    } else {
        // Rust takes the same decimal numbers.
        digits.parse::<f64>().is_ok()
    }
}

/// Reads as Luau's own `Lexer.cpp` does.
struct Reader<'a> {
    file: &'a str,
    at: usize,
    /// Those that it has skipped, if `keeps_comments`. A script can have so many that they would fill the memory.
    comments: Vec<Range<usize>>,
    keeps_comments: bool,
}

impl<'a> Reader<'a> {
    fn new(file: &'a str, at: usize) -> Self {
        Self {
            file,
            at,
            comments: Vec::new(),
            keeps_comments: false,
        }
    }

    fn rest(&self) -> &'a str {
        &self.file[self.at..]
    }

    fn returned_table(&mut self) -> Result<Table, Mistake> {
        self.skip_space()?;
        if self.word() != "return" {
            return Err(self.not_data());
        }
        self.at += "return".len();
        self.skip_space()?;
        let start = self.at;
        let Kind::Table(table) = self.value(0)?.kind else {
            return Err(mistake(start, "the file must return a table"));
        };
        self.skip_space()?;
        self.take(";");
        self.skip_space()?;
        if self.rest().is_empty() {
            Ok(table)
        } else {
            Err(self.not_data())
        }
    }

    fn not_data(&self) -> Mistake {
        let line = self.rest().lines().next().unwrap_or_default();
        let found: String = line.chars().take(20).collect();
        let found = if found.is_empty() {
            "the end of the line".to_owned()
        } else {
            format!("`{found}`")
        };
        let what = format!(
            "neoc does not run this file, so it can only return a table of plain data, without {found} here"
        );
        mistake(self.at, what)
    }

    fn take(&mut self, expected: &str) -> bool {
        let is_there = self.rest().starts_with(expected);
        if is_there {
            self.at += expected.len();
        }
        is_there
    }

    fn take_byte(&mut self) -> Option<u8> {
        let byte = self.file.as_bytes().get(self.at).copied();
        self.at += usize::from(byte.is_some());
        byte
    }

    fn word(&self) -> &'a str {
        let rest = self.rest();
        let end = rest.bytes().position(|byte| !is_word_byte(byte));
        &rest[..end.unwrap_or(rest.len())]
    }

    fn skip_blanks(&mut self) {
        self.at = self.file.len() - self.rest().trim_ascii_start().len();
    }

    /// Skips comments too.
    fn skip_space(&mut self) -> Result<(), Mistake> {
        loop {
            self.skip_blanks();
            let start = self.at;
            if !self.take("--") {
                return Ok(());
            }
            if self.long_text()?.is_none() {
                self.at += self.rest().find('\n').unwrap_or(self.rest().len());
            }
            if self.keeps_comments {
                self.comments.push(start..self.at);
            }
        }
    }

    /// The `=` between the two `[` of such a text, and what is behind them.
    fn long_text_start(&self) -> Option<(&'a str, &'a str)> {
        let start = self.rest().strip_prefix('[')?;
        let after_level = start.trim_start_matches('=');
        let level = &start[..start.len() - after_level.len()];
        Some((level, after_level.strip_prefix('[')?))
    }

    /// Reads what is in `[[...]]`, `[=[...]=]` and so on. `None` if there is something else.
    fn long_text(&mut self) -> Result<Option<&'a str>, Mistake> {
        let Some((level, text)) = self.long_text_start() else {
            return Ok(None);
        };
        let end = format!("]{level}]");
        let length = text
            .find(&end)
            .ok_or_else(|| mistake(self.at, "a text or comment has no end"))?;
        self.at = self.file.len() - text.len() + length + end.len();
        let text = &text[..length];
        // Luau leaves out a first line that is empty.
        let without_line = text.strip_prefix("\r\n").or(text.strip_prefix('\n'));
        Ok(Some(without_line.unwrap_or(text)))
    }

    fn value(&mut self, depth: usize) -> Result<Value, Mistake> {
        let start = self.at;
        let kind = match self.rest().bytes().next() {
            Some(b'{') if depth < DEEPEST => Kind::Table(self.table(depth + 1)?),
            Some(b'{') => return Err(mistake(start, "there are too many tables in tables")),
            Some(b'"' | b'\'') => Kind::Text(self.text()?),
            Some(b'[') => {
                let text = self.long_text()?.ok_or_else(|| self.not_data())?;
                Kind::Text(text.to_owned())
            }
            _ => self.other()?,
        };
        Ok(Value {
            kind,
            place: start..self.at,
        })
    }

    fn other(&mut self) -> Result<Kind, Mistake> {
        let word = self.word();
        if ["true", "false", "nil"].contains(&word) {
            self.at += word.len();
            return Ok(Kind::Other);
        }
        let start = self.at;
        self.take("-");
        let number = self.rest();
        let mut previous = b' ';
        let end = number.bytes().position(|byte| {
            let is_sign = b"+-".contains(&byte) && b"eE".contains(&previous);
            previous = byte;
            !(is_word_byte(byte) || byte == b'.' || is_sign)
        });
        let number = &number[..end.unwrap_or(number.len())];
        if !is_number(number) {
            self.at = start;
            return Err(self.not_data());
        }
        self.at += number.len();
        Ok(Kind::Other)
    }

    /// Reads what is between quotes.
    fn text(&mut self) -> Result<String, Mistake> {
        let start = self.at;
        let text = self.bytes()?;
        let text = text.and_then(|text| String::from_utf8(text).ok());
        text.ok_or_else(|| mistake(start, "a text is not UTF-8"))
    }

    /// As [`Self::text`], which need not be UTF-8 for Luau. Between backticks, there can be code in it: then this reads nothing and
    /// returns `None`.
    fn bytes(&mut self) -> Result<Option<Vec<u8>>, Mistake> {
        let start = self.at;
        let quote = self.take_byte();
        let mut text = Vec::new();
        loop {
            match self.take_byte() {
                None | Some(b'\n' | b'\r') => return Err(mistake(start, "a text has no end")),
                byte if byte == quote => return Ok(Some(text)),
                Some(b'{') if quote == Some(b'`') => {
                    self.at = start;
                    return Ok(None);
                }
                Some(b'\\') => self.escape(&mut text)?,
                Some(byte) => text.push(byte),
            }
        }
    }

    /// Reads what is behind a `\`.
    fn escape(&mut self, text: &mut Vec<u8>) -> Result<(), Mistake> {
        let start = self.at;
        let unknown = || {
            mistake(
                start,
                "a text has a `\\` with something that Luau does not know",
            )
        };
        let byte = self.take_byte().ok_or_else(unknown)?;
        let escaped = match byte {
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 11,
            b'\r' => {
                self.take("\n");
                b'\n'
            }
            b'z' => {
                self.skip_blanks();
                return Ok(());
            }
            b'x' => {
                let digits = self.rest().get(..2).ok_or_else(unknown)?;
                self.at += digits.len();
                let is_hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
                let byte = u8::from_str_radix(digits, 16).ok();
                byte.filter(|_| is_hex).ok_or_else(unknown)?
            }
            b'0'..=b'9' => {
                self.at -= 1;
                let digits = self.rest().bytes().take(3);
                let length = digits.take_while(u8::is_ascii_digit).count();
                let digits = &self.rest()[..length];
                self.at += length;
                digits.parse().map_err(|_| unknown())?
            }
            b'u' => {
                let digits = self.rest().strip_prefix('{').ok_or_else(unknown)?;
                let (digits, _) = digits.split_once('}').ok_or_else(unknown)?;
                self.at += digits.len() + "{}".len();
                let is_hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
                let letter = u32::from_str_radix(digits, 16).ok();
                let letter = letter.filter(|_| is_hex).and_then(char::from_u32);
                let letter = letter.ok_or_else(unknown)?;
                text.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                return Ok(());
            }
            // As `\\`, `\"` and a line that goes on, and also `\q`.
            itself => itself,
        };
        text.push(escaped);
        Ok(())
    }

    fn table(&mut self, depth: usize) -> Result<Table, Mistake> {
        self.take("{");
        let mut table = Table::default();
        loop {
            self.skip_space()?;
            table.end = self.at;
            if self.take("}") {
                return Ok(table);
            }
            let last_entry = table.last_entry.as_ref();
            if last_entry.is_some_and(|entry| entry.separator.is_none()) {
                return Err(self.not_data());
            }
            let start = self.at;
            let (name, value, entry) = self.entry(depth)?;
            table.last_entry = Some(entry.clone());
            match name {
                Some(name) => {
                    let added = table.add(Field { name, value, entry });
                    added.map_err(|error| mistake(start, error))?;
                }
                None => table.items.push(value),
            }
        }
    }

    /// Reads one with the separator behind it, and its name if it has one.
    fn entry(&mut self, depth: usize) -> Result<(Option<String>, Value, Entry), Mistake> {
        let start = self.at;
        let name = self.name()?;
        let value = self.value(depth)?;
        let place = start..self.at;
        self.skip_space()?;
        let separator = self.at;
        let has_separator = self.take(",") || self.take(";");
        let entry = Entry {
            place,
            separator: has_separator.then_some(separator),
        };
        Ok((name, value, entry))
    }

    /// Reads `name =`, `["name"] =` or `[ [[name]] ] =`. `None` if the next entry has no name.
    fn name(&mut self) -> Result<Option<String>, Mistake> {
        let start = self.at;
        if self.long_text_start().is_some() {
            return Ok(None);
        }
        let name = if self.take("[") {
            self.skip_space()?;
            let name = if self.rest().starts_with(['"', '\'']) {
                Some(self.text()?)
            } else {
                self.long_text()?.map(str::to_owned)
            };
            self.skip_space()?;
            name.filter(|_| self.take("]"))
        } else {
            let word = self.word();
            let known_comments = self.comments.len();
            self.at += word.len();
            self.skip_space()?;
            if !self.rest().starts_with('=') {
                // The comments will be read again.
                self.comments.truncate(known_comments);
                self.at = start;
                return Ok(None);
            }
            is_name(word).then(|| word.to_owned())
        };
        self.skip_space()?;
        if name.is_none() || !self.take("=") {
            self.at = start;
            return Err(self.not_data());
        }
        self.skip_space()?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use crate::LARGEST;

    use super::*;

    fn error(file: &str) -> Error {
        parse(file).err().unwrap()
    }

    #[test]
    fn needs_are_a_list_of_texts() {
        let needs_of = |native: &str| {
            let file = parse(&format!("return {{ native = {native} }}")).unwrap();
            needs(file.get("native").unwrap().table().unwrap())
        };
        assert_eq!(needs_of("{}"), Ok(BTreeSet::new()));
        assert_eq!(needs_of("{ needs = {} }"), Ok(BTreeSet::new()));
        let both = BTreeSet::from(["a".to_owned(), "b".to_owned()]);
        assert_eq!(needs_of("{ needs = { \"b\", \"a\", \"b\" } }"), Ok(both));
        for wrong in [
            "\"a\"",
            "{ 1 }",
            "{ a = \"b\" }",
            "{ \"a\", b = true }",
            "nil",
        ] {
            let error = needs_of(&format!("{{ needs = {wrong} }}")).unwrap_err();
            assert!(error.contains("is not a list of names"), "{error}");
        }
    }

    #[test]
    fn it_reads_plain_data() {
        let file = r#"--[=[ Ours ]] ]=]
return { -- ü
    package = { name = 'a "b"', ["version"] = "1\\2"; private = true, size = -1.5e3 },
    systems = { "one", "two" },
};"#;
        let table = parse(file).unwrap();
        let package = table.get("package").unwrap().table().unwrap();
        assert_eq!(package.get("name").unwrap().text(), Some("a \"b\""));
        assert_eq!(package.get("version").unwrap().text(), Some("1\\2"));
        assert_eq!(package.fields.len(), 4);
        let systems = table.get("systems").unwrap().table().unwrap();
        let systems: Vec<_> = systems.items.iter().filter_map(Value::text).collect();
        assert_eq!(systems, ["one", "two"]);
    }

    #[test]
    fn it_reads_every_way_to_write_a_number_or_a_text() {
        for number in [
            "1", "-1", "1_000", ".5", "1.", "1e-3", "1.5E+3", "0xFf", "0b1_0",
        ] {
            parse(&format!("return {{ {number}, a = {number} }}")).unwrap();
        }
        for (text, expected) in [
            (r#""\x2e/\46\u{fc}\n""#, "./.ü\n"),
            (r#"'\'\q\\'"#, "'q\\"),
            ("'a\\z \n  b\\\nc'", "ab\nc"),
            ("[[\na]b]]", "a]b"),
            ("[=[ ]] ]=]", " ]] "),
        ] {
            let file = format!("return {{ {text}, a = {text} }}");
            let table = parse(&file).unwrap();
            assert_eq!(table.items[0].text(), Some(expected), "{text}");
            assert_eq!(table.get("a").unwrap().text(), Some(expected), "{text}");
            let table = parse(&format!("return {{ [ {text} ] = 1 }}")).unwrap();
            assert!(table.get(expected).is_some(), "{text}");
        }
    }

    #[test]
    fn it_says_what_is_no_data() {
        assert!(error("local a = 1\nreturn {}").starts_with("line 1: neoc does not run"));
        assert!(error("return {\n\ta = f(),\n}").contains("line 2: neoc does not run"));
        assert!(error("return { a = 1 b = 2 }").contains("without `b = 2 }`"));
        assert!(error("return { a = 1, a = 2 }").contains("`a` is there twice"));
        assert!(error("return { a = 1 + 1 }").contains("without `+ 1 }`"));
        assert!(error("return {} + 1").contains("without `+ 1`"));
        assert!(error("return { = 1 }").contains("without `= 1 }`"));
        assert!(error("return { end = 1 }").contains("without `end = 1 }`"));
        assert!(error("return { 1a = 1 }").contains("without `1a = 1 }`"));
        for number in [
            "1abc", "1e", "0x", "0b2", "1.2.3", "-", "--1", "inf", "._1", "_0x1",
        ] {
            parse(&format!("return {{ a = {number} }}")).err().unwrap();
        }
        for text in [
            r"\xf",
            r"\x+1",
            r"\256",
            r"\u{}",
            r"\u{110000}",
            r"\u{1",
            r"\xff",
        ] {
            assert!(error(&format!("return {{ a = \"{text}\" }}")).contains("a text"));
        }
        for (file, start) in [
            ("return {\n\ta = \"b\n}", "line 2: a text has no end"),
            ("return {\n\ta = 1,\n\ta = 2\n}", "line 3: `a` is there"),
            ("return {\n\ta = [[\n\n", "line 2: a text or comment"),
            ("return {\n\ta = '\\\n\\xg1' }", "line 3: a text has a `\\`"),
        ] {
            assert!(error(file).starts_with(start), "{}", error(file));
        }
        assert!(error(&" ".repeat(LARGEST + 1)).contains("is larger than"));
        assert!(error("return 1").contains("must return a table"));
        assert!(error("return { a = \"b\n\" }").contains("a text has no end"));
        assert!(error("return {} --[[").contains("a text or comment has no end"));
        assert!(error("return {").contains("the end of the line"));
        assert!(error("").contains("the end of the line"));
        assert!(error(&format!("return {}", "{".repeat(100_000))).contains("too many tables"));
    }
}
