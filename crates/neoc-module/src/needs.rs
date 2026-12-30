//! The names of what a library needs of the [interface](crate::interface), which a package lists as `needs` in the `native` of its
//! `loom.config.luau`, for programs that install and load it. What the first interface had needs no name. A later addition that makes an older
//! `neoc` refuse a library gets one here, and a name never changes its meaning: a new kind of object is not part of [`OBJECTS`]. A function of
//! `neoc` has the name that it has in scripts.

use std::collections::BTreeSet;

use crate::{
    NeocFunction,
    interface::{flag, kind},
};

/// Types of objects, and the kinds that pass them.
pub const OBJECTS: &str = "objects";
/// [`kind::OPTIONAL_OBJECT`]
pub const OPTIONAL_OBJECTS: &str = "optional_objects";
/// [`flag::STARTS_LOOP`] and [`flag::NEXT`]
pub const LOOPS: &str = "loops";
/// [`kind::OPTIONAL_U64`] and [`kind::OPTIONAL_I64`]
pub const OPTIONAL_INTEGERS: &str = "optional_integers";
/// [`kind::several`] of 2 or 3 values
pub const SEVERAL_RESULTS: &str = "several_results";
/// A method with [`flag::NEXT`] that gives [`kind::several`] results. A `neoc` can know both and not this.
pub const SEVERAL_IN_LOOPS: &str = "several_in_loops";
/// [`kind::ITEM`], [`kind::OPTIONAL_ITEM`] and [`kind::KEY`]
pub const ITEMS: &str = "items";
/// [`kind::LISTED`] of 4 or more values
pub const LISTED_RESULTS: &str = "listed_results";
/// [`kind::OBJECT`] or [`kind::OPTIONAL_OBJECT`] as one of [`kind::several`] results
pub const OBJECTS_IN_RESULTS: &str = "objects_in_results";
/// [`flag::CAN_ASK`]
pub const CAN_ASK: &str = "can_ask";
/// [`kind::ANYTHING`]
pub const ANYTHING: &str = "anything";

/// The names of what is in the interface. Those of the functions of `neoc` are apart from them.
pub const INTERFACE: [&str; 11] = [
    OBJECTS,
    OPTIONAL_OBJECTS,
    LOOPS,
    OPTIONAL_INTEGERS,
    SEVERAL_RESULTS,
    SEVERAL_IN_LOOPS,
    ITEMS,
    LISTED_RESULTS,
    CAN_ASK,
    OBJECTS_IN_RESULTS,
    ANYTHING,
];

/// The flags with names. [`flag::FROM_NEOC`] needs the name of its function, and [`flag::ON_THREAD`] none.
const FLAGS: [(u32, &str); 3] = [
    (flag::STARTS_LOOP, LOOPS),
    (flag::NEXT, LOOPS),
    (flag::CAN_ASK, CAN_ASK),
];

/// All names that this version of the crate knows.
pub fn all() -> Vec<&'static str> {
    let functions = NeocFunction::ALL.iter().map(|function| function.name());
    INTERFACE.into_iter().chain(functions).collect()
}

/// What a value of this kind needs. `None` for a kind that this version does not know.
pub fn of_kind(kind: u32) -> Option<Vec<&'static str>> {
    if kind::is_several(kind) {
        return of_several(kind);
    }
    Some(match kind {
        kind::NOTHING..=kind::MAP => Vec::new(),
        kind::OBJECT | kind::OBJECT_TO_CHANGE | kind::OBJECT_TO_TAKE => vec![OBJECTS],
        kind::OPTIONAL_U64 | kind::OPTIONAL_I64 => vec![OPTIONAL_INTEGERS],
        kind::OPTIONAL_OBJECT => vec![OPTIONAL_OBJECTS],
        kind::ITEM | kind::OPTIONAL_ITEM | kind::KEY => vec![ITEMS],
        kind::ANYTHING => vec![ANYTHING],
        _ => return None,
    })
}

fn of_several(several: u32) -> Option<Vec<&'static str>> {
    // The kinds of listed items stand by themselves, behind the parameters. Only an object makes 2 or 3 of them listed, and
    // [`of_listed`] says what one needs among more.
    if several & kind::LISTED != 0 {
        let needs = if kind::listed_count(several) > kind::MOST_IN_ONE_KIND {
            LISTED_RESULTS
        } else {
            OBJECTS_IN_RESULTS
        };
        return kind::is_listed_result(several).then(|| vec![needs]);
    }
    // The three lowest bytes have the items.
    if several & !(0x00ff_ffff | kind::ALL_CAN_BE_MISSING) != 0 {
        return None;
    }
    let mut needs = vec![SEVERAL_RESULTS];
    for item in kind::items_of(several) {
        needs.extend(of_kind(item)?);
    }
    Some(needs)
}

/// What a function with these flags needs. `None` if one of them is not known to this version.
pub fn of_flags(flags: u32) -> Option<Vec<&'static str>> {
    let unnamed = flag::ON_THREAD | flag::FROM_NEOC;
    let known = FLAGS.iter().fold(unnamed, |known, (flag, _)| known | flag);
    let named = FLAGS.iter().filter(|(flag, _)| flags & flag != 0);
    (flags & !known == 0).then(|| named.map(|(_, name)| *name).collect())
}

/// What a function with these flags and this result needs besides what [`of_flags`] and [`of_kind`] say of each.
pub fn of_both(flags: u32, result: u32) -> Option<&'static str> {
    (flags & flag::NEXT != 0 && kind::is_several(result)).then_some(SEVERAL_IN_LOOPS)
}

