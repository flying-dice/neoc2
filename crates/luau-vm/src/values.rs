//! Values on their way from one VM to another, which can be on another thread: Rust memory that belongs to neither.

use std::{
    collections::HashMap,
    ffi::{c_int, c_void},
    ops::Range,
    ptr, slice,
};

use luau_sys::*;

use crate::state::{bytes_at, try_copy};

/// What Lute copies too: nothing else, no metatables, and not whether a table is frozen.
pub(crate) struct Values {
    items: Vec<Item>,
    count: c_int,
}

/// How much memory one copy may take. A few tables that are in each other many times could need more than there is, and Rust ends the process then.
/// Each value counts each time that it occurs. Each table is looked through only once, and then its items are repeated, so this bounds the work as well. Luau's largest text and buffer have this size
/// too. It is small in tests, because another test measures the memory of the whole process at the same time.
const LARGEST_COPY: usize = if cfg!(test) { 4 << 20 } else { 1 << 30 };

#[derive(Clone)]
enum Item {
    Nil,
    Boolean(bool),
    Number(f64),
    Vector([f32; 3]),
    Text(Vec<u8>),
    Buffer(Vec<u8>),
    /// Its fields follow, each with the value first and then the key, until [`Item::EndOfTable`].
    Table,
    EndOfTable,
}

/// A value has another type, a table contains itself, the copy is too large, the system has no memory for it, nobody needs the copy any more, or there is no room on the stack, such as for tables in tables that are about 4,000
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

enum FoundTable {
    /// The value on top is in it.
    Visiting,
    /// It is at these places of the items, from its [`Item::Table`] to its [`Item::EndOfTable`].
    Serialized(Range<usize>),
}

struct Reader<'a> {
    l: *mut lua_State,
    items: Vec<Item>,
    /// By where Luau has them. They stay there, because the values that are copied keep them.
    tables: HashMap<*const c_void, FoundTable>,
    is_needed: &'a dyn Fn() -> bool,
    /// How much of [`LARGEST_COPY`] is left.
    room: usize,
}

