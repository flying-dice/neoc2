use std::collections::BTreeMap;

use crate::interface::{self, DEEPEST_DATA, List, NamedData, Payload, kind};

/// What a script can put into a table, and the tables themselves: options that a function takes, or the rows of a database.
/// Also what may be missing, because `Nothing` is `nil` in scripts.
///
/// ```
/// use neoc_module::{Data, Module};
///
/// fn find(options: Data) -> Data {
///     let count = options.get("count").as_number().unwrap_or(1.0);
///     Data::Map([("name".to_owned(), "pears".into()), ("count".to_owned(), count.into())].into())
/// }
///
/// neoc_module::export!(|| Module::new().function("find", find));
/// ```
///
/// Scripts pass it by value. Functions, objects and whole numbers of 64 bits cannot be in it, nor can a table with both items and
/// names. More than 100 tables inside each other are an error in the script. To copy, compare or drop a value takes a stack as deep as its
/// tables are in each other, as for any such type.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Data {
    #[default]
    Nothing,
    Boolean(bool),
    Number(f64),
    Text(String),
    /// A text of a script that is not UTF-8. One that is comes as `Text`, also if it was `Bytes` before.
    Bytes(Vec<u8>),
    /// An empty table of a script is one too.
    List(Vec<Self>),
    Map(BTreeMap<String, Self>),
}

impl Data {
    /// What has this name in a map. `Nothing` if it is not there, or if this is something else, such as an empty table.
    pub fn get(&self, name: &str) -> &Self {
        match self {
            Self::Map(map) => map.get(name).unwrap_or(&Self::Nothing),
            _ => &Self::Nothing,
        }
    }

    /// Empty if this is no list.
    pub fn items(&self) -> &[Self] {
        match self {
            Self::List(items) => items,
            _ => &[],
        }
    }

