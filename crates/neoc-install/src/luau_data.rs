//! Reads and changes files such as `loom.config.luau`: Luau that only returns a table of plain data. Nothing in them is
//! run, because they come with packages that nobody has looked at. A change keeps comments and everything else.

use std::{collections::BTreeMap, ops::Range};

use crate::Error;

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
    let mut reader = Reader { file, at: 0 };
    reader.file().map_err(|error| {
        let line = file[..reader.at].matches('\n').count() + 1;
        format!("line {line}: {error}")
    })
}

/// Another text for one place in a file.
pub struct Edit {
    place: Range<usize>,
    text: String,
}

/// The places must not overlap.
pub fn apply(file: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| edit.place.start);
    let mut changed = String::with_capacity(file.len());
    let mut done = 0;
    for Edit { place, text } in edits {
        changed.push_str(&file[done..place.start]);
        changed.push_str(&text);
        done = place.end;
    }
    changed + &file[done..]
}

pub fn replace(value: &Value, text: String) -> Edit {
    Edit {
        place: value.place.clone(),
        text,
    }
}

/// Takes a field out of its table, with its line if nothing else is on that. A comment stays.
pub fn remove(file: &str, field: &Field) -> Edit {
    let Entry { place, separator } = &field.entry;
    let end = separator.map_or(place.end, |separator| separator + 1);
    // What is between the value and the separator is only space and comments.
    let kept = file[place.end..separator.unwrap_or(end)].trim_ascii_start();
    let (before, after) = (&file[..place.start], &file[end..]);
    let line_start = before.trim_end_matches([' ', '\t']);
    let next = after.trim_start_matches(' ');
    match after.trim_start_matches([' ', '\t']).strip_prefix('\n') {
        Some(next_line) if kept.is_empty() && line_start.ends_with('\n') => Edit {
            place: line_start.len()..file.len() - next_line.len(),
            text: String::new(),
        },
        _ if kept.is_empty() => Edit {
            place: place.start..file.len() - next.len(),
            text: String::new(),
        },
        _ => Edit {
            place: place.start..end,
            text: kept.to_owned(),
        },
    }
}

/// Puts entries such as `pears = 1` at the end of a table, laid out as the others there.
pub fn insert(file: &str, table: &Table, entries: &[String]) -> String {
    if entries.is_empty() {
        return file.to_owned();
    }
    let mut edits = Vec::new();
    if let Some(Entry {
        place,
        separator: None,
    }) = &table.last_entry
    {
        edits.push(Edit {
            place: place.end..place.end,
            text: ",".to_owned(),
        });
    }
    let before = &file[..table.end];
    let last_line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    let indent = &last_line[..last_line.len() - last_line.trim_start().len()];
    let lines = || -> String {
        let lines = entries.iter();
        lines.map(|entry| format!("\t{entry},\n{indent}")).collect()
    };
    let before_space = before.trim_end().len();
    edits.push(if last_line == indent {
        Edit {
            place: table.end..table.end,
            text: lines(),
        }
    } else if table.last_entry.is_some() {
        Edit {
            place: before_space..table.end,
            text: format!(" {} ", entries.join(", ")),
        }
    } else {
        // An empty table on one line gets lines of its own.
        Edit {
            place: before_space..table.end,
            text: format!("\n{indent}{}", lines()),
        }
    });
    apply(file, edits)
}

