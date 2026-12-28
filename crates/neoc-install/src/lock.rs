use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, TomlError, value};

use crate::{
    Error, checksum,
    names::{self, Dependencies},
    source::{Line, Source},
};

pub const FILE: &str = "neoc.lock";
/// What helps if it is damaged.
pub const REPAIR: &str = "Take it from version control again, or delete it and run `neoc install`";
const VERSION: i64 = 1;
/// Where a package comes from is under one of these.
const RELEASE: &str = "release";
const OTHER: &str = "source";
const HEADER: &str =
    "# Written by `neoc install`. Keep it in version control, and do not change it.\n";

/// Every package of a project, so that everyone gets the same ones.
#[derive(Default)]
pub struct Lock {
    /// What the manifest named when this was written.
    pub dependencies: Dependencies,
    pub packages: Packages,
}

/// The chosen packages, one for each [`Line`].
pub type Packages = BTreeMap<Line, Package>;

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub source: Source,
    /// That a tag or branch of a Git repository led to. Only for those.
    pub commit: Option<String>,
    /// What the package says in its manifest. Nothing for a release, which has it in its name.
    pub version: Option<String>,
    /// Of its files, by [`Files::checksum`](crate::archive::Files::checksum). For a folder it is not in `neoc.lock`: neoc finds it out each time.
    pub checksum: String,
    /// Whether its aliases lead to its folder `src`, because it has an `init.luau` or `init.lua` there and none at the top.
    pub starts_in_src: bool,
    /// As its own manifest names them. The installed ones can be newer.
    pub dependencies: Dependencies,
    /// The checksum of its native module for each system that has one.
    pub native: BTreeMap<String, String>,
}

impl Lock {
    pub fn parse(text: &str, origin: &Path) -> Result<Self, Error> {
        let origin = origin.display();
        let damaged = |error: Error| format!("{origin}: {error}. {REPAIR}");
        let document: DocumentMut = text.parse().map_err(|error: TomlError| {
            let start = error.span().map_or(0, |span| span.start);
            let line = text[..start].matches('\n').count() + 1;
            damaged(format!("line {line}: {}", error.message()))
        })?;
        match document.get("version").and_then(Item::as_integer) {
            Some(VERSION) => Self::read(&document).map_err(damaged),
            Some(version) => Err(format!(
                "{origin}: this neoc knows version {VERSION} of the file, and not {version}. Install the neoc that the others in \
                 this project have"
            )),
            None => Err(damaged("it has no `version`".to_owned())),
        }
    }

    fn read(document: &DocumentMut) -> Result<Self, Error> {
        let mut packages = Packages::new();
        if let Some(tables) = document.get("package") {
            for table in tables
                .as_array_of_tables()
                .ok_or("`package` is not a list")?
            {
                let package = Package::read(table)?;
                if let Some(other) = packages.insert(package.source.line(), package) {
                    return Err(format!(
                        "it has two compatible versions of a package, and one of them is `{}`",
                        other.source
                    ));
                }
            }
        }
        let lock = Self {
            dependencies: parse_dependencies(document.get("dependencies"))?,
            packages,
        };
        lock.check_complete()?;
        Ok(lock)
    }

    /// Nothing if it has another version of the package.
    pub fn locked(&self, source: &Source) -> Option<&Package> {
        let package = self.packages.get(&source.line());
        package.filter(|package| package.source == *source)
    }

    /// A merge of two branches can leave a file that lacks something, or that has what nobody needs any more.
    fn check_complete(&self) -> Result<(), Error> {
        let mut needed = BTreeSet::new();
        let mut open: Vec<_> = self.dependencies.values().collect();
        while let Some(wanted) = open.pop() {
            let line = wanted.line();
            let package = self.packages.get(&line);
            let package = package.filter(|found| !found.source.is_older_than(wanted));
            let package = package.ok_or_else(|| format!("it lacks `{wanted}`"))?;
            if needed.insert(line) {
                open.extend(package.dependencies.values());
            }
        }
        let mut packages = self.packages.iter();
        match packages.find(|(line, _)| !needed.contains(line)) {
            Some((_, package)) => Err(format!("nothing needs its `{}`", package.source)),
            None => Ok(()),
        }
    }

    pub fn text(&self) -> String {
        let mut document = DocumentMut::new();
        document.decor_mut().set_prefix(HEADER);
        document["version"] = value(VERSION);
        document["dependencies"] =
            Item::Table(self.dependencies.iter().map(dependency_entry).collect());
        let packages: ArrayOfTables = self.packages.values().map(Package::table).collect();
        if !packages.is_empty() {
            document["package"] = Item::ArrayOfTables(packages);
        }
        document.to_string()
    }
}

/// Reads a table such as `pears = "example/pears@v1.2.0"`.
fn parse_dependencies(item: Option<&Item>) -> Result<Dependencies, Error> {
    let Some(item) = item else {
        return Ok(Dependencies::new());
    };
    let table = item
        .as_table_like()
        .ok_or("`dependencies` is not a table")?;
    names::checked_dependencies(table.iter().map(|(name, source)| {
        let source = source.as_str();
        let source = source.ok_or_else(|| format!("`{name}` is not a text"))?;
        Ok((name, source.parse()?))
    }))
}

fn dependency_entry((name, source): (&String, &Source)) -> (String, toml_edit::Value) {
    (name.clone(), source.text().into())
}

