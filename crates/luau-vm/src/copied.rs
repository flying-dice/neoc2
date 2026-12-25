//! Values on their way between a script and its worker, whose VMs share no memory.

use std::{
    collections::HashMap,
    ffi::{CStr, c_int, c_void},
    fmt,
    ops::RangeInclusive,
    sync::Arc,
};

use luau_sys::*;

use crate::{
    budget::{Budget, Full, Room},
    integer::{Integer, add_types},
    state::{any_integer_at, bytes_at, push_integer},
};

/// A copy of some values. A table or text that is in there twice is one again, also if a table is inside itself.
pub(crate) struct Copied {
    values: Vec<Value>,
    shared: Vec<Shared>,
    /// What the copy has of the budget, for as long as it is there.
    room: Room,
}

/// An error on its way to another VM. Like [`Copied`], it has room in the budget for all that can be of any size.
pub(crate) enum Failure {
    /// Anything but a table, which shows as what it is.
    Value(Copied),
    Shown {
        /// Nothing if the error cannot be copied.
        table: Option<Box<Copied>>,
        /// How it shows, which a script can decide.
        text: Copied,
    },
    /// Needs no room, so that it can always be told.
    Full(Full),
    /// For a text that is a part of the program, and so needs no room either. All others are made with [`Failure::of_text`].
    Fixed(&'static str),
    /// More arguments or results, as this says, than [`MAX_VALUES`].
    TooMany(&'static str),
}

/// More would not fit on the stack of Luau's C functions, together with what the worker puts there.
pub(crate) const MAX_VALUES: c_int = 7000;

/// As the error of a script, or of the host.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Value(copy) | Self::Shown { text: copy, .. } => match copy.text() {
                Some(text) => f.write_str(&String::from_utf8_lossy(text)),
                None => f.write_str("an error that is not a text"),
            },
            Self::Full(full) => full.fmt(f),
            Self::Fixed(text) => f.write_str(text),
            Self::TooMany(what) => write!(f, "a worker has room for {MAX_VALUES} {what}"),
        }
    }
}

impl From<Full> for Failure {
    fn from(full: Full) -> Self {
        Self::Full(full)
    }
}

impl Failure {
    pub fn of_text(text: &str, budget: &Arc<Budget>) -> Self {
        Copied::of_text(text.as_bytes(), budget).map_or_else(Self::Full, Self::Value)
    }
}

enum Value {
    Nil,
    Boolean(bool),
    Number(f64),
    Integer(Integer),
    /// The place in what is shared.
    SharedAt(usize),
}

/// What Luau has once, however often it is used.
enum Shared {
    Text(Box<[u8]>),
    Table(Vec<(Value, Value)>),
}

impl Shared {
    fn copy_text(text: &[u8], room: &mut Room) -> Result<Self, Full> {
        room.grow(text.len())?;
        Ok(Self::Text(text.into()))
    }
}

/// How many fields at the start have the keys 1, 2, 3 and so on. Luau gives the items of a list first, in their order.
fn count_list_prefix(fields: &[(Value, Value)]) -> usize {
    (1..)
        .zip(fields)
        .take_while(|(i, (key, _))| matches!(key, Value::Number(n) if *n == f64::from(*i)))
        .count()
}

impl Copied {
    /// Copies the values on the stack from the index `first` on, which counts from 1. That is nothing if `first` is behind the last. Some types cannot leave their VM, such as a function.
    /// It fails too when the budget has no room for all of it, before it allocates that.
    ///
    /// Like Lute, it leaves out metatables, and does not copy whether a table is frozen.
    ///
    /// # Safety
    /// `l` must be running a call, and `first` must be positive.
    pub unsafe fn read(
        l: *mut lua_State,
        first: c_int,
        budget: &Arc<Budget>,
    ) -> Result<Self, Failure> {
        // SAFETY: as above.
        unsafe {
            // The list, and in it a table, its key, its value, and the table that `add_shared` pushes again.
            luaL_checkstack(l, 5, c"values".as_ptr());
            let last = lua_gettop(l);
            // Luau's list of what is shared, in the same order.
            lua_createtable(l, 0, 0);
            let reader = Reader {
                l,
                list: last + 1,
                place_by_address: HashMap::new(),
                address_map_room: budget.room(),
                budget: budget.clone(),
            };
            let copied = reader.read(first..=last);
            lua_settop(l, last);
            copied
        }
    }

    /// A text of Rust, as a script could have given it.
    pub fn of_text(text: &[u8], budget: &Arc<Budget>) -> Result<Self, Full> {
        let mut room = budget.room();
        let (mut values, mut shared) = (Vec::new(), Vec::new());
        let text = Shared::copy_text(text, &mut room)?;
        room.push(&mut shared, text)?;
        room.push(&mut values, Value::SharedAt(0))?;
        Ok(Self {
            values,
            shared,
            room,
        })
    }

    /// What it is, if it is just a text.
    pub fn text(&self) -> Option<&[u8]> {
        match (&self.values[..], &self.shared[..]) {
            ([Value::SharedAt(0)], [Shared::Text(text)]) => Some(text),
            _ => None,
        }
    }

    pub fn count(&self) -> c_int {
        saturating_c_int(self.values.len())
    }

