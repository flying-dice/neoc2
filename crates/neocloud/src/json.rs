//! JSON documents that scripts hold by handles. The values stay here until a script asks for one, so a large document costs its VM next to nothing.
//!
//! `luau/platform/json.luau` makes the handles from these functions. The limit of a VM does not count what is here, so there is one of its own.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use luau_vm::{Module, Object, Offer, Returned, State, TextError, Value, copied};
use serde_json::{Number, Value as Document};

use crate::library::module;

pub const MODULE: Module = module(c"@neocloud-host/json", || {
    vec![
        Offer::new(c"parse", parse),
        Offer::new(c"build", build),
        Offer::new(c"is_list", is_list),
        Offer::new(c"len", len),
        Offer::new(c"get", get),
        Offer::new(c"at", at),
        Offer::new(c"set", set),
        Offer::new(c"put", put),
        Offer::new(c"text", text),
        Offer::new(c"flatten", flatten),
        Offer::new(c"no_room", || NO_ROOM.to_owned()),
    ]
});

/// For all documents of a VM, as each value is counted below.
const MOST_BYTES: usize = 64 << 20;
const NO_ROOM: &str = "the JSON values of this VM take more than 64 MiB";
/// Of any value, also one of a text or a container, with its place in a list or map that has grown.
const BYTES_OF_VALUE: usize = 64;
/// Of a list or map, besides what is in it.
const BYTES_OF_CONTAINER: usize = 128;
/// How many lists and maps can be in each other. As in `serde_json`, whose functions call themselves for each, as those here do. It refuses the 128th.
const DEEPEST: usize = 127;

type Outcome<T> = Result<T, TextError>;

fn error<T>(problem: &str) -> Outcome<T> {
    Err(TextError(problem.to_owned()))
}

thread_local! {
    /// By the documents of the VM that this thread runs.
    static TAKEN: Cell<usize> = const { Cell::new(0) };
}

/// A part of [`MOST_BYTES`], until this is dropped.
#[derive(Default)]
pub struct Room(usize);

impl Room {
    fn take(&mut self, bytes: usize) -> Outcome<()> {
        let taken = TAKEN.get().saturating_add(bytes);
        if taken > MOST_BYTES {
            return error(NO_ROOM);
        }
        TAKEN.set(taken);
        self.0 += bytes;
        Ok(())
    }

    /// No more than was taken.
    fn give_back(&mut self, bytes: usize) {
        self.0 -= bytes;
        TAKEN.set(TAKEN.get() - bytes);
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.give_back(self.0);
    }
}

/// A handle has a [`Json::Container`]. Only while a script passes a value on, it has another one. A clone is the same container, for another handle.
#[derive(Clone)]
enum Json {
    Null,
    Boolean(bool),
    Number(Number),
    Text(Rc<str>),
    /// Shared by the handles for it and by what it is in. That is one other container at most, so none is in itself.
    Container(Rc<Container>),
}

struct Container {
    /// How many are around it, with itself. It never moves to another one: whoever puts it there makes a copy.
    depth: usize,
    inside: RefCell<Inside>,
}

struct Inside {
    room: Room,
    content: Content,
}

enum Content {
    List(Vec<Json>),
    Map(BTreeMap<String, Json>),
}

impl Json {
    fn bytes(&self) -> usize {
        let of_text = match self {
            Self::Text(text) => text.len(),
            _ => 0,
        };
        BYTES_OF_VALUE + of_text
    }

    /// The same value again, with copies of all containers, for a place inside of `depth - 1` others.
    fn copy(&self, depth: usize) -> Outcome<Self> {
        Ok(match self {
            Self::Container(container) => match &container.inside.borrow().content {
                Content::List(items) => {
                    let copy = Container::new(depth, Content::List(Vec::new()))?;
                    for item in items {
                        copy.push(item.copy(depth + 1)?)?;
                    }
                    Self::Container(copy)
                }
                Content::Map(fields) => {
                    let copy = Container::new(depth, Content::Map(BTreeMap::new()))?;
                    for (name, value) in fields {
                        copy.insert(name.clone(), value.copy(depth + 1)?)?;
                    }
                    Self::Container(copy)
                }
            },
            plain => plain.clone(),
        })
    }