/// How a table names a field.
pub fn key(name: &str) -> String {
    if is_name(name) {
        name.to_owned()
    } else {
        format!("[\"{name}\"]")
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
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.file[self.at..]
    }

    fn file(&mut self) -> Result<Table, Error> {
        self.skip_space()?;
        if self.word() != "return" {
            return Err(self.not_data());
        }
        self.at += "return".len();
        self.skip_space()?;
        let Kind::Table(table) = self.value(0)?.kind else {
            return Err("the file must return a table".to_owned());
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

    fn not_data(&self) -> Error {
        let line = self.rest().lines().next().unwrap_or_default();
        let found: String = line.chars().take(20).collect();
        let found = if found.is_empty() {
            "the end of the line".to_owned()
        } else {
            format!("`{found}`")
        };
        format!(
            "neoc does not run this file, so it can only return a table of plain data, without {found} here"
        )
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

    /// Skips comments too.
    fn skip_space(&mut self) -> Result<(), Error> {
        loop {
            self.at = self.file.len() - self.rest().trim_ascii_start().len();
            if !self.take("--") {
                return Ok(());
            }
            if self.long_text()?.is_none() {
                self.at += self.rest().find('\n').unwrap_or(self.rest().len());
            }
        }
    }

    /// Reads what is in `[[...]]`, `[=[...]=]` and so on. `None` if there is something else.
    fn long_text(&mut self) -> Result<Option<&'a str>, Error> {
        let Some(start) = self.rest().strip_prefix('[') else {
            return Ok(None);
        };
        let after_level = start.trim_start_matches('=');
        let level = &start[..start.len() - after_level.len()];
        let Some(text) = after_level.strip_prefix('[') else {
            return Ok(None);
        };
        let end = format!("]{level}]");
        let length = text.find(&end).ok_or("a text or comment has no end")?;
        self.at = self.file.len() - text.len() + length + end.len();
        Ok(Some(&text[..length]))
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        let start = self.at;
        let kind = match self.rest().bytes().next() {
            Some(b'{') if depth < DEEPEST => Kind::Table(self.table(depth + 1)?),
            Some(b'{') => return Err("there are too many tables in tables".to_owned()),
            Some(b'"' | b'\'') => Kind::Text(self.text()?),
            Some(b'[') => {
                let text = self.long_text()?.ok_or_else(|| self.not_data())?;
                // Luau leaves out a first line that is empty.
                let text = text
                    .strip_prefix("\r\n")
                    .or(text.strip_prefix('\n'))
                    .unwrap_or(text);
                Kind::Text(text.to_owned())
            }
            _ => self.other()?,
        };
        Ok(Value {
            kind,
            place: start..self.at,
        })
    }

    fn other(&mut self) -> Result<Kind, Error> {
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
    fn text(&mut self) -> Result<String, Error> {
        let quote = self.take_byte();
        let mut text = Vec::new();
        loop {
            match self.take_byte() {
                None | Some(b'\n' | b'\r') => return Err("a text has no end".to_owned()),
                byte if byte == quote => break,
                Some(b'\\') => self.escape(&mut text)?,
                Some(byte) => text.push(byte),
            }
        }
        String::from_utf8(text).map_err(|_| "a text is not UTF-8".to_owned())
    }

    /// Reads what is behind a `\`.
    fn escape(&mut self, text: &mut Vec<u8>) -> Result<(), Error> {
        let unknown = || "a text has a `\\` with something that Luau does not know".to_owned();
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
                self.at = self.file.len() - self.rest().trim_ascii_start().len();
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

    fn table(&mut self, depth: usize) -> Result<Table, Error> {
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
            table.last_entry = Some(entry.clone());
            match name {
                Some(name) => table.add(Field { name, value, entry })?,
                None => table.items.push(value),
            }
        }
    }

    /// Reads `name =` or `["name"] =`. `None` if the next entry has no name.
    fn name(&mut self) -> Result<Option<String>, Error> {
        let start = self.at;
        let is_long_text = self.long_text()?.is_some();
        self.at = start;
        if is_long_text {
            return Ok(None);
        }
        let name = if self.take("[") {
            self.skip_space()?;
            let is_text = self.rest().starts_with(['"', '\'']);
            let name = is_text.then(|| self.text()).transpose()?;
            self.skip_space()?;
            name.filter(|_| self.take("]"))
        } else {
            let word = self.word();
            self.at += word.len();
            self.skip_space()?;
            if !self.rest().starts_with('=') {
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
    use super::*;

    fn error(file: &str) -> Error {
        parse(file).err().unwrap()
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
        assert!(error("return 1").contains("must return a table"));
        assert!(error("return { a = \"b\n\" }").contains("a text has no end"));
        assert!(error("return {} --[[").contains("a text or comment has no end"));
        assert!(error("return {").contains("the end of the line"));
        assert!(error("").contains("the end of the line"));
        assert!(error(&format!("return {}", "{".repeat(100_000))).contains("too many tables"));
    }

    #[test]
    fn a_field_goes_with_its_line() {
        for (before, after) in [
            ("return { a = 1, b = 2 }", "return { b = 2 }"),
            ("return { b = 2, a = 1 }", "return { b = 2, }"),
            ("return {\n\ta = 1,\n\tb = 2,\n}", "return {\n\tb = 2,\n}"),
            ("return {\n\ta = 1, -- one\n}", "return {\n\t-- one\n}"),
            (
                "return { a = 1 --[[one]], b = 2 }",
                "return { --[[one]] b = 2 }",
            ),
            (
                "return { a = 1 -- one\n, b = 2 }",
                "return { -- one\n b = 2 }",
            ),
        ] {
            let table = parse(before).unwrap();
            let field = table.fields.iter().find(|field| field.name == "a");
            let edit = remove(before, field.unwrap());
            assert_eq!(apply(before, vec![edit]), after);
            parse(after).unwrap();
        }
    }

    #[test]
    fn a_new_entry_looks_like_the_others() {
        for (before, after) in [
            ("return {}", "return {\n\ta = 1,\n}"),
            ("return { b = 2 }", "return { b = 2, a = 1 }"),
            ("return { b = 2, }", "return { b = 2, a = 1 }"),
            (
                "return {\n\tb = 2 -- two\n}\n",
                "return {\n\tb = 2, -- two\n\ta = 1,\n}\n",
            ),
            (
                "return {\n\tb = 2,\n\t-- end\n}\n",
                "return {\n\tb = 2,\n\t-- end\n\ta = 1,\n}\n",
            ),
            ("return {\n}", "return {\n\ta = 1,\n}"),
        ] {
            let table = parse(before).unwrap();
            assert_eq!(insert(before, &table, &["a = 1".to_owned()]), after);
            parse(after).unwrap();
        }
        let table = parse("return {}").unwrap();
        let entries = ["a = 1", "b = 2"].map(str::to_owned);
        assert_eq!(
            insert("return {}", &table, &entries),
            "return {\n\ta = 1,\n\tb = 2,\n}"
        );
    }
}
