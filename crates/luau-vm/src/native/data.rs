//! Plain data on its way between a script and a native module: [`interface::Data`].

use std::{
    collections::HashMap,
    ffi::{CStr, c_int, c_void},
    mem,
};

use luau_sys::*;
use neoc_module::{
    KeptData,
    interface::{self, DEEPEST_DATA, NamedData, Payload, Text, kind},
    too_deep,
};

use crate::state::{self, State, bytes_at, push_text, raise};

/// A few tables that are in each other often can stand for more values than any memory has. Fewer in the tests, which Valgrind
/// makes slow.
const MOST_VALUES: usize = if cfg!(test) { 1 << 12 } else { 1 << 22 };

/// In bytes, of all texts and names in one value. Each is copied as often as it is there, so one long text in a large table could stand
/// for more than any memory has.
const MOST_TEXT: usize = if cfg!(test) { 1 << 20 } else { 1 << 28 };

/// Each table that is being read or made has up to this many values on the stack.
const STACK_FOR_TABLE: c_int = 3;

/// Raises an error in the script if there is something in the argument that is no data. Metatables do not count.
///
/// The data is a copy, also of the texts. Luau would not keep those that are in a table with weak values.
pub fn read(state: &State<'_>, argument: c_int, kept: &mut KeptData) -> Payload {
    let l = state.as_raw();
    let mut reader = Reader {
        l,
        kept,
        values: 0,
        text_bytes: 0,
        deepest: 0,
        tables: HashMap::new(),
    };
    // SAFETY: the call is running, and the argument stays where it is, or there is none.
    let data = unsafe {
        reserve_stack(l);
        reader.read(argument, 0)
    };
    match data {
        Ok(data) => Payload {
            data: kept.pointer_to(data),
        },
        Err(problem) => state.refuse(argument, &format!("plain data expected, without {problem}")),
    }
}

/// # Safety
/// What the data points to must stay there during the call.
pub unsafe fn give<'call>(state: State<'call>, data: &interface::Data) -> state::Returned<'call> {
    // SAFETY: the call is running, and as above. `push` leaves one value.
    unsafe {
        state.return_pushed(|l| {
            reserve_stack(l);
            push(l, data, 0);
            1
        })
    }
}

/// Sets these fields in the table on top of the stack.
///
/// # Safety
/// `l` must be running a call. What the data points to must stay there during that.
pub unsafe fn add_fields(l: *mut lua_State, fields: &[NamedData]) {
    // SAFETY: as above.
    unsafe {
        reserve_stack(l);
        set_fields(l, fields, 0);
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn reserve_stack(l: *mut lua_State) {
    const TABLES: c_int = DEEPEST_DATA as c_int + 1;
    // SAFETY: as above.
    unsafe { luaL_checkstack(l, TABLES * STACK_FOR_TABLE, c"plain data".as_ptr()) }
}

struct Reader<'a> {
    l: *mut lua_State,
    kept: &'a mut KeptData,
    /// How many there are up to now.
    values: usize,
    /// How many bytes the texts have up to now.
    text_bytes: usize,
    /// How many tables were around the innermost one up to now, with itself.
    deepest: usize,
    /// Each table by its address, and `None` while it is being read. One that is there again is not read again: a large one without
    /// values would take long, and count for nothing.
    tables: HashMap<*const c_void, Option<ReadTable>>,
}

#[derive(Clone, Copy)]
struct ReadTable {
    data: interface::Data,
    /// How many tables are in each other inside of it.
    height: usize,
    /// With all that is in it, as in [`Reader`].
    values: usize,
    text_bytes: usize,
}

impl Reader<'_> {
    fn copy(&mut self, text: &[u8]) -> Result<Text, String> {
        self.add_to_totals(0, text.len())?;
        Ok(self.kept.text(text))
    }

    /// The module copies a value as often as it is there, so each time counts.
    fn add_to_totals(&mut self, values: usize, text_bytes: usize) -> Result<(), String> {
        self.values += values;
        self.text_bytes += text_bytes;
        if self.values > MOST_VALUES {
            return Err(format!("more than {MOST_VALUES} values"));
        }
        if self.text_bytes > MOST_TEXT {
            return Err(format!("more than {MOST_TEXT} bytes of text"));
        }
        Ok(())
    }

    /// Returns what the script must leave out if it is no data.
    ///
    /// # Safety
    /// `l` must be running a call, with room for the tables that can still come. `index` must count from the start of the
    /// stack.
    unsafe fn read(&mut self, index: c_int, depth: usize) -> Result<interface::Data, String> {
        self.add_to_totals(1, 0)?;
        let l = self.l;
        // SAFETY: as above.
        unsafe {
            let (kind, payload) = match lua_type(l, index) {
                LUA_TNONE | LUA_TNIL => (kind::NOTHING, Payload { unsigned: 0 }),
                LUA_TBOOLEAN => {
                    let unsigned = u64::from(lua_toboolean(l, index) != 0);
                    (kind::BOOL, Payload { unsigned })
                }
                LUA_TNUMBER => {
                    let number = number_at(l, index);
                    (kind::F64, Payload { number })
                }
                LUA_TSTRING => {
                    let bytes = bytes_at(l, index);
                    let is_text = str::from_utf8(bytes).is_ok();
                    let kind = if is_text { kind::TEXT } else { kind::BYTES };
                    let text = self.copy(bytes)?;
                    (kind, Payload { text })
                }
                LUA_TTABLE => return self.read_table_once(index, depth + 1),
                _ => {
                    let name = CStr::from_ptr(luaL_typename(l, index)).to_string_lossy();
                    return Err(format!("a value of the type {name}"));
                }
            };
            Ok(interface::Data { kind, payload })
        }
    }

    /// # Safety
    /// As for [`Self::read`], and there must be a table.
    unsafe fn read_table_once(
        &mut self,
        table: c_int,
        depth: usize,
    ) -> Result<interface::Data, String> {
        // SAFETY: as above. Luau frees nothing while this reads, so no other table gets the same address.
        let address = unsafe { lua_topointer(self.l, table) };
        let known = self.tables.get(&address).copied();
        let height = match known {
            Some(Some(read)) => read.height,
            // It is inside of itself, so there is no end to it.
            Some(None) => DEEPEST_DATA,
            None => 0,
        };
        if depth + height > DEEPEST_DATA {
            return Err(format!("more than {DEEPEST_DATA} tables in each other"));
        }
        if let Some(Some(read)) = known {
            self.deepest = self.deepest.max(depth + height);
            self.add_to_totals(read.values, read.text_bytes)?;
            return Ok(read.data);
        }
        self.tables.insert(address, None);
        let (values, text_bytes) = (self.values, self.text_bytes);
        let deepest = mem::replace(&mut self.deepest, depth);
        // SAFETY: as above.
        let data = unsafe { self.read_table(table, depth) }?;
        let read = ReadTable {
            data,
            height: self.deepest - depth,
            values: self.values - values,
            text_bytes: self.text_bytes - text_bytes,
        };
        self.deepest = self.deepest.max(deepest);
        self.tables.insert(address, Some(read));
        Ok(data)
    }

    /// # Safety
    /// As for [`Self::read`], and there must be a table.
    unsafe fn read_table(&mut self, table: c_int, depth: usize) -> Result<interface::Data, String> {
        let l = self.l;
        let mut items = Vec::new();
        let mut named = Vec::new();
        // SAFETY: as above. Each round takes the last key and leaves the next one with its value, or neither at the end. Nothing
        // changes the table meanwhile, and what is on the stack stays.
        unsafe {
            lua_pushnil(l);
            while lua_next(l, table) != 0 {
                let value = lua_gettop(l);
                let key = value - 1;
                match lua_type(l, key) {
                    LUA_TNUMBER => {
                        let place = number_at(l, key);
                        items.push((place, self.read(value, depth)?));
                    }
                    LUA_TSTRING => {
                        let name = bytes_at(l, key);
                        if str::from_utf8(name).is_err() {
                            return Err("a name that is not UTF-8".to_owned());
                        }
                        let name = self.copy(name)?;
                        let value = self.read(value, depth)?;
                        named.push(NamedData { name, value });
                    }
                    _ => return Err("a key that is neither a number nor a text".to_owned()),
                }
                lua_settop(l, key);
            }
        }
        if named.is_empty() {
            return Ok(self.kept.list(in_order(items)?));
        }
        if !items.is_empty() {
            return Err("a table that has both items and names".to_owned());
        }
        Ok(self.kept.map(named))
    }
}