    fn from_document(document: Document, depth: usize) -> Outcome<Self> {
        Ok(match document {
            Document::Null => Self::Null,
            Document::Bool(boolean) => Self::Boolean(boolean),
            Document::Number(number) => Self::Number(number),
            Document::String(text) => Self::Text(text.into()),
            Document::Array(items) => {
                let list = Container::new(depth, Content::List(Vec::new()))?;
                for item in items {
                    list.push(Self::from_document(item, depth + 1)?)?;
                }
                Self::Container(list)
            }
            Document::Object(fields) => {
                let map = Container::new(depth, Content::Map(BTreeMap::new()))?;
                for (name, value) in fields {
                    map.insert(name, Self::from_document(value, depth + 1)?)?;
                }
                Self::Container(map)
            }
        })
    }

    fn to_document(&self) -> Document {
        match self {
            Self::Null => Document::Null,
            Self::Boolean(boolean) => Document::Bool(*boolean),
            Self::Number(number) => Document::Number(number.clone()),
            Self::Text(text) => Document::String((**text).to_owned()),
            Self::Container(container) => match &container.inside.borrow().content {
                Content::List(items) => items.iter().map(Self::to_document).collect(),
                Content::Map(fields) => {
                    let fields = fields.iter();
                    let fields = fields.map(|(name, value)| (name.clone(), value.to_document()));
                    Document::Object(fields.collect())
                }
            },
        }
    }

    fn container(&self) -> Outcome<&Rc<Container>> {
        match self {
            Self::Container(container) => Ok(container),
            _ => error("a JSON object or array expected"),
        }
    }

    fn write(&self, text: &mut Vec<u8>) -> Outcome<()> {
        match self {
            Self::Null => text.extend_from_slice(b"null"),
            Self::Boolean(boolean) => text.extend_from_slice(boolean.to_string().as_bytes()),
            Self::Number(number) => text.extend_from_slice(number.to_string().as_bytes()),
            Self::Text(content) => write_text(content, text)?,
            Self::Container(container) => match &container.inside.borrow().content {
                Content::List(items) => {
                    text.push(b'[');
                    for (place, item) in items.iter().enumerate() {
                        if place > 0 {
                            text.push(b',');
                        }
                        item.write(text)?;
                    }
                    text.push(b']');
                }
                Content::Map(fields) => {
                    text.push(b'{');
                    for (place, (name, value)) in fields.iter().enumerate() {
                        if place > 0 {
                            text.push(b',');
                        }
                        write_text(name, text)?;
                        text.push(b':');
                        value.write(text)?;
                    }
                    text.push(b'}');
                }
            },
        }
        // It would not fit into the VM either.
        if text.len() > MOST_BYTES {
            return error("the text of a JSON value has more than 64 MiB");
        }
        Ok(())
    }

    /// Adds the tokens that [`read_tokens`] takes.
    fn add_tokens(&self, tokens: &mut Vec<Vec<u8>>) {
        let with = |kind: &[u8], rest: &str| [kind, rest.as_bytes()].concat();
        match self {
            Self::Null => tokens.push(b"z".to_vec()),
            Self::Boolean(true) => tokens.push(b"t".to_vec()),
            Self::Boolean(false) => tokens.push(b"f".to_vec()),
            Self::Number(number) => tokens.push(with(b"n", &number.to_string())),
            Self::Text(text) => tokens.push(with(b"s", text)),
            Self::Container(container) => match &container.inside.borrow().content {
                Content::List(items) => {
                    tokens.push(b"[".to_vec());
                    items.iter().for_each(|item| item.add_tokens(tokens));
                    tokens.push(b"]".to_vec());
                }
                Content::Map(fields) => {
                    tokens.push(b"{".to_vec());
                    for (name, value) in fields {
                        tokens.push(with(b"k", name));
                        value.add_tokens(tokens);
                    }
                    tokens.push(b"}".to_vec());
                }
            },
        }
    }
}

fn write_text(content: &str, text: &mut Vec<u8>) -> Outcome<()> {
    serde_json::to_writer(text, content).map_err(|error| TextError(error.to_string()))
}

impl Container {
    fn new(depth: usize, content: Content) -> Outcome<Rc<Self>> {
        if depth > DEEPEST {
            return error(&format!(
                "more than {DEEPEST} JSON objects and arrays in each other"
            ));
        }
        let mut room = Room::default();
        room.take(BYTES_OF_CONTAINER)?;
        let inside = RefCell::new(Inside { room, content });
        Ok(Rc::new(Self { depth, inside }))
    }