/// What a value of this kind needs as one of [listed](kind::LISTED) results, besides what [`of_kind`] says of it.
pub fn of_listed(kind: u32) -> Option<&'static str> {
    matches!(kind, kind::OBJECT | kind::OPTIONAL_OBJECT).then_some(OBJECTS_IN_RESULTS)
}

/// Why a host that has `offered` cannot have a library that needs `needs`. `None` if it can. A host can leave out functions of `neoc`, but
/// nothing of the interface: without that, it is too old.
pub fn refusal<'a>(needs: impl IntoIterator<Item = &'a str>, offered: &[&str]) -> Option<String> {
    let missing = needs.into_iter().filter(|name| !offered.contains(name));
    let missing: BTreeSet<_> = missing.collect();
    let is_function = |name: &&str| NeocFunction::from_name(name).is_some();
    let (left_out, too_new): (Vec<_>, Vec<_>) = missing.into_iter().partition(is_function);
    let reasons = [
        ("it needs a newer version of neoc, for", too_new),
        ("it needs what is not offered by this program:", left_out),
    ];
    let reasons = reasons.into_iter().filter(|(_, names)| !names.is_empty());
    let reasons: Vec<_> = reasons
        .map(|(reason, names)| format!("{reason} {}", listed(&names)))
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// The names come from a file of a package, so they can have anything in them.
fn listed(names: &[&str]) -> String {
    let names = names.iter();
    let names: Vec<_> = names
        .map(|name| format!("`{}`", name.escape_debug()))
        .collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The highest kind and all flags. A new one goes in here, and needs a name unless this list has it.
    #[test]
    fn each_kind_and_flag_is_of_the_first_interface_or_has_a_name() {
        for value in 0..=kind::ANYTHING {
            let needs = of_kind(value).unwrap();
            assert_eq!(needs.is_empty(), value <= kind::MAP, "{value}");
        }
        assert_eq!(of_kind(kind::ANYTHING + 1), None);
        let flags = [
            flag::ON_THREAD,
            flag::FROM_NEOC,
            flag::STARTS_LOOP,
            flag::NEXT,
            flag::CAN_ASK,
        ];
        for value in flags {
            let has_name = !of_flags(value).unwrap().is_empty();
            assert_eq!(has_name, value > flag::FROM_NEOC, "{value}");
        }
        assert_eq!(of_flags(flag::CAN_ASK << 1), None);
    }

    #[test]
    fn several_results_need_what_their_items_need() {
        let several = kind::several(&[kind::TEXT, kind::OPTIONAL_U64], true);
        assert_eq!(
            of_kind(several),
            Some(vec![SEVERAL_RESULTS, OPTIONAL_INTEGERS])
        );
        // The items of a pair are bits that a listed result does not have.
        assert_eq!(of_kind(several | kind::LISTED), None);
        assert_eq!(of_kind(kind::several(&[kind::TEXT, 200], false)), None);
    }

    #[test]
    fn several_results_need_another_name_in_a_loop() {
        let several = kind::several(&[kind::TEXT, kind::ITEM], false);
        assert_eq!(of_kind(several), Some(vec![SEVERAL_RESULTS, ITEMS]));
        assert_eq!(of_both(flag::NEXT, several), Some(SEVERAL_IN_LOOPS));
        assert_eq!(of_both(flag::NEXT, kind::TEXT), None);
        assert_eq!(of_both(flag::ON_THREAD, several), None);
    }

    #[test]
    fn listed_results_need_only_their_own_name() {
        let listed = Some(vec![LISTED_RESULTS]);
        for count in [4, 8] {
            let several = kind::several(&[kind::OPTIONAL_U64; 8][..count], false);
            assert_eq!(of_kind(several), listed, "{count}");
            assert_eq!(of_kind(several | kind::ALL_CAN_BE_MISSING), listed);
            assert_eq!(of_kind(several | 1 << 8), None, "{count}");
            assert_eq!(of_kind(several | 1 << 26), None, "{count}");
        }
        for count in [1, 9] {
            assert_eq!(of_kind(kind::LISTED | count), None, "{count}");
        }
    }

    #[test]
    fn objects_among_several_results_have_a_name_of_their_own() {
        let needs = Some(vec![OBJECTS_IN_RESULTS]);
        for object in [kind::OBJECT, kind::OPTIONAL_OBJECT] {
            for count in [2, 3] {
                let several = kind::several(&[object; 3][..count], false);
                assert_eq!(of_kind(several), needs, "{count}");
                assert_eq!(of_kind(several | kind::ALL_CAN_BE_MISSING), needs);
            }
            let four = kind::several(&[kind::F64, kind::F64, kind::F64, object], false);
            assert_eq!(of_kind(four), Some(vec![LISTED_RESULTS]));
            assert_eq!(of_listed(object), Some(OBJECTS_IN_RESULTS));
        }
        assert_eq!(of_listed(kind::OBJECT_TO_TAKE), None);
        assert_eq!(of_listed(kind::F64), None);
    }

    #[test]
    fn no_function_of_neoc_has_the_name_of_something_else() {
        let names = all();
        let distinct: BTreeSet<_> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "{names:?}");
    }

    #[test]
    fn a_refusal_tells_an_old_program_from_one_that_leaves_something_out() {
        assert_eq!(refusal([OBJECTS, "spawn"], &all()), None);
        assert_eq!(
            refusal(["futures", "spawn", LOOPS, OBJECTS, "a\u{1b}"], &[LOOPS]).unwrap(),
            "it needs a newer version of neoc, for `a\\u{1b}`, `futures`, `objects`; \
             it needs what is not offered by this program: `spawn`"
        );
        assert_eq!(
            refusal([SEVERAL_RESULTS, LISTED_RESULTS], &[SEVERAL_RESULTS]).unwrap(),
            "it needs a newer version of neoc, for `listed_results`"
        );
    }
}