/// Luau passes the items of a table in any order.
fn in_order(mut items: Vec<(f64, interface::Data)>) -> Result<Vec<interface::Data>, String> {
    items.sort_by(|(place, _), (other, _)| place.total_cmp(other));
    let mut places = items.iter().map(|(place, _)| *place).zip(1..);
    if places.any(|(place, expected)| place != f64::from(expected)) {
        return Err("a list that has gaps, or does not start at 1".to_owned());
    }
    Ok(items.into_iter().map(|(_, item)| item).collect())
}

/// # Safety
/// There must be a number at this index of `l`.
unsafe fn number_at(l: *mut lua_State, index: c_int) -> f64 {
    // SAFETY: as above.
    unsafe { lua_tonumberx(l, index, std::ptr::null_mut()) }
}

/// Leaves the value on top of the stack. Raises an error if the module has made something that this program does not know.
///
/// # Safety
/// `l` must be running a call, with room for the tables that can still come. What the data points to must stay there during
/// this.
unsafe fn push(l: *mut lua_State, data: &interface::Data, depth: usize) {
    let payload = &data.payload;
    // SAFETY: as above. The kind says which field it is.
    unsafe {
        match data.kind {
            kind::NOTHING => lua_pushnil(l),
            kind::BOOL => lua_pushboolean(l, (payload.unsigned != 0).into()),
            kind::F64 => lua_pushnumber(l, payload.number),
            kind::TEXT | kind::BYTES => push_text(l, payload.text.items()),
            kind::LIST | kind::MAP if depth == DEEPEST_DATA => raise(l, &too_deep()),
            kind::LIST => {
                let items = payload.list.items();
                lua_createtable(l, table_size_or_raise(l, items), 0);
                for (place, item) in (1..).zip(items) {
                    push(l, item, depth + 1);
                    lua_rawseti(l, -2, place);
                }
            }
            kind::MAP => {
                let named = payload.map.items();
                lua_createtable(l, 0, table_size_or_raise(l, named));
                set_fields(l, named, depth + 1);
            }
            _ => raise(l, "the native module needs a newer version of neoc"),
        }
    }
}

/// # Safety
/// As for [`push`], with a table on top of the stack.
unsafe fn set_fields(l: *mut lua_State, fields: &[NamedData], depth: usize) {
    for field in fields {
        // SAFETY: as above.
        unsafe {
            push_text(l, field.name.items());
            push(l, &field.value, depth);
            lua_rawset(l, -3);
        }
    }
}

/// # Safety
/// `l` must be running a call, with room for two values.
unsafe fn table_size_or_raise<T>(l: *mut lua_State, values: &[T]) -> c_int {
    let size = values.len().try_into();
    // SAFETY: as above.
    size.unwrap_or_else(|_| unsafe { raise(l, "the native module made too large a table") })
}