    /// Pushes the values, and returns how many there are.
    ///
    /// # Safety
    /// `l` must be running a call.
    pub unsafe fn push(&self, l: *mut lua_State) -> c_int {
        let count = self.count();
        // SAFETY: as above. Each index is of something pushed here.
        unsafe {
            luaL_checkstack(l, count.saturating_add(LUA_MINSTACK), c"values".as_ptr());
            lua_createtable(l, saturating_c_int(self.shared.len()), 0);
            let list = lua_gettop(l);
            // All of them first, and what is in the tables after that, because it can be any of them, also the same table.
            for (place, shared) in self.shared.iter().enumerate() {
                match shared {
                    Shared::Text(text) => lua_pushlstring(l, text.as_ptr().cast(), text.len()),
                    Shared::Table(fields) => {
                        let items = count_list_prefix(fields);
                        lua_createtable(
                            l,
                            saturating_c_int(items),
                            saturating_c_int(fields.len() - items),
                        );
                    }
                }
                lua_rawseti(l, list, list_index(place));
            }
            for (place, shared) in self.shared.iter().enumerate() {
                let Shared::Table(fields) = shared else {
                    continue;
                };
                lua_rawgeti(l, list, list_index(place));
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
        count
    }

    /// As [`push`](Self::push), for a copy of just one value.
    ///
    /// # Safety
    /// As there.
    pub unsafe fn push_one(&self, l: *mut lua_State) {
        assert_eq!(self.count(), 1);
        // SAFETY: as above.
        unsafe { self.push(l) };
    }
}

/// Luau has no more of anything than this, so what is cut off here fails later, when Luau is asked for so much.
fn saturating_c_int(number: usize) -> c_int {
    number.try_into().unwrap_or(c_int::MAX)
}

/// Where the list in Luau has what is at this place in [`Copied::shared`]. Luau counts from 1.
fn list_index(place: usize) -> c_int {
    saturating_c_int(place + 1)
}

struct Reader {
    l: *mut lua_State,
    list: c_int,
    /// Where each text and table is in the list, and will be in [`Copied::shared`], which is filled after it.
    place_by_address: HashMap<*const c_void, usize>,
    /// What that has of the budget, only until the values are read.
    address_map_room: Room,
    budget: Arc<Budget>,
}

impl Reader {
    /// Leaves values on the stack if it fails.
    ///
    /// # Safety
    /// The call must be running, with values at these indices, the list on top, and room for a few more.
    unsafe fn read(mut self, indices: RangeInclusive<c_int>) -> Result<Copied, Failure> {
        let l = self.l;
        let mut copied = Copied {
            values: Vec::new(),
            shared: Vec::new(),
            room: self.budget.room(),
        };
        // SAFETY: as above. Each index is of something pushed here, or of one of the values.
        unsafe {
            for index in indices {
                let value = self.value(index)?;
                copied.room.push(&mut copied.values, value)?;
            }
            // Each table can add others to the list.
            while copied.shared.len() < self.place_by_address.len() {
                let is_text =
                    lua_rawgeti(l, self.list, list_index(copied.shared.len())) == LUA_TSTRING;
                let shared = if is_text {
                    Shared::copy_text(bytes_at(l, -1), &mut copied.room)?
                } else {
                    Shared::Table(self.fields(&mut copied.room)?)
                };
                copied.room.push(&mut copied.shared, shared)?;
                lua_settop(l, self.list);
            }
        }
        Ok(copied)
    }

    /// # Safety
    /// As for [`read`](Self::read), but with a table on top.
    unsafe fn fields(&mut self, room: &mut Room) -> Result<Vec<(Value, Value)>, Failure> {
        let l = self.l;
        let mut fields = Vec::new();
        let mut cursor = 0;
        // SAFETY: as above.
        unsafe {
            loop {
                cursor = lua_rawiter(l, -1, cursor);
                if cursor < 0 {
                    return Ok(fields);
                }
                let top = lua_gettop(l);
                let field = (self.value(top - 1)?, self.value(top)?);
                room.push(&mut fields, field)?;
                lua_settop(l, top - 2);
            }
        }
    }

    /// # Safety
    /// The call must be running, with a value at this index, the list where this says, and room for one more value.
    unsafe fn value(&mut self, index: c_int) -> Result<Value, Failure> {
        let l = self.l;
        // SAFETY: as above.
        unsafe {
            Ok(match lua_type(l, index) {
                LUA_TNIL => Value::Nil,
                LUA_TBOOLEAN => Value::Boolean(lua_toboolean(l, index) != 0),
                LUA_TNUMBER => Value::Number(luaL_checknumber(l, index)),
                LUA_TSTRING => self.add_shared(bytes_at(l, index).as_ptr().cast(), index)?,
                LUA_TTABLE => self.add_shared(lua_topointer(l, index), index)?,
                _ => {
                    let Some(integer) = any_integer_at(l, index) else {
                        // Lute's words, and what it is.
                        let name = CStr::from_ptr(luaL_typename(l, index)).to_string_lossy();
                        let problem = format!("Failed to copy arguments between VMs: a {name}");
                        return Err(Failure::of_text(&problem, &self.budget));
                    };
                    Value::Integer(integer)
                }
            })
        }
    }

    /// Returns the place of this value in the list, and adds it if it is new. The list keeps the value alive, so that no other can get its address
    /// during the copy.
    ///
    /// # Safety
    /// As for [`value`](Self::value), with the address of the value.
    unsafe fn add_shared(&mut self, address: *const c_void, index: c_int) -> Result<Value, Full> {
        if let Some(place) = self.place_by_address.get(&address) {
            return Ok(Value::SharedAt(*place));
        }
        self.address_map_room
            .reserve_one(&mut self.place_by_address)?;
        let next = self.place_by_address.len();
        // SAFETY: as above.
        unsafe {
            lua_pushvalue(self.l, index);
            lua_rawseti(self.l, self.list, list_index(next));
        }
        self.place_by_address.insert(address, next);
        Ok(Value::SharedAt(next))
    }
}

impl Value {
    /// # Safety
    /// `l` must be running a call with room for a few values, and with the list of what is shared at this index.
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
                Self::SharedAt(place) => {
                    lua_rawgeti(l, list, list_index(*place));
                }
            }
        }
    }
}