impl Reader<'_> {
    /// Leaves values on the stack if it fails.
    ///
    /// # Safety
    /// The call must be running, with a value at this index.
    unsafe fn read(&mut self, index: c_int) -> Result<(), CannotCopy> {
        let l = self.l;
        let mut steps = Vec::new();
        try_push(&mut steps, Step::Read)?;
        // Where the tables around the value on top begin in the items.
        let mut open_tables = Vec::new();
        // SAFETY: as above. Before anything is pushed, there is room for it.
        unsafe {
            ensure_stack_space(l)?;
            lua_pushvalue(l, index);
            while let Some(step) = steps.pop() {
                // Finding out that a large table is empty can take a while too.
                if !(self.is_needed)() {
                    return Err(CannotCopy);
                }
                match step {
                    Step::Read if lua_type(l, -1) == LUA_TTABLE => {
                        let address = lua_topointer(l, -1);
                        match self.tables.get(&address) {
                            Some(FoundTable::Visiting) => return Err(CannotCopy),
                            Some(FoundTable::Serialized(items)) => {
                                self.repeat(items.clone())?;
                                lua_settop(l, -2);
                            }
                            None => {
                                ensure_stack_space(l)?;
                                self.charge_table()?;
                                self.tables.try_reserve(1).map_err(|_| CannotCopy)?;
                                self.tables.insert(address, FoundTable::Visiting);
                                try_push(&mut open_tables, (address, self.items.len()))?;
                                self.charge_and_push(Item::Table)?;
                                try_push(&mut steps, Step::ReadFieldsFrom(0))?;
                            }
                        }
                    }
                    Step::Read => {
                        let item = self.plain_item_at_top()?;
                        self.push_charged(item)?;
                        lua_settop(l, -2);
                    }
                    Step::ReadFieldsFrom(place) => {
                        // Pushes the key and the value.
                        let next = lua_rawiter(l, -1, place);
                        if next < 0 {
                            self.charge_and_push(Item::EndOfTable)?;
                            if let Some((address, start)) = open_tables.pop() {
                                let items = start..self.items.len();
                                // It is there, so this needs no memory.
                                if let Some(found) = self.tables.get_mut(&address) {
                                    *found = FoundTable::Serialized(items);
                                }
                            }
                            lua_settop(l, -2);
                        } else {
                            for step in [Step::ReadFieldsFrom(next), Step::Read, Step::Read] {
                                try_push(&mut steps, step)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn charge_and_push(&mut self, item: Item) -> Result<(), CannotCopy> {
        self.charge_item()?;
        self.push_charged(item)
    }

    fn push_charged(&mut self, item: Item) -> Result<(), CannotCopy> {
        try_push(&mut self.items, item)
    }

    /// Adds what is at these places once more.
    fn repeat(&mut self, places: Range<usize>) -> Result<(), CannotCopy> {
        for place in places {
            if !(self.is_needed)() {
                return Err(CannotCopy);
            }
            self.charge_item()?;
            if let Item::Text(bytes) | Item::Buffer(bytes) = &self.items[place] {
                self.charge_bytes(bytes.len())?;
            }
            let item = match &self.items[place] {
                Item::Text(bytes) => Item::Text(try_copy(bytes).ok_or(CannotCopy)?),
                Item::Buffer(bytes) => Item::Buffer(try_copy(bytes).ok_or(CannotCopy)?),
                item => item.clone(),
            };
            self.push_charged(item)?;
        }
        Ok(())
    }

    fn copy(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CannotCopy> {
        self.charge_bytes(bytes.len())?;
        try_copy(bytes).ok_or(CannotCopy)
    }

    // Each of these comes before the memory is taken. While a full collection moves to one of twice the size, there are both.

    fn charge_item(&mut self) -> Result<(), CannotCopy> {
        self.charge(3 * size_of::<Item>())
    }

    fn charge_table(&mut self) -> Result<(), CannotCopy> {
        // A `HashMap` leaves some room free, and has one more byte for each place.
        self.charge(4 * size_of::<(*const c_void, FoundTable)>())
    }

    fn charge_bytes(&mut self, count: usize) -> Result<(), CannotCopy> {
        /// Enough for what the system adds to each piece of memory.
        const OVERHEAD: usize = 32;

        self.charge(OVERHEAD + count)
    }

    fn charge(&mut self, size: usize) -> Result<(), CannotCopy> {
        self.room = self.room.checked_sub(size).ok_or(CannotCopy)?;
        Ok(())
    }

    /// Of a value that is no table.
    ///
    /// # Safety
    /// The call must be running, with something on its stack.
    unsafe fn plain_item_at_top(&mut self) -> Result<Item, CannotCopy> {
        let l = self.l;
        self.charge_item()?;
        // SAFETY: as above, and each value is read as what it is.
        unsafe {
            Ok(match lua_type(l, -1) {
                LUA_TNIL => Item::Nil,
                LUA_TBOOLEAN => Item::Boolean(lua_toboolean(l, -1) != 0),
                LUA_TNUMBER => Item::Number(luaL_checknumber(l, -1)),
                LUA_TVECTOR => Item::Vector(*lua_tovector(l, -1).cast()),
                LUA_TSTRING => Item::Text(self.copy(bytes_at(l, -1))?),
                LUA_TBUFFER => {
                    let mut size = 0;
                    let bytes: *mut c_void = lua_tobuffer(l, -1, &mut size);
                    Item::Buffer(self.copy(slice::from_raw_parts(bytes.cast(), size))?)
                }
                _ => return Err(CannotCopy),
            })
        }
    }
}

/// A call that its VM has not taken keeps its copies, and a script can make many. So the system can have no memory for one more item.
fn try_push<T>(items: &mut Vec<T>, item: T) -> Result<(), CannotCopy> {
    items.try_reserve(1).map_err(|_| CannotCopy)?;
    items.push(item);
    Ok(())
}

/// Lets go of the memory of the others, because a call can wait for long. `shrink_to_fit` would end the process if the system refuses it.
fn keep_first(mut items: Vec<Item>, count: usize) -> Result<Vec<Item>, CannotCopy> {
    if count == items.len() {
        return Ok(items);
    }
    let mut kept = Vec::new();
    kept.try_reserve_exact(count).map_err(|_| CannotCopy)?;
    kept.extend(items.drain(..count));
    Ok(kept)
}

impl Values {
    /// Copies what is on the stack from the index `first` on. All of it must be what can be copied, but only as much is kept as [`length_as_in_lute`] says. Leaves more there if it fails.
    /// Stops once `is_needed` says no.
    ///
    /// # Safety
    /// `l` must be running a call, and `first` must be from 1 to `lua_gettop(l) + 1`, which is for no values.
    pub unsafe fn read(
        l: *mut lua_State,
        first: c_int,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<Self, CannotCopy> {
        // SAFETY: as above.
        let last = unsafe { lua_gettop(l) };
        let mut reader = Reader {
            l,
            items: Vec::new(),
            tables: HashMap::new(),
            is_needed,
            room: LARGEST_COPY,
        };
        // SAFETY: as above, and all these indexes have a value.
        let count = length_as_in_lute(last + 1 - first, |place| unsafe {
            lua_type(l, first + place) == LUA_TNIL
        });
        let mut wanted_items = 0;
        for index in first..=last {
            // SAFETY: there is a value at this index.
            unsafe { reader.read(index) }?;
            if index - first < count {
                wanted_items = reader.items.len();
            }
        }
        Ok(Self {
            items: keep_first(reader.items, wanted_items)?,
            count,
        })
    }

    /// Pushes the copies, and returns how many there are. Stops once `is_needed` says no.
    ///
    /// # Safety
    /// `l` must be running a call.
    pub unsafe fn push(
        &self,
        l: *mut lua_State,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<c_int, CannotCopy> {
        // For each table that is not complete, whether the value of a field is on top of it, and only the key is missing.
        let mut open_tables = Vec::new();
        for item in &self.items {
            if !is_needed() {
                return Err(CannotCopy);
            }
            // SAFETY: as above. There is room for a few values. `read` puts two items into a table for each field.
            unsafe {
                ensure_stack_space(l)?;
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
                        try_push(&mut open_tables, false)?;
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

/// How many of `count` values arrive in the other VM. In Lute they go through a table, of which Luau tells the length, so those at the end are lost if the last one is `nil`. These are
/// the steps of `luaH_getn`. They can also lose others: of `1, nil, nil, 4, nil` only the first arrives.
fn length_as_in_lute(count: c_int, is_nil: impl Fn(c_int) -> bool) -> c_int {
    if count == 0 || !is_nil(count - 1) {
        return count;
    }
    let (mut start, mut rest) = (0, count);
    while rest > 1 {
        let half = rest / 2;
        if !is_nil(start + half) {
            start += half;
        }
        rest -= half;
    }
    start + c_int::from(!is_nil(start))
}

/// For a table, a key and a value. A script can have filled the stack.
///
/// # Safety
/// `l` must be running a call.
unsafe fn ensure_stack_space(l: *mut lua_State) -> Result<(), CannotCopy> {
    // SAFETY: as above.
    match unsafe { lua_checkstack(l, 3) } {
        0 => Err(CannotCopy),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vm;

    #[test]
    fn what_is_not_kept_takes_no_memory() {
        for count in [0, 2] {
            let items = vec![Item::Nil; 1000];
            let kept = keep_first(items, count).ok().unwrap();
            assert_eq!((kept.len(), kept.capacity()), (count, count));
        }
    }

    /// All ways to have up to nine values, against what Luau says of a table that is made as Lute makes it.
    #[test]
    fn the_length_is_that_of_luau() {
        let mut vm = Vm::new().unwrap();
        vm.offer(c"expected", |count: i32, nils: u32| {
            length_as_in_lute(count, |place| nils >> place & 1 == 1)
        })
        .unwrap();
        let source = b"
            for count = 0, 9 do
                for nils = 0, bit32.lshift(1, count) - 1 do
                    local values = table.create(count)
                    for place = 1, count do
                        values[place] = if bit32.btest(nils, bit32.lshift(1, place - 1)) then nil else place
                    end
                    assert(#values == expected(count, nils), `{count} {nils}`)
                end
            end";
        vm.run(c"=test", source).unwrap();
    }
}
