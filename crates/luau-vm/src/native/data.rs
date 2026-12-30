//! Plain data on its way between a script and a native module: [`interface::Data`].

use std::{
    collections::HashMap,
    ffi::{CStr, c_int, c_void},
    mem,
};

use luau_sys::*;
use neoc_module::{
    interface::{self, DEEPEST_DATA, List, NamedData, Payload, Text, kind},
    too_deep,
};

use super::{
    copies::{Copies, NoRoom},
    refuse_result,
};
use crate::{
    integer::{Integer, Kind},
    item::{self, Passed},
    state::{self, State, bytes_at, function_name_at, push_text, raise},
};

/// A few tables that are in each other often can stand for more values than any memory has. Fewer in the tests, which Valgrind
/// makes slow.
const MOST_VALUES: usize = if cfg!(test) {
    1 << 15
} else {
    interface::MOST_VALUES
};

/// Of all texts and names in one value. Each counts as often as it is there, because whoever gets the value can copy it each
/// time: one long text in a large table could stand for more than any memory has.
const MOST_TEXT_BYTES: usize = if cfg!(test) {
    1 << 20
} else {
    interface::MOST_TEXT_BYTES
};

/// How much there is in a value, with everything as often as it is there. Counting comes before copying, in both directions.
#[derive(Clone, Copy)]
struct Totals {
    values: usize,
    text_bytes: usize,
}

impl Totals {
    /// Counts the outermost value itself. Each table then counts what is in it.
    fn of_outermost() -> Self {
        Self {
            values: 1,
            text_bytes: 0,
        }
    }

    /// Returns what there is too much of.
    fn add(&mut self, values: usize, text_bytes: usize) -> Result<(), String> {
        self.values = self.values.saturating_add(values);
        self.text_bytes = self.text_bytes.saturating_add(text_bytes);
        if self.values > MOST_VALUES {
            return Err(format!("more than {MOST_VALUES} values"));
        }
        if self.text_bytes > MOST_TEXT_BYTES {
            return Err(format!("more than {MOST_TEXT_BYTES} bytes of text"));
        }
        Ok(())
    }

    /// For what a module has made.
    ///
    /// # Safety
    /// `l` must be running a call, with room for two values.
    unsafe fn add_or_raise(&mut self, l: *mut lua_State, values: usize, text_bytes: usize) {
        if let Err(problem) = self.add(values, text_bytes) {
            // SAFETY: as above.
            unsafe { raise(l, format_args!("the native module made {problem}")) }
        }
    }
}

/// Of a table in [`Reader::tables`]. A `HashMap` can have a few times as many places as it needs while it grows.
const MOST_BYTES_FOR_TABLE: usize = 4 * size_of::<(*const c_void, Option<ReadTable>)>();

/// Of an item until all of them are in order, in a `Vec` that grows.
const MOST_BYTES_FOR_ITEM: usize = 2 * size_of::<(f64, interface::Data)>();

/// Each table that is being read or made has up to this many values on the stack.
const STACK_FOR_TABLE: c_int = 3;

/// Raises an error in the script if there is something in the argument that is no data. Metatables do not count.
///
/// The data is a copy, also of the texts. Luau would not keep those that are in a table with weak values.
pub fn read(state: &State<'_>, argument: c_int, copies: &mut Copies) -> Result<Payload, NoRoom> {
    let l = state.as_raw();
    let mut reader = Reader {
        l,
        copies,
        totals: Totals::of_outermost(),
        deepest: 0,
        tables: HashMap::new(),
    };
    // SAFETY: the call is running, and the argument stays where it is, or there is none.
    let data = unsafe {
        reserve_stack(l);
        let top = lua_gettop(l);
        let data = reader.read(argument, 0);
        // Of a table that was not read to its end, there is something left. It would be one more argument.
        lua_settop(l, top);
        data
    };
    let tables = reader.tables.len();
    copies.remove_temporary(tables * MOST_BYTES_FOR_TABLE);
    match data {
        Ok(data) => Ok(Payload {
            data: copies.pointer_to(data)?,
        }),
        Err(Problem::NoRoom(why)) => Err(why),
        Err(Problem::NoData(problem)) => state.refuse(
            argument,
            format_args!("plain data expected, without {problem}"),
        ),
    }
}

/// # Safety
/// What the data points to must stay there during the call.
pub unsafe fn give<'call>(state: State<'call>, data: &interface::Data) -> state::Returned<'call> {
    // SAFETY: the call is running, and as above. `push` leaves one value.
    unsafe {
        state.return_pushed(|l| {
            reserve_stack(l);
            push(l, data, 0, &mut Totals::of_outermost());
            1
        })
    }
}

