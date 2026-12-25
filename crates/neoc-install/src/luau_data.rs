//! Reads and changes files such as `loom.config.luau`: Luau that only returns a table of plain data. Nothing in them is
//! run, because they come with packages that nobody has looked at. A change keeps comments and everything else.

use std::ops::Range;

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

pub struct Table {
    /// In the order of the file.
    pub fields: Vec<Field>,
    /// What has no name.
    pub items: Vec<Value>,
    /// Where its `}` is.
    end: usize,
    /// Where its last entry ends, and whether a comma is behind that.
    last_entry: Option<(usize, bool)>,
}

pub struct Field {
    pub name: String,
    pub value: Value,
    /// From its name to the comma behind it, if there is one.
    place: Range<usize>,
}

impl Table {
    pub fn get(&self, name: &str) -> Option<&Value> {
        let mut fields = self.fields.iter();
        fields
            .find(|field| field.name == name)
            .map(|field| &field.value)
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
    let table = reader.file().map_err(|error| {
        let line = file[..reader.at].matches('\n').count() + 1;
        format!("line {line}: {error}")
    })?;
    Ok(table)
}

/// Puts an entry such as `pears = 1` at the end of a table, laid out as the others there.
pub fn insert(file: &str, table: &Table, entry: &str) -> String {
    let (file, end) = match table.last_entry {
        Some((last, false)) => {
            let with_comma = format!("{},{}", &file[..last], &file[last..]);
            (with_comma, table.end + 1)
        }
        _ => (file.to_owned(), table.end),
    };
    let (before, after) = file.split_at(end);
    let last_line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    let indent = &last_line[..last_line.len() - last_line.trim_start().len()];
    if last_line == indent {
        format!("{before}\t{entry},\n{indent}{after}")
    } else if table.last_entry.is_some() {
        format!("{} {entry} {after}", before.trim_end())
    } else {
        // An empty table on one line gets lines of its own.
        format!("{}\n{indent}\t{entry},\n{indent}{after}", before.trim_end())
    }
}

/// Takes a field out of its table, with its line if nothing else is on that.
pub fn remove(file: &str, field: &Field) -> String {
    let (before, after) = (&file[..field.place.start], &file[field.place.end..]);
    let line_start = before.trim_end_matches([' ', '\t']);
    match after.trim_start_matches([' ', '\t']).strip_prefix('\n') {
        Some(next_line) if line_start.ends_with('\n') => format!("{line_start}{next_line}"),
        _ => format!("{before}{}", after.trim_start_matches(' ')),
    }
}

pub fn replace(file: &str, place: &Range<usize>, value: &str) -> String {
    format!("{}{value}{}", &file[..place.start], &file[place.end..])
}

/// How a table names a field.
pub fn key(name: &str) -> String {
    let is_word = !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && name.bytes().all(is_word_byte)
        && !KEYWORDS.contains(&name);
    if is_word {
        name.to_owned()
    } else {
        format!("[\"{name}\"]")
    }
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// `]]` for a comment that starts with `--[[`, `]=]` for `--[=[`, and so on. `None` for one that ends with its line.
fn end_of_long_comment(comment: &str) -> Option<String> {
    let start = comment.strip_prefix('[')?;
    let level = start.len() - start.trim_start_matches('=').len();
    start[level..]
        .starts_with('[')
        .then(|| format!("]{}]", "=".repeat(level)))
}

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

    fn word(&self) -> &'a str {
        let rest = self.rest();
        let end = rest.bytes().position(|byte| !is_word_byte(byte));
        &rest[..end.unwrap_or(rest.len())]
    }

