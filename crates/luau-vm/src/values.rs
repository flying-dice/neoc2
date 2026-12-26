//! Values on their way from one VM to another, which can be on another thread: Rust memory that belongs to neither.

use std::{
    collections::HashMap,
    ffi::{c_int, c_void},
    ptr, slice,
    sync::Arc,
};

use luau_sys::*;

use crate::state::bytes_at;

/// What Lute copies too: nothing else, no metatables, and not whether a table is frozen.
pub(crate) struct Values {
    items: Vec<Item>,
    count: c_int,
}

/// How many bytes one copy may take. A few tables that are in each other many times could need more than there is, and Rust ends the process then.
/// Luau's largest text and buffer have this size too. It is small in tests, because another test measures the memory of the whole
/// process at the same time.
const LARGEST_COPY: usize = if cfg!(test) { 4 << 20 } else { 1 << 30 };

enum Item {
    Nil,
    Boolean(bool),
    Number(f64),
    Vector([f32; 3]),
    /// The same for each time that it occurs, as in Luau.
    Text(Arc<[u8]>),
    Buffer(Vec<u8>),
    /// Its fields follow, each with the value first and then the key, until [`Item::EndOfTable`].
    Table,
    EndOfTable,
}

/// A value has another type, a table contains itself, the copy is too large, or there is no room on the stack, such as for tables in tables that are about 4,000
/// deep.
pub(crate) struct CannotCopy;

impl CannotCopy {
    /// Lute's words.
    pub const TEXT: &str = "Failed to copy arguments between VMs";
}

/// What [`Values::read`] still has to do with the value on top of the stack.
enum Step {
    Read,
    /// It is a table, with all fields read that are before this.
    ReadFieldsFrom(c_int),
}

struct Reader {
    l: *mut lua_State,
    items: Vec<Item>,
    /// By where Luau has them. They stay there, because the arguments keep them.
    texts: HashMap<*const u8, Arc<[u8]>>,
    /// How much of [`LARGEST_COPY`] is left.
    room: usize,
}