    fn push(&self, value: Json) -> Outcome<()> {
        let mut inside = self.inside.borrow_mut();
        let Inside { room, content } = &mut *inside;
        let Content::List(items) = content else {
            return error("a JSON array expected");
        };
        room.take(value.bytes())?;
        items.push(value);
        Ok(())
    }

    /// In place of what is there. `index` starts at 0.
    fn replace(&self, index: usize, value: Json) -> Outcome<()> {
        let mut inside = self.inside.borrow_mut();
        let Inside { room, content } = &mut *inside;
        let Content::List(items) = content else {
            return error("a JSON array expected");
        };
        let Some(item) = items.get_mut(index) else {
            return error("the JSON array has no such place");
        };
        room.take(value.bytes())?;
        room.give_back(item.bytes());
        *item = value;
        Ok(())
    }

    fn insert(&self, name: String, value: Json) -> Outcome<()> {
        let mut inside = self.inside.borrow_mut();
        let Inside { room, content } = &mut *inside;
        let Content::Map(fields) = content else {
            return error("a JSON object expected");
        };
        let bytes_of_name = name.len();
        room.take(bytes_of_name + value.bytes())?;
        if let Some(before) = fields.insert(name, value) {
            room.give_back(bytes_of_name + before.bytes());
        }
        Ok(())
    }
}

/// What a script gets for a value: itself, `nil` for `null`, or a handle.
pub struct Found(Json);

impl Found {
    /// For what the host has for a script, such as the rows of a database.
    pub fn from_document(document: Document) -> Outcome<Self> {
        Json::from_document(document, 1).map(Self)
    }
}

/// Whether to collect garbage before something that cannot be repeated if there is no room for its result. Handles that no script has any more count too.
pub fn is_nearly_full() -> bool {
    TAKEN.get() > MOST_BYTES / 2
}

/// For the host, from what a script has flattened: an async function can take these, but no handle. Keep the room for as long as the document.
pub fn document(tokens: &[&[u8]]) -> Outcome<(Document, Room)> {
    let bytes = tokens.iter().map(|token| BYTES_OF_VALUE + token.len());
    let mut room = Room::default();
    room.take(bytes.sum())?;
    let document = read_all(tokens)?.to_document();
    Ok((document, room))
}

impl Value for Found {
    type During<'call> = Self;

    fn give<'call>(Self(value): Self, state: State<'call>) -> Returned<'call> {
        match value {
            Json::Null => <Option<bool> as Value>::give(None, state),
            Json::Boolean(boolean) => <bool as Value>::give(boolean, state),
            // Any that `serde_json` reads has one, which can have lost digits.
            Json::Number(number) => {
                <f64 as Value>::give(number.as_f64().unwrap_or(f64::NAN), state)
            }
            Json::Text(text) => <luau_vm::Copied as Value>::give(copied(&*text), state),
            container @ Json::Container(_) => {
                <Object<Json> as Value>::give(Object::new(container), state)
            }
        }
    }
}

fn parse(text: &[u8]) -> Outcome<Found> {
    // `serde_json` asks nobody how much it may take, so the most that this can be has to fit before.
    let mut room = Room::default();
    room.take(most_values(text) * BYTES_OF_VALUE + text.len())?;
    let document = serde_json::from_slice(text);
    let document = document.map_err(|error| TextError(error.to_string()))?;
    drop(room);
    Found::from_document(document)
}

/// There is one value at most, and one more behind each of these signs outside of a text.
fn most_values(text: &[u8]) -> usize {
    let mut count = 1;
    let mut is_in_text = false;
    let mut bytes = text.iter();
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => is_in_text = !is_in_text,
            b'\\' if is_in_text => _ = bytes.next(),
            b',' | b'[' | b'{' if !is_in_text => count += 1,
            _ => {}
        }
    }
    count
}

/// Makes a value from what a script has flattened.
fn build(tokens: Vec<&[u8]>) -> Outcome<Object<Json>> {
    read_all(&tokens).map(Object::new)
}

fn read_all(mut tokens: &[&[u8]]) -> Outcome<Json> {
    let value = read_tokens(&mut tokens, 1)?;
    if !tokens.is_empty() {
        return error(BROKEN);
    }
    Ok(value)
}

/// Only a mistake in `json.luau` leads to this.
const BROKEN: &str = "these are no tokens of one JSON value";