    /// Skips comments too.
    fn skip_space(&mut self) -> Result<(), Error> {
        loop {
            self.at = self.file.len() - self.rest().trim_ascii_start().len();
            if !self.rest().starts_with("--") {
                return Ok(());
            }
            let comment = &self.rest()["--".len()..];
            let length = match end_of_long_comment(comment) {
                Some(end) => comment.find(&end).ok_or("a comment has no end")? + end.len(),
                None => comment.find('\n').unwrap_or(comment.len()),
            };
            self.at += "--".len() + length;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        let start = self.at;
        let kind = match self.rest().bytes().next() {
            Some(b'{') if depth < DEEPEST => Kind::Table(self.table(depth + 1)?),
            Some(b'{') => return Err("there are too many tables in tables".to_owned()),
            Some(b'"' | b'\'') => self.text()?.map_or(Kind::Other, Kind::Text),
            _ => self.other()?,
        };
        Ok(Value {
            kind,
            place: start..self.at,
        })
    }

    fn other(&mut self) -> Result<Kind, Error> {
        let start = self.at;
        self.take("-");
        let word = self.word();
        let is_number = word.starts_with(|first: char| first.is_ascii_digit());
        if !is_number && !(self.at == start && ["true", "false", "nil"].contains(&word)) {
            self.at = start;
            return Err(self.not_data());
        }
        self.at += word.len();
        if is_number && self.take(".") {
            self.at += self.word().len();
        }
        Ok(Kind::Other)
    }

    /// `None` for a text that Luau writes in a way that nothing here needs, such as with `\u{...}`.
    fn text(&mut self) -> Result<Option<String>, Error> {
        let quote = self.rest().chars().next();
        let mut text = Some(String::new());
        let mut letters = self.rest().char_indices().skip(1);
        while let Some((at, letter)) = letters.next() {
            let letter = match letter {
                _ if Some(letter) == quote => {
                    self.at += at + letter.len_utf8();
                    return Ok(text);
                }
                '\n' => break,
                '\\' => match letters.next() {
                    Some((_, letter @ ('\\' | '"' | '\''))) => Some(letter),
                    Some((_, 'n')) => Some('\n'),
                    Some((_, 't')) => Some('\t'),
                    _ => None,
                },
                letter => Some(letter),
            };
            match (letter, &mut text) {
                (Some(letter), Some(text)) => text.push(letter),
                _ => text = None,
            }
        }
        Err("a text has no end".to_owned())
    }

    fn table(&mut self, depth: usize) -> Result<Table, Error> {
        self.take("{");
        let mut table = Table {
            fields: Vec::new(),
            items: Vec::new(),
            end: 0,
            last_entry: None,
        };
        loop {
            self.skip_space()?;
            table.end = self.at;
            if self.take("}") {
                return Ok(table);
            }
            if table.last_entry.is_some_and(|(_, has_comma)| !has_comma) {
                return Err(self.not_data());
            }
            let start = self.at;
            let name = self.name()?;
            if let Some(name) = &name
                && table.get(name).is_some()
            {
                return Err(format!("`{name}` is there twice"));
            }
            let value = self.value(depth)?;
            let end = self.at;
            self.skip_space()?;
            let has_comma = self.take(",") || self.take(";");
            let end = if has_comma { self.at } else { end };
            table.last_entry = Some((end, has_comma));
            match name {
                Some(name) => table.fields.push(Field {
                    name,
                    value,
                    place: start..end,
                }),
                None => table.items.push(value),
            }
        }
    }

    /// Reads `name =` or `["name"] =`. `None` if the next entry has no name.
    fn name(&mut self) -> Result<Option<String>, Error> {
        let start = self.at;
        let name = if self.take("[") {
            self.skip_space()?;
            let is_text = self.rest().starts_with(['"', '\'']);
            let name = if is_text { self.text()? } else { None };
            self.skip_space()?;
            match name {
                Some(name) if self.take("]") => name,
                _ => {
                    self.at = start;
                    return Err(self.not_data());
                }
            }
        } else {
            let word = self.word();
            self.at += word.len();
            word.to_owned()
        };
        self.skip_space()?;
        if !name.is_empty() && self.take("=") {
            self.skip_space()?;
            return Ok(Some(name));
        }
        self.at = start;
        Ok(None)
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
    fn it_says_what_is_no_data() {
        assert!(error("local a = 1\nreturn {}").starts_with("line 1: neoc does not run"));
        assert!(error("return {\n\ta = f(),\n}").contains("line 2: neoc does not run"));
        assert!(error("return { a = 1 b = 2 }").contains("without `b = 2 }`"));
        assert!(error("return { a = 1, a = 2 }").contains("`a` is there twice"));
        assert!(error("return { a = 1 + 1 }").contains("without `+ 1 }`"));
        assert!(error("return {} + 1").contains("without `+ 1`"));
        assert!(error("return { = 1 }").contains("without `= 1 }`"));
        assert!(error("return 1").contains("must return a table"));
        assert!(error("return { a = \"b\n\" }").contains("a text has no end"));
        assert!(error("return {} --[[").contains("a comment has no end"));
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
        ] {
            let table = parse(before).unwrap();
            let field = table.fields.iter().find(|field| field.name == "a");
            assert_eq!(remove(before, field.unwrap()), after);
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
            assert_eq!(insert(before, &table, "a = 1"), after);
            parse(after).unwrap();
        }
    }
}