/// Reads an `ITEM`, or a `KEY` with `is_key`, as `Item` and `Key` of this program do. `keep` gets a text, which is Luau's.
pub fn read_item(
    state: &State<'_>,
    argument: c_int,
    is_key: bool,
    copies: &mut Copies,
    keep: &impl Fn(&mut Copies, Text) -> Result<Text, NoRoom>,
) -> Result<Payload, NoRoom> {
    let (kind, payload) = match Passed::expect(state, argument) {
        Passed::Number(number) if is_key && number.is_nan() => item::refuse_nan(state, argument),
        Passed::Number(number) => (kind::F64, Payload { number }),
        Passed::Boolean(boolean) => {
            let unsigned = boolean.into();
            (kind::BOOL, Payload { unsigned })
        }
        Passed::Text(text) => {
            let is_text = str::from_utf8(text).is_ok();
            let kind = if is_text { kind::TEXT } else { kind::BYTES };
            let text = keep(copies, List::new(text))?;
            (kind, Payload { text })
        }
        // Each is in the range of its type.
        Passed::Integer(integer) => match integer.kind() {
            Kind::U64 => {
                let unsigned = integer.value() as u64;
                (kind::U64, Payload { unsigned })
            }
            Kind::I64 => {
                let signed = integer.value() as i64;
                (kind::I64, Payload { signed })
            }
        },
    };
    Ok(Payload {
        data: copies.pointer_to(interface::Data { kind, payload })?,
    })
}

/// Gives the script what an `ITEM` or, with `can_be_nil`, an `OPTIONAL_ITEM` result points to. Raises an error if that is not as the
/// kind says.
///
/// # Safety
/// The pointer must be null or lead to data of a module, which stays there during the call.
// Apart from `give_or_raise`, which every call goes through.
#[inline(never)]
pub unsafe fn give_item<'call>(
    state: State<'call>,
    data: *const interface::Data,
    can_be_nil: bool,
) -> state::Returned<'call> {
    // SAFETY: as above.
    let Some(data) = (unsafe { data.as_ref() }) else {
        refuse_result(&state)
    };
    let payload = &data.payload;
    // SAFETY: the kind says which field it is, and the text is there as above. The call is running.
    unsafe {
        match data.kind {
            kind::BOOL => state.return_boolean(payload.unsigned != 0),
            kind::F64 => state.return_number(payload.number),
            // `needs_integer_types` has made them known to the VM.
            kind::U64 => state.return_integer(Integer::from(payload.unsigned)),
            kind::I64 => state.return_integer(Integer::from(payload.signed)),
            kind::TEXT | kind::BYTES => state.return_pushed(|l| {
                push_counted_text(l, &payload.text, &mut Totals::of_outermost());
                1
            }),
            kind::NOTHING if can_be_nil => state.return_nil(),
            _ => refuse_result(&state),
        }
    }
}

/// Gives the script a list of these texts.
///
/// # Safety
/// The texts must come from a module, and stay there during the call.
pub unsafe fn give_texts<'call>(state: State<'call>, texts: &[Text]) -> state::Returned<'call> {
    // SAFETY: the call is running, with room for a few values, and as above.
    unsafe {
        state.return_pushed(|l| {
            let mut totals = Totals::of_outermost();
            lua_createtable(l, table_size_or_raise(l, texts, &mut totals), 0);
            for (place, text) in (1..).zip(texts) {
                push_counted_text(l, text, &mut totals);
                lua_rawseti(l, -2, place);
            }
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
        let mut totals = Totals::of_outermost();
        totals.add_or_raise(l, fields.len(), 0);
        set_fields(l, fields, 0, &mut totals);
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn reserve_stack(l: *mut lua_State) {
    // One more for the table of an error, whose fields can each be as deep as other data.
    const TABLES: c_int = DEEPEST_DATA as c_int + 1;
    // SAFETY: as above.
    unsafe { luaL_checkstack(l, TABLES * STACK_FOR_TABLE, c"plain data".as_ptr()) }
}

struct Reader<'a> {
    l: *mut lua_State,
    copies: &'a mut Copies,
    /// Up to now.
    totals: Totals,
    /// How many tables were around the innermost one up to now, with itself. This starts again for each table, and then goes together with
    /// what was before it.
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
    /// Of all that is in it.
    totals: Totals,
}

/// Why something cannot be read.
enum Problem {
    /// What the script must leave out.
    NoData(String),
    NoRoom(NoRoom),
}

impl From<String> for Problem {
    fn from(problem: String) -> Self {
        Self::NoData(problem)
    }
}

impl From<NoRoom> for Problem {
    fn from(why: NoRoom) -> Self {
        Self::NoRoom(why)
    }
}

impl Reader<'_> {
    fn copy(&mut self, text: &[u8]) -> Result<Text, Problem> {
        self.totals.add(0, text.len())?;
        Ok(self.copies.text(text)?)
    }

    /// Copies the value.
    ///
    /// # Safety
    /// `l` must be running a call, with room for the tables that can still come. `index` must count from the start of the
    /// stack.
    unsafe fn read(&mut self, index: c_int, depth: usize) -> Result<interface::Data, Problem> {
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
                    return Err(format!("a value of the type {name}").into());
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
    ) -> Result<interface::Data, Problem> {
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
            return Err(format!("more than {DEEPEST_DATA} tables in each other").into());
        }
        if let Some(Some(read)) = known {
            self.deepest = self.deepest.max(depth + height);
            self.totals
                .add(read.totals.values, read.totals.text_bytes)?;
            return Ok(read.data);
        }
        self.tables.insert(address, None);
        self.copies.add_temporary(MOST_BYTES_FOR_TABLE)?;
        let before = self.totals;
        let deepest_outside = mem::replace(&mut self.deepest, depth);
        // SAFETY: as above.
        let data = unsafe { self.read_table(table, depth) }?;
        let read = ReadTable {
            data,
            height: self.deepest - depth,
            totals: Totals {
                values: self.totals.values - before.values,
                text_bytes: self.totals.text_bytes - before.text_bytes,
            },
        };
        self.deepest = self.deepest.max(deepest_outside);
        self.tables.insert(address, Some(read));
        Ok(data)
    }

    /// # Safety
    /// As for [`Self::read`], and there must be a table.
    unsafe fn read_table(
        &mut self,
        table: c_int,
        depth: usize,
    ) -> Result<interface::Data, Problem> {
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
                self.totals.add(1, 0)?;
                match lua_type(l, key) {
                    LUA_TNUMBER => {
                        self.copies.add_place::<interface::Data>()?;
                        self.copies.add_temporary(MOST_BYTES_FOR_ITEM)?;
                        let place = number_at(l, key);
                        items.push((place, self.read(value, depth)?));
                    }
                    LUA_TSTRING => {
                        self.copies.add_place::<NamedData>()?;
                        let name = bytes_at(l, key);
                        if str::from_utf8(name).is_err() {
                            return Err("a name that is not UTF-8".to_owned().into());
                        }
                        let name = self.copy(name)?;
                        let value = self.read(value, depth)?;
                        named.push(NamedData { name, value });
                    }
                    _ => {
                        return Err("a key that is neither a number nor a text"
                            .to_owned()
                            .into());
                    }
                }
                lua_settop(l, key);
            }
        }
        if named.is_empty() {
            let count = items.len();
            let items = in_order(items)?;
            self.copies.remove_temporary(count * MOST_BYTES_FOR_ITEM);
            return Ok(self.copies.list(items)?);
        }
        if !items.is_empty() {
            return Err("a table that has both items and names".to_owned().into());
        }
        Ok(self.copies.map(named)?)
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