    pub fn as_boolean(&self) -> Option<bool> {
        match self {
            Self::Boolean(boolean) => Some(*boolean),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Of a `Text` too.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Text(text) => Some(text.as_bytes()),
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// The same as the interface has it. It points into this and into `kept`, which must both stay as they are for as long.
    /// `depth` is how many lists and maps are around it. `None` if there are more than `neoc` takes.
    pub(crate) fn to_interface(
        &self,
        kept: &mut KeptData,
        depth: usize,
    ) -> Option<interface::Data> {
        let (kind, payload) = match self {
            Self::Nothing => (kind::NOTHING, Payload { unsigned: 0 }),
            Self::Boolean(boolean) => {
                let unsigned = (*boolean).into();
                (kind::BOOL, Payload { unsigned })
            }
            Self::Number(number) => (kind::F64, Payload { number: *number }),
            Self::Text(text) => return Some(text_as_data(text)),
            Self::Bytes(bytes) => {
                let text = List::new(bytes);
                (kind::BYTES, Payload { text })
            }
            Self::List(_) | Self::Map(_) if depth == DEEPEST_DATA => return None,
            Self::List(items) => {
                let items = items.iter().map(|item| item.to_interface(kept, depth + 1));
                let items = items.collect::<Option<_>>()?;
                return Some(kept.list(items));
            }
            Self::Map(map) => {
                let named = map.iter().map(|(name, value)| {
                    Some(NamedData {
                        name: List::new(name.as_bytes()),
                        value: value.to_interface(kept, depth + 1)?,
                    })
                });
                let named = named.collect::<Option<_>>()?;
                return Some(kept.map(named));
            }
        };
        Some(interface::Data { kind, payload })
    }

    /// Drops it with a stack of one size, however many tables are in each other.
    pub(crate) fn drop_flat(self) {
        let mut left = vec![self];
        while let Some(data) = left.pop() {
            match data {
                Self::List(items) => left.extend(items),
                Self::Map(map) => left.extend(map.into_values()),
                _ => {}
            }
        }
    }

    /// # Safety
    /// It must come from `neoc` as the interface says, and be there during the call.
    pub(crate) unsafe fn from_interface(data: &interface::Data) -> Self {
        let payload = &data.payload;
        // SAFETY: as above. The kind says which field it is, and a name or a text is UTF-8.
        unsafe {
            let text = |text: &interface::Text| str::from_utf8_unchecked(text.items()).to_owned();
            match data.kind {
                kind::BOOL => Self::Boolean(payload.unsigned != 0),
                kind::F64 => Self::Number(payload.number),
                kind::TEXT => Self::Text(text(&payload.text)),
                kind::BYTES => Self::Bytes(payload.text.items().to_vec()),
                kind::LIST => {
                    let items = payload.list.items().iter();
                    Self::List(items.map(|item| Self::from_interface(item)).collect())
                }
                kind::MAP => {
                    let named = payload.map.items().iter();
                    let named = named
                        .map(|NamedData { name, value }| (text(name), Self::from_interface(value)));
                    Self::Map(named.collect())
                }
                _ => Self::Nothing,
            }
        }
    }
}

pub(crate) fn text_as_data(text: &str) -> interface::Data {
    interface::Data {
        kind: kind::TEXT,
        payload: Payload {
            text: List::new(text.as_bytes()),
        },
    }
}

impl From<bool> for Data {
    fn from(boolean: bool) -> Self {
        Self::Boolean(boolean)
    }
}

impl From<f64> for Data {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<&str> for Data {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Data {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl<T: Into<Self>> From<Option<T>> for Data {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Nothing, Into::into)
    }
}

/// The error for a result that is deeper than [`DEEPEST_DATA`]. `neoc` finds it too, if a module does not look itself.
#[doc(hidden)]
pub fn too_deep() -> String {
    format!("the native module made more than {DEEPEST_DATA} tables in each other")
}

/// What a [`interface::Data`] points to. Both sides build theirs with this. What it returns stays valid until this is dropped,
/// also when it is moved. This has the lists, the maps, and what [`Self::text`] copies. Other texts and names in them stay with their owner, which must
/// be there as long.
#[doc(hidden)]
#[derive(Default)]
pub struct KeptData {
    texts: Vec<Box<[u8]>>,
    lists: Vec<Vec<interface::Data>>,
    maps: Vec<Vec<NamedData>>,
}

impl KeptData {
    /// For the payload of a [`kind::DATA`]. The pointer is valid until this is dropped.
    pub fn pointer_to(&mut self, data: interface::Data) -> *const interface::Data {
        self.lists.push(vec![data]);
        self.lists[self.lists.len() - 1].as_ptr()
    }

    /// How many bytes this has, without what the allocator adds and what is free in the lists for more.
    pub fn size(&self) -> usize {
        let outer = size_of_val(&self.texts[..])
            + size_of_val(&self.lists[..])
            + size_of_val(&self.maps[..]);
        let texts = self.texts.iter().map(|text| text.len());
        let lists = self.lists.iter().map(|list| size_of_val(&list[..]));
        let maps = self.maps.iter().map(|map| size_of_val(&map[..]));
        outer + texts.chain(lists).chain(maps).sum::<usize>()
    }

    /// A copy, for a text that may not stay as long as this.
    pub fn text(&mut self, text: &[u8]) -> interface::Text {
        self.texts.push(text.into());
        List::new(&self.texts[self.texts.len() - 1])
    }

    pub fn list(&mut self, items: Vec<interface::Data>) -> interface::Data {
        let list = List::new(&items);
        self.lists.push(items);
        interface::Data {
            kind: kind::LIST,
            payload: Payload { list },
        }
    }

    pub fn map(&mut self, named: Vec<NamedData>) -> interface::Data {
        let map = List::new(&named);
        self.maps.push(named);
        interface::Data {
            kind: kind::MAP,
            payload: Payload { map },
        }
    }
}