/// Takes the tokens of one value. The first byte of each says what it is: `z` for `null`, `t` and `f`, `n` and `s` with a number or text behind it, `[` and `{`
/// with all that is inside behind them, until `]` or `}`. In a map there is a `k` with the name before each value.
fn read_tokens(rest: &mut &[&[u8]], depth: usize) -> Outcome<Json> {
    let Some((token, others)) = rest.split_first() else {
        return error(BROKEN);
    };
    *rest = others;
    let Some((kind, content)) = token.split_first() else {
        return error(BROKEN);
    };
    Ok(match kind {
        b'z' => Json::Null,
        b't' => Json::Boolean(true),
        b'f' => Json::Boolean(false),
        b'n' => {
            let number = serde_json::from_slice(content);
            Json::Number(number.map_err(|error| TextError(error.to_string()))?)
        }
        b's' => Json::Text(utf8(content)?.into()),
        b'[' => {
            let list = Container::new(depth, Content::List(Vec::new()))?;
            while rest.first().is_some_and(|token| *token != b"]") {
                list.push(read_tokens(rest, depth + 1)?)?;
            }
            end(rest)?;
            Json::Container(list)
        }
        b'{' => {
            let map = Container::new(depth, Content::Map(BTreeMap::new()))?;
            while let Some((b'k', name)) = rest.first().and_then(|token| token.split_first()) {
                *rest = &rest[1..];
                map.insert(utf8(name)?.to_owned(), read_tokens(rest, depth + 1)?)?;
            }
            end(rest)?;
            Json::Container(map)
        }
        _ => return error(BROKEN),
    })
}

fn end(rest: &mut &[&[u8]]) -> Outcome<()> {
    let Some((&(b"]" | b"}"), others)) = rest.split_first() else {
        return error(BROKEN);
    };
    *rest = others;
    Ok(())
}

fn utf8(bytes: &[u8]) -> Outcome<&str> {
    str::from_utf8(bytes).map_err(|_| TextError("a text in JSON must be UTF-8".to_owned()))
}

fn is_list(value: &Json) -> bool {
    let Json::Container(container) = value else {
        return false;
    };
    matches!(container.inside.borrow().content, Content::List(_))
}

fn len(value: &Json) -> Outcome<usize> {
    Ok(match &value.container()?.inside.borrow().content {
        Content::List(items) => items.len(),
        Content::Map(fields) => fields.len(),
    })
}

fn get(value: &Json, name: &[u8]) -> Outcome<Found> {
    let inside = value.container()?.inside.borrow();
    let Content::Map(fields) = &inside.content else {
        return error("a JSON object expected");
    };
    let found = str::from_utf8(name).ok().and_then(|name| fields.get(name));
    Ok(Found(found.cloned().unwrap_or(Json::Null)))
}

/// `place` starts at 1, as in Luau.
fn at(value: &Json, place: usize) -> Outcome<Found> {
    let inside = value.container()?.inside.borrow();
    let Content::List(items) = &inside.content else {
        return error("a JSON array expected");
    };
    let found = place.checked_sub(1).and_then(|index| items.get(index));
    Ok(Found(found.cloned().unwrap_or(Json::Null)))
}

fn set(object: &Json, name: &[u8], value: &Json) -> Outcome<()> {
    let object = object.container()?;
    // Before the object is borrowed to be changed: the value can be the object itself.
    let copy = value.copy(object.depth + 1)?;
    object.insert(utf8(name)?.to_owned(), copy)
}

/// At a place that is there, or behind the last one.
fn put(array: &Json, place: usize, value: &Json) -> Outcome<()> {
    let count = len(array)?;
    let array = array.container()?;
    let copy = value.copy(array.depth + 1)?;
    match place.checked_sub(1) {
        Some(index) if index == count => array.push(copy),
        Some(index) => array.replace(index, copy),
        None => error("the JSON array has no such place"),
    }
}

fn text(value: &Json) -> Outcome<Vec<u8>> {
    let mut text = Vec::new();
    value.write(&mut text)?;
    Ok(text)
}