impl Reader {
    /// Leaves values on the stack if it fails.
    ///
    /// # Safety
    /// The call must be running, with a value at this index.
    unsafe fn read(&mut self, index: c_int) -> Result<(), CannotCopy> {
        let l = self.l;
        let mut steps = vec![Step::Read];
        // The tables around the value on top. Only one that contains itself is in them twice.
        let mut open_tables = Vec::new();
        // SAFETY: as above. Before anything is pushed, there is room for it.
        unsafe {
            make_room(l)?;
            lua_pushvalue(l, index);
            while let Some(step) = steps.pop() {
                match step {
                    Step::Read => {
                        let item = self.item_at_top()?;
                        if let Item::Table = item {
                            make_room(l)?;
                            let address = lua_topointer(l, -1);
                            if open_tables.contains(&address) {
                                return Err(CannotCopy);
                            }
                            open_tables.push(address);
                            steps.push(Step::ReadFieldsFrom(0));
                        } else {
                            lua_settop(l, -2);
                        }
                        self.add(item)?;
                    }
                    Step::ReadFieldsFrom(place) => {
                        // Pushes the key and the value.
                        let next = lua_rawiter(l, -1, place);
                        if next < 0 {
                            self.add(Item::EndOfTable)?;
                            open_tables.pop();
                            lua_settop(l, -2);
                        } else {
                            steps.extend([Step::ReadFieldsFrom(next), Step::Read, Step::Read]);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn add(&mut self, item: Item) -> Result<(), CannotCopy> {
        self.take_room(size_of::<Item>())?;
        self.items.push(item);
        Ok(())
    }

    fn take_room(&mut self, size: usize) -> Result<(), CannotCopy> {
        self.room = self.room.checked_sub(size).ok_or(CannotCopy)?;
        Ok(())
    }

    /// # Safety
    /// The call must be running, with something on its stack.
    unsafe fn item_at_top(&mut self) -> Result<Item, CannotCopy> {
        let l = self.l;
        // SAFETY: as above, and each value is read as what it is.
        unsafe {
            Ok(match lua_type(l, -1) {
                LUA_TNIL => Item::Nil,
                LUA_TBOOLEAN => Item::Boolean(lua_toboolean(l, -1) != 0),
                LUA_TNUMBER => Item::Number(luaL_checknumber(l, -1)),
                LUA_TVECTOR => Item::Vector(*lua_tovector(l, -1).cast()),
                LUA_TSTRING => {
                    let text = bytes_at(l, -1);
                    if let Some(copy) = self.texts.get(&text.as_ptr()) {
                        return Ok(Item::Text(copy.clone()));
                    }
                    self.take_room(text.len())?;
                    let copy: Arc<[u8]> = text.into();
                    self.texts.insert(text.as_ptr(), copy.clone());
                    Item::Text(copy)
                }
                LUA_TBUFFER => {
                    let mut size = 0;
                    let bytes: *mut c_void = lua_tobuffer(l, -1, &mut size);
                    self.take_room(size)?;
                    Item::Buffer(slice::from_raw_parts(bytes.cast(), size).to_vec())
                }
                LUA_TTABLE => Item::Table,
                _ => return Err(CannotCopy),
            })
        }
    }
}

impl Values {
    /// Copies what is on the stack from the index `first` on. Leaves more there if it fails.
    ///
    /// # Safety
    /// `l` must be running a call, and `first` must be positive and at most one behind the last value.
    pub unsafe fn read(l: *mut lua_State, first: c_int) -> Result<Self, CannotCopy> {
        // SAFETY: as above.
        let last = unsafe { lua_gettop(l) };
        let mut reader = Reader {
            l,
            items: Vec::new(),
            texts: HashMap::new(),
            room: LARGEST_COPY,
        };
        for index in first..=last {
            // SAFETY: there is a value at this index.
            unsafe { reader.read(index) }?;
        }
        Ok(Self {
            items: reader.items,
            count: last + 1 - first,
        })
    }

    /// Pushes the copies, and returns how many there are.
    ///
    /// # Safety
    /// `l` must be running a call.
    pub unsafe fn push(&self, l: *mut lua_State) -> Result<c_int, CannotCopy> {
        // For each table that is not complete, whether the value of a field is on top of it, and only the key is missing.
        let mut open_tables = Vec::new();
        for item in &self.items {
            // SAFETY: as above. There is room for a few values. `read` puts two items into a table for each field.
            unsafe {
                make_room(l)?;
                match item {
                    Item::Nil => lua_pushnil(l),
                    Item::Boolean(boolean) => lua_pushboolean(l, (*boolean).into()),
                    Item::Number(number) => lua_pushnumber(l, *number),
                    Item::Vector([x, y, z]) => lua_pushvector(l, *x, *y, *z),
                    Item::Text(text) => lua_pushlstring(l, text.as_ptr().cast(), text.len()),
                    Item::Buffer(bytes) => {
                        let copy = lua_newbuffer(l, bytes.len()).cast();
                        ptr::copy_nonoverlapping(bytes.as_ptr(), copy, bytes.len());
                    }
                    Item::Table => {
                        lua_createtable(l, 0, 0);
                        open_tables.push(false);
                        continue;
                    }
                    Item::EndOfTable => {
                        open_tables.pop();
                    }
                }
                if let Some(has_value) = open_tables.last_mut() {
                    if *has_value {
                        lua_insert(l, -2);
                        lua_rawset(l, -3);
                    }
                    *has_value = !*has_value;
                }
            }
        }
        Ok(self.count)
    }
}

/// For a table, a key and a value. A script can have filled the stack.
///
/// # Safety
/// `l` must be running a call.
unsafe fn make_room(l: *mut lua_State) -> Result<(), CannotCopy> {
    // SAFETY: as above.
    match unsafe { lua_checkstack(l, 3) } {
        0 => Err(CannotCopy),
        _ => Ok(()),
    }
}
