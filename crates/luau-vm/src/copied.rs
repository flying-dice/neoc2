//! Values on their way from one VM to another, which share no memory.

use std::{
    collections::{HashMap, hash_map::Entry},
    ffi::{CStr, c_int, c_void},
};

use luau_sys::*;

use crate::{
    integer::{Integer, Kind, add_types},
    state::{bytes_at, integer_at, push_integer},
};

/// A copy of some values. A table that is in there twice is one table again, also if it is inside itself.
#[derive(Default)]
pub(crate) struct Copied {
    pub values: Vec<Value>,
    tables: Vec<Vec<(Value, Value)>>,
}

pub(crate) enum Value {
    Nil,
    Boolean(bool),
    Number(f64),
    Integer(Integer),
    Text(Box<[u8]>),
    /// The place in the tables.
    Table(usize),
}

impl Copied {
    /// Copies the values on the stack from `first` on. The error says which type cannot leave its VM, such as a function.
    ///
    /// Like Lute, it leaves out metatables, and does not copy whether a table is frozen.
    ///
    /// # Safety
    /// `l` must be running a call.
    pub unsafe fn read(l: *mut lua_State, first: c_int) -> Result<Self, String> {
        // SAFETY: as above. Each index is of something pushed here, or of one of the values.
        unsafe {
            luaL_checkstack(l, 5, c"values".as_ptr());
            let last = lua_gettop(l);
            // Luau's list of the tables, by the same numbers, but from 1.
            lua_createtable(l, 0, 0);
            let mut reader = Reader {
                l,
                list: last + 1,
                found: HashMap::new(),
            };
            let mut copied = Self::default();
            for index in first..=last {
                copied.values.push(reader.value(index)?);
            }
            // Each table can add others to the list.
            while copied.tables.len() < reader.found.len() {
                let mut fields = Vec::new();
                lua_rawgeti(l, reader.list, to_c_int(copied.tables.len() + 1));
                let mut place = 0;
                loop {
                    place = lua_rawiter(l, -1, place);
                    if place < 0 {
                        break;
                    }
                    let top = lua_gettop(l);
                    fields.push((reader.value(top - 1)?, reader.value(top)?));
                    lua_settop(l, top - 2);
                }
                lua_settop(l, reader.list);
                copied.tables.push(fields);
            }
            lua_settop(l, last);
            Ok(copied)
        }
    }

    /// Pushes the values, and returns how many there are.
    ///
    /// # Safety
    /// `l` must be running a call.
    pub unsafe fn push(&self, l: *mut lua_State) -> c_int {
        let values = to_c_int(self.values.len());
        // SAFETY: as above. Each index is of something pushed here.
        unsafe {
            luaL_checkstack(l, values.saturating_add(LUA_MINSTACK), c"values".as_ptr());
            lua_createtable(l, to_c_int(self.tables.len()), 0);
            let list = lua_gettop(l);
            for (place, fields) in self.tables.iter().enumerate() {
                // Luau gives those in the order of a list first.
                let items = (1..)
                    .zip(fields)
                    .take_while(
                        |(i, (key, _))| matches!(key, Value::Number(n) if *n == f64::from(*i)),
                    )
                    .count();
                lua_createtable(l, to_c_int(items), to_c_int(fields.len() - items));
                lua_rawseti(l, list, to_c_int(place + 1));
            }
            for (place, fields) in self.tables.iter().enumerate() {
                lua_rawgeti(l, list, to_c_int(place + 1));
                for (key, value) in fields {
                    key.push(l, list);
                    value.push(l, list);
                    lua_rawset(l, -3);
                }
                lua_settop(l, list);
            }
            for value in &self.values {
                value.push(l, list);
            }
            lua_remove(l, list);
        }
        values
    }
}

/// Luau has no more of anything than this.
fn to_c_int(number: usize) -> c_int {
    number.try_into().unwrap_or(c_int::MAX)
}

struct Reader {
    l: *mut lua_State,
    list: c_int,
    found: HashMap<*const c_void, usize>,
}

impl Reader {
    /// # Safety
    /// The call must be running, with a value at this index, the list where this says, and room for one more value.
    unsafe fn value(&mut self, index: c_int) -> Result<Value, String> {
        let l = self.l;
        // SAFETY: as above.
        unsafe {
            Ok(match lua_type(l, index) {
                LUA_TNIL => Value::Nil,
                LUA_TBOOLEAN => Value::Boolean(lua_toboolean(l, index) != 0),
                LUA_TNUMBER => Value::Number(luaL_checknumber(l, index)),
                LUA_TSTRING => Value::Text(bytes_at(l, index).into()),
                LUA_TTABLE => {
                    let next = self.found.len();
                    Value::Table(match self.found.entry(lua_topointer(l, index)) {
                        Entry::Occupied(known) => *known.get(),
                        Entry::Vacant(new) => {
                            lua_pushvalue(l, index);
                            lua_rawseti(l, self.list, to_c_int(next + 1));
                            *new.insert(next)
                        }
                    })
                }
                _ => {
                    let integer = Kind::ALL
                        .into_iter()
                        .find_map(|kind| integer_at(l, kind, index));
                    let Some(integer) = integer else {
                        let name = CStr::from_ptr(luaL_typename(l, index)).to_string_lossy();
                        return Err(format!(
                            "a worker shares no memory, so a {name} cannot go to or from it"
                        ));
                    };
                    Value::Integer(integer)
                }
            })
        }
    }
}

impl Value {
    /// # Safety
    /// `l` must be running a call with room for a few values, and with the list of the tables at this index.
    unsafe fn push(&self, l: *mut lua_State, list: c_int) {
        // SAFETY: as above.
        unsafe {
            match self {
                Self::Nil => lua_pushnil(l),
                Self::Boolean(boolean) => lua_pushboolean(l, (*boolean).into()),
                Self::Number(number) => lua_pushnumber(l, *number),
                Self::Integer(integer) => {
                    add_types(l);
                    push_integer(l, *integer);
                }
                Self::Text(text) => lua_pushlstring(l, text.as_ptr().cast(), text.len()),
                Self::Table(place) => {
                    lua_rawgeti(l, list, to_c_int(place + 1));
                }
            }
        }
    }
}