fn flatten(value: &Json) -> Vec<Vec<u8>> {
    let mut tokens = Vec::new();
    value.add_tokens(&mut tokens);
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(source: &str) -> Json {
        parse(source.as_bytes())
            .map_or_else(|TextError(problem)| panic!("{problem}"), |found| found.0)
    }

    fn text_of(value: &Json) -> String {
        String::from_utf8(text(value).unwrap()).unwrap()
    }

    #[test]
    fn a_document_goes_there_and_back() {
        let source = r#"{"a":[1,2.5,-3,9007199254740993],"b":{},"c":[],"d":null,"e":"\"\n\u0000é😀","f":[true,false]}"#;
        let value = parsed(source);
        assert_eq!(text_of(&value), source);
        let tokens = flatten(&value);
        let tokens = tokens.iter().map(Vec::as_slice).collect();
        let Ok(again) = build(tokens) else {
            panic!("the tokens are not taken");
        };
        assert_eq!(text_of(&again.into_inner()), text_of(&value));
    }

    #[test]
    fn the_host_gets_and_gives_documents() {
        let source = r#"{"a":[1,2.5,9007199254740993,"é"],"b":{},"c":[],"d":null,"e":true}"#;
        let tokens = flatten(&parsed(source));
        let tokens: Vec<_> = tokens.iter().map(Vec::as_slice).collect();
        let (copy, room) =
            document(&tokens).unwrap_or_else(|TextError(problem)| panic!("{problem}"));
        assert_eq!(copy, serde_json::from_str::<Document>(source).unwrap());
        assert!(TAKEN.get() > 0);
        drop(room);
        assert_eq!(TAKEN.get(), 0);
        let Ok(found) = Found::from_document(copy) else {
            panic!("the document is not taken");
        };
        assert_eq!(text_of(&found.0), source);
    }

    #[test]
    fn all_room_comes_back() {
        assert_eq!(TAKEN.get(), 0);
        let outer = parsed(r#"{"a":"pears","list":[1,"two",{}]}"#);
        let inner = parsed(r#"{"b":[1,2]}"#);
        for _ in 0..3 {
            set(&outer, b"a", &inner).unwrap();
            set(&outer, b"a", &Json::Null).unwrap();
            // A copy, or it would be in itself.
            set(&outer, b"self", &outer).unwrap();
        }
        let Json::Container(list) = get(&outer, b"list").unwrap().0 else {
            panic!("it is no container");
        };
        let list = Json::Container(list);
        put(&list, 2, &Json::Null).unwrap();
        put(&list, 4, &inner).unwrap();
        for place in [0, 6] {
            assert!(put(&list, place, &inner).is_err(), "{place}");
        }
        // The list is still the one of the document.
        assert!(text_of(&outer).contains(r#""list":[1,null,{},{"b":[1,2]}]"#));
        assert!(TAKEN.get() > 0);
        drop((outer, inner, list));
        assert_eq!(TAKEN.get(), 0);
    }

    #[test]
    fn a_small_text_cannot_become_a_large_document() {
        let many = format!("[{}0]", "0,".repeat(MOST_BYTES / BYTES_OF_VALUE));
        let refused = parse(many.as_bytes()).err().map(|error| error.0);
        assert_eq!(refused.as_deref(), Some(NO_ROOM));
        assert_eq!(TAKEN.get(), 0);
        // These are no values.
        let commas = format!("\"\\\"{}\"", ",[{".repeat(MOST_BYTES / BYTES_OF_VALUE));
        assert!(parse(commas.as_bytes()).is_ok());
    }

    #[test]
    fn nothing_gets_too_deep() {
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        assert!(parse(nested(DEEPEST).as_bytes()).is_ok());
        assert!(parse(nested(DEEPEST + 1).as_bytes()).is_err());
        let built = |depth: usize| build([vec![&b"["[..]; depth], vec![&b"]"[..]; depth]].concat());
        assert!(built(DEEPEST).is_ok());
        assert!(built(DEEPEST + 1).is_err());
        let mut value = parsed("{}");
        let mut depth = 1;
        loop {
            let outer = parsed("{}");
            if set(&outer, b"a", &value).is_err() {
                break;
            }
            value = outer;
            depth += 1;
        }
        assert_eq!(depth, DEEPEST);
        // What is as deep as it can be is also read back.
        let text = text_of(&value);
        assert_eq!(text_of(&parsed(&text)), text);
        drop(value);
        assert_eq!(TAKEN.get(), 0);
    }

    #[test]
    fn broken_tokens_are_an_error() {
        let broken: [&[&[u8]]; 9] = [
            &[],
            &[b""],
            &[b"["],
            &[b"{", b"ka"],
            &[b"{", b"t", b"}"],
            &[b"t", b"t"],
            &[b"nan"],
            &[b"s\xff"],
            &[b"x"],
        ];
        for tokens in broken {
            assert!(build(tokens.to_vec()).is_err(), "{tokens:?}");
        }
        assert_eq!(TAKEN.get(), 0);
    }
}