/// By SHA-1 or SHA-256.
fn is_commit(text: &str) -> bool {
    [40, 64].contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Package {
    fn read(table: &Table) -> Result<Self, Error> {
        let text = |key| {
            let item = table.get(key).and_then(Item::as_str);
            item.ok_or_else(|| format!("a package has no `{key}`"))
        };
        let source: Source = text(if table.contains_key(OTHER) {
            OTHER
        } else {
            RELEASE
        })?
        .parse()?;
        let check = |checksum: &str| match checksum::is_valid(checksum) {
            true => Ok(checksum.to_owned()),
            false => Err(format!(
                "a checksum of `{source}` does not have 64 digits from 0 to 9 and a to f"
            )),
        };
        let checksum = match source {
            Source::Folder(_) => String::new(),
            _ => check(text("checksum")?)?,
        };
        let commit = match source {
            Source::Git(_) => Some(text("commit")?),
            _ => None,
        };
        if commit.is_some_and(|commit| !is_commit(commit)) {
            return Err(format!("the `commit` of `{source}` is none"));
        }
        let starts_in_src = table.get("starts_in_src").map(|value| {
            let value = value.as_bool();
            value.ok_or("a `starts_in_src` is neither true nor false")
        });
        let mut native = BTreeMap::new();
        if let Some(systems) = table.get("native") {
            for (system, checksum) in systems
                .as_table_like()
                .ok_or("`native` is not a table")?
                .iter()
            {
                native.insert(
                    system.to_owned(),
                    check(checksum.as_str().unwrap_or_default())?,
                );
            }
        }
        Ok(Self {
            dependencies: parse_dependencies(table.get("dependencies"))?,
            starts_in_src: starts_in_src.transpose()?.unwrap_or_default(),
            commit: commit.map(str::to_owned),
            version: text("version").ok().map(str::to_owned),
            source,
            checksum,
            native,
        })
    }

    /// The same entries as in the file, as a document of its own by which packages are compared.
    pub fn record(&self) -> String {
        DocumentMut::from(self.table()).to_string()
    }

    fn table(&self) -> Table {
        let mut table = Table::new();
        let kind = match self.source {
            Source::Release(_) => RELEASE,
            _ => OTHER,
        };
        table[kind] = value(self.source.text());
        if let Some(commit) = &self.commit {
            table["commit"] = value(commit);
        }
        if let Some(version) = &self.version {
            table["version"] = value(version);
        }
        if !matches!(self.source, Source::Folder(_)) {
            table["checksum"] = value(&self.checksum);
        }
        if self.starts_in_src {
            table["starts_in_src"] = value(true);
        }
        if !self.dependencies.is_empty() {
            let dependencies: InlineTable =
                self.dependencies.iter().map(dependency_entry).collect();
            table["dependencies"] = value(dependencies);
        }
        if !self.native.is_empty() {
            table["native"] = Item::Table(self.native.iter().collect());
        }
        table
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(release: &str, dependencies: &[(&str, &str)]) -> Package {
        Package {
            source: release.parse().unwrap(),
            commit: None,
            version: None,
            checksum: checksum::of(release.as_bytes()),
            starts_in_src: true,
            dependencies: named(dependencies),
            native: BTreeMap::from([(
                "x86_64-unknown-linux-gnu".to_owned(),
                checksum::of(b"library"),
            )]),
        }
    }

    fn named(dependencies: &[(&str, &str)]) -> Dependencies {
        let parse = |(name, release): &(&str, &str)| ((*name).to_owned(), release.parse().unwrap());
        dependencies.iter().map(parse).collect()
    }

    fn lock(dependencies: &[(&str, &str)], packages: &[Package]) -> Lock {
        Lock {
            dependencies: named(dependencies),
            packages: packages
                .iter()
                .map(|package| (package.source.line(), package.clone()))
                .collect(),
        }
    }

    fn parse(text: &str) -> Result<Lock, Error> {
        Lock::parse(text, Path::new(FILE))
    }

    #[test]
    fn it_reads_what_it_writes() {
        let git = "git+https://example.com/figs.git#main";
        let from_git = Package {
            commit: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
            version: Some("1.0.0".to_owned()),
            native: BTreeMap::new(),
            ..package(git, &[("nuts", "file:../nuts")])
        };
        let folder = Package {
            checksum: String::new(),
            native: BTreeMap::new(),
            ..package("file:../nuts", &[])
        };
        let packages = [
            from_git,
            folder,
            package("a/pears@v1.2.0", &[("plums", "a/plums@v1.0.0")]),
            package("a/plums@v1.3.0", &[]),
            package("a/plums@v2.0.0", &[]),
        ];
        let written = lock(
            &[
                ("figs", git),
                ("pears", "a/pears@v1.0.0"),
                ("plums", "a/plums@v2.0.0"),
            ],
            &packages,
        );
        let read = parse(&written.text()).unwrap();
        assert_eq!(read.dependencies, written.dependencies);
        assert_eq!(read.packages, written.packages);
        assert_eq!(read.text(), written.text());
    }

    #[test]
    fn it_refuses_what_is_not_whole() {
        let error = |text: &str| parse(text).err().unwrap();
        assert!(error("").contains("no `version`"));
        let newer = error("version = 2");
        assert!(newer.contains("Install the neoc") && !newer.contains("delete"));
        assert!(
            error(&lock(&[("pears", "a/pears@v1.0.0")], &[]).text())
                .contains("lacks `a/pears@v1.0.0`")
        );
        let text = lock(&[], &[package("a/pears@v1.2.0", &[])]).text();
        assert!(error(&text).contains("nothing needs its `a/pears@v1.2.0`"));
        assert!(error(&text.replace(&checksum::of(b"library"), "")).contains("checksum"));
        let lines: Vec<_> = text
            .lines()
            .filter(|line| !line.starts_with("checksum"))
            .collect();
        assert!(error(&lines.join("\n")).contains("no `checksum`"));
        let odd = text.replace("starts_in_src = true", "starts_in_src = 1");
        assert!(error(&odd).contains("neither true nor false"));
    }
}