/// Leaves the value on top of the stack. Raises an error if the module has made something that this program does not know, or more than
/// it takes: a list can be in others many times.
///
/// # Safety
/// `l` must be running a call, with room for the tables that can still come. What the data points to must stay there during
/// this.
unsafe fn push(l: *mut lua_State, data: &interface::Data, depth: usize, totals: &mut Totals) {
    let payload = &data.payload;
    // SAFETY: as above. The kind says which field it is.
    unsafe {
        match data.kind {
            kind::NOTHING => lua_pushnil(l),
            kind::BOOL => lua_pushboolean(l, (payload.unsigned != 0).into()),
            kind::F64 => lua_pushnumber(l, payload.number),
            kind::TEXT | kind::BYTES => push_counted_text(l, &payload.text, totals),
            kind::LIST | kind::MAP if depth == DEEPEST_DATA => raise(l, too_deep()),
            kind::LIST => {
                let items = payload.list.items();
                lua_createtable(l, table_size_or_raise(l, items, totals), 0);
                for (place, item) in (1..).zip(items) {
                    push(l, item, depth + 1, totals);
                    lua_rawseti(l, -2, place);
                }
            }
            kind::MAP => {
                let named = payload.map.items();
                lua_createtable(l, 0, table_size_or_raise(l, named, totals));
                set_fields(l, named, depth + 1, totals);
            }
            // Only an item can be an integer. A module that has one in plain data has a bug.
            kind::U64 | kind::I64 => raise(
                l,
                format_args!(
                    "'{}' did not return what its module says",
                    function_name_at(l)
                ),
            ),
            _ => raise(l, "the native module needs a newer version of neoc"),
        }
    }
}

/// # Safety
/// As for [`push`], with a table on top of the stack.
unsafe fn set_fields(l: *mut lua_State, fields: &[NamedData], depth: usize, totals: &mut Totals) {
    for field in fields {
        // SAFETY: as above.
        unsafe {
            push_counted_text(l, &field.name, totals);
            push(l, &field.value, depth, totals);
            lua_rawset(l, -3);
        }
    }
}

/// How many values there are, once they are counted.
///
/// # Safety
/// `l` must be running a call, with room for two values.
unsafe fn table_size_or_raise<T>(l: *mut lua_State, values: &[T], totals: &mut Totals) -> c_int {
    // SAFETY: as above.
    unsafe { totals.add_or_raise(l, values.len(), 0) };
    // More than `MOST_VALUES` do not come here.
    values.len() as c_int
}

/// # Safety
/// `l` must be running a call, with room for two values. The text must be there.
unsafe fn push_counted_text(l: *mut lua_State, text: &Text, totals: &mut Totals) {
    // SAFETY: as above.
    unsafe {
        let text = text.items();
        totals.add_or_raise(l, 0, text.len());
        push_text(l, text);
    }
}
