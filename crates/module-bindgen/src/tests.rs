use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::{
    LeftOut, NativePlan, SystemPlan,
    plan::{
        Answer, Binding, CodeSource, Definition, HeldType, Item, LUAU_KEYWORDS, Loop, LuauType,
        Offer, Origin, Parameter, Plan, System, Systems, Type,
    },
};

/// Of the crate `shop` on a system, with these modules and functions.
fn plan(os: &str, modules: &[&str], functions: &[&str]) -> Plan {
    let systems = Systems::from([System {
        os: os.to_owned(),
        arch: "x86_64".to_owned(),
    }]);
    let nothing = Type {
        rust: "()".to_owned(),
        luau: LuauType::Nothing,
    };
    let function = |path: &str| {
        Offer::Function(vec![Binding {
            is_async: false,
            parameters: Vec::new(),
            result: nothing.clone(),
            error: None,
            source: format!("::{path}"),
            native: None,
        }])
    };
    let modules = modules.iter().map(|path| (*path, Offer::Table(None)));
    let functions = functions.iter().map(|path| (*path, function(path)));
    let items = modules.chain(functions).map(|(path, offer)| Item {
        path: path.to_owned(),
        kind: "item",
        documentation: String::new(),
        systems: systems.clone(),
        answer: Answer::Offered(offer),
        missing: Vec::new(),
        origin: Origin::default(),
    });
    Plan {
        crate_name: "shop".to_owned(),
        crate_ids: BTreeSet::new(),
        items: items.collect(),
        systems: systems.clone(),
        own_allocator: Systems::new(),
    }
}

#[test]
fn a_system_can_have_nothing_of_a_crate() {
    let plans = [
        plan("linux", &[], &["shop::price"]),
        plan("windows", &[], &[]),
    ];
    let plan = Plan::merge(plans).unwrap();
    let bindings = plan.bindings();
    for line in [
        r#"#[cfg(target_os = "linux")] ::luau_vm::Offer::new(c"price", ::shop::price),"#,
        r#"#[cfg(target_os = "windows")] ::luau_vm::Refused { reason: "scripts only get it on linux", names: "price" },"#,
    ] {
        assert!(bindings.contains(line), "{bindings}");
    }
    assert!(
        plan.luau_types()
            .contains("--- Scripts only get it on linux.")
    );
}

#[test]
fn a_name_can_be_a_function_on_one_system_and_a_module_on_another() {
    let plans = [
        plan("linux", &[], &["shop::pears"]),
        plan("windows", &["shop::pears"], &["shop::pears::price"]),
    ];
    let plan = Plan::merge(plans).unwrap();
    let bindings = plan.bindings();
    for line in [
        r#"#[cfg(target_os = "linux")] ::luau_vm::Offer::new(c"pears", ::shop::pears),"#,
        r#"#[cfg(target_os = "windows")] ::luau_vm::Module {"#,
        r#"        ::luau_vm::Offer::new(c"price", ::shop::pears::price),"#,
    ] {
        assert!(bindings.contains(line), "{bindings}");
    }
    let types = plan.luau_types();
    for line in [
        "--- `() -> ()` is only there on linux.",
        "--- It is only a table on windows.",
        "pears: (() -> ()) & {",
    ] {
        assert!(types.contains(line), "{types}");
    }
}

#[test]
fn a_native_module_keeps_on_each_system_what_it_has_under_a_name() {
    let plans = [
        plan("linux", &[], &["shop::pears"]),
        plan("macos", &[], &[]),
        plan("windows", &["shop::pears"], &["shop::pears::price"]),
    ];
    let source = Plan::merge(plans).unwrap().native_source();
    for line in [
        r#"    let module = ::neoc_module::Module::new();"#,
        r#"    #[cfg(target_os = "linux")] let module = module.function("pears", ::shop::pears);"#,
        r#"    #[cfg(target_os = "macos")] let module = module.function("pears", || ::neoc_module::Refusal("scripts only get it on linux and windows"));"#,
        r#"    #[cfg(target_os = "windows")] let module = module.module("pears", ::neoc_module::Module::new()"#,
        r#"        .function("price", ::shop::pears::price));"#,
    ] {
        assert!(source.lines().any(|other| other == line), "{source}");
    }
}

#[test]
fn a_native_module_asks_for_a_name_only_where_it_is_async() {
    let mut on_windows = plan("windows", &[], &["shop::pears"]);
    let Answer::Offered(Offer::Function(bindings)) = &mut on_windows.items[0].answer else {
        unreachable!()
    };
    bindings[0].is_async = true;
    "the wait".clone_into(&mut bindings[0].source);
    let plans = [plan("linux", &[], &["shop::pears"]), on_windows];
    let source = Plan::merge(plans).unwrap().native_source();
    for line in [
        r#"    #[cfg(target_os = "linux")] let module = module.function("pears", ::shop::pears);"#,
        r#"    #[cfg(target_os = "windows")] let module = module.function_that_can_ask("pears", the wait);"#,
    ] {
        assert!(source.lines().any(|other| other == line), "{source}");
    }
}

#[test]
fn a_native_module_installs_its_allocator_where_no_crate_has_one() {
    let merged = |has_own: [bool; 2]| {
        let plans = ["linux", "windows"].into_iter().zip(has_own);
        let plans = plans.map(|(os, has_own)| {
            let mut plan = plan(os, &[], &["shop::price"]);
            if has_own {
                plan.own_allocator = plan.systems.clone();
            }
            plan
        });
        Plan::merge(plans).unwrap()
    };
    let before_allocator = |plan: &Plan| {
        let source = plan.native_source();
        let (before, _) = source.split_once("#[global_allocator]\n")?;
        before.lines().last().map(str::to_owned)
    };
    let note = "that one is wrapped in `neoc_module::Counting`";

    let nowhere = merged([false, false]);
    let comment =
        "// So that `neoc` sees what this library holds, and collects its objects in time.";
    assert_eq!(before_allocator(&nowhere).as_deref(), Some(comment));
    assert!(!nowhere.to_string().contains(note));

    let on_linux = merged([true, false]);
    let condition = r#"#[cfg(target_os = "windows")]"#;
    assert_eq!(before_allocator(&on_linux).as_deref(), Some(condition));
    let report = on_linux.to_string();
    assert!(
        report.contains(&format!("{note} (only on linux).")),
        "{report}"
    );

    let everywhere = merged([true, true]);
    assert_eq!(before_allocator(&everywhere), None);
    let report = everywhere.to_string();
    assert!(report.contains(&format!("{note}.")), "{report}");
}

#[test]
fn a_function_can_fail_on_one_system_only() {
    let mut on_windows = plan("windows", &[], &["shop::price"]);
    let Answer::Offered(Offer::Function(bindings)) = &mut on_windows.items[0].answer else {
        unreachable!()
    };
    bindings[0].error = Some(CodeSource::Fixed("closed".to_owned()));
    let plan = Plan::merge([plan("linux", &[], &["shop::price"]), on_windows]).unwrap();
    let types = plan.luau_types();
    let expected = "    --- If `() -> ()` fails on windows, the `code` of the error is `closed`.
    price: () -> (),\n";
    assert!(types.contains(expected), "{types}");
}

#[test]
fn two_plans_for_one_system_cannot_be_merged() {
    let plans = [(); 2].map(|()| plan("linux", &[], &["shop::price"]));
    let error = Plan::merge(plans).err();
    assert_eq!(
        error.as_deref(),
        Some("two plans are for linux with x86_64")
    );
}

#[test]
fn luau_takes_some_names_after_a_dot() {
    let is_luau_name = |path: &str| {
        let item = Item {
            path: path.to_owned(),
            kind: "field",
            documentation: String::new(),
            systems: Systems::new(),
            answer: Answer::Offered(Offer::Table(None)),
            missing: Vec::new(),
            origin: Origin::default(),
        };
        item.is_luau_name()
    };
    assert!(
        ["shop::price", "shop::_2", "r#type"]
            .into_iter()
            .all(is_luau_name)
    );
    assert!(
        !["Pair::0", "shop::end", "shop::größe"]
            .into_iter()
            .any(is_luau_name)
    );
}

#[test]
fn luau_has_the_same_keywords() {
    let lexer = include_str!("../../../vendor/luau/Ast/src/Lexer.cpp");
    let (_, words) = lexer.split_once("kReserved[] = {").unwrap();
    let (words, _) = words.split_once('}').unwrap();
    let words: Vec<_> = words.split('"').skip(1).step_by(2).collect();
    assert_eq!(words, LUAU_KEYWORDS);
}

#[test]
fn plans_of_two_crates_cannot_be_merged() {
    let mut inventory = plan("windows", &[], &["inventory::count"]);
    inventory.crate_name = "inventory".to_owned();
    let error = Plan::merge([plan("linux", &[], &["shop::price"]), inventory]).err();
    assert_eq!(
        error.as_deref(),
        Some("the plans are for two crates, `shop` and `inventory`")
    );
}

#[test]
fn a_merged_plan_cannot_be_merged_again() {
    let on = |os| plan(os, &[], &["shop::price"]);
    let merged = Plan::merge([on("linux"), on("windows")]).unwrap();
    let error = Plan::merge([merged, on("macos")]).err();
    assert_eq!(
        error.as_deref(),
        Some("a plan for several systems cannot be merged again")
    );
}

/// A plan with functions that each give a value of a type. The three texts are the path of the function, that of the type, and
/// where `dep` defines the type.
fn plan_with_types(os: &str, functions: &[(&str, &str, &str)]) -> Plan {
    let paths: Vec<_> = functions.iter().map(|(path, _, _)| *path).collect();
    let mut plan = plan(os, &[], &paths);
    let systems = plan.systems.clone();
    for (item, (_, path, definition)) in plan.items.iter_mut().zip(functions) {
        let Answer::Offered(Offer::Function(bindings)) = &mut item.answer else {
            unreachable!()
        };
        bindings[0].result = Type {
            rust: "_".to_owned(),
            luau: LuauType::Held(
                HeldType {
                    path: (*path).to_owned(),
                    hidden_on: Systems::new(),
                    copied_on: Systems::new(),
                    parameters: Vec::new(),
                    definitions: BTreeMap::from([(
                        Definition {
                            crate_name: "dep".to_owned(),
                            crate_id: None,
                            path: (*definition).to_owned(),
                        },
                        systems.clone(),
                    )]),
                },
                Vec::new(),
            ),
        };
    }
    plan
}

#[test]
fn a_type_can_be_defined_elsewhere_on_each_system() {
    let on = |os, definition| plan_with_types(os, &[("shop::open", "shop::Handle", definition)]);
    let plan = Plan::merge([on("linux", "::unix::A"), on("windows", "::windows::B")]).unwrap();
    assert_eq!(plan.items.len(), 1);
    let types = plan.luau_types();
    assert!(types.contains("open: () -> Handle,"), "{types}");
    assert_eq!(types.matches("export type Handle").count(), 1, "{types}");
}

/// As from a module that is private on Linux.
#[test]
fn a_type_can_be_hidden_on_some_systems() {
    let functions = [("shop::open", "shop::sys::Handle", "::sys::Handle")];
    let mut on_linux = plan_with_types("linux", &functions);
    hide(on_linux.each_held_type_mut());
    let on_windows = plan_with_types("windows", &functions);
    let types = Plan::merge([on_linux, on_windows]).unwrap().luau_types();
    assert!(types.contains("open: () -> sys_Handle,"), "{types}");
    assert_eq!(types.matches("export type sys_").count(), 1, "{types}");
}

#[test]
fn types_that_differ_on_each_system_do_so_on_all() {
    let on = |os, x, y| {
        let functions = [("shop::x", "shop::X", x), ("shop::y", "shop::Y", y)];
        plan_with_types(os, &functions)
    };
    let plan = Plan::merge([on("linux", "::A", "::B"), on("windows", "::B", "::A")]).unwrap();
    let types = plan.luau_types();
    let expected = [
        "dep::A on linux or dep::B on windows",
        "dep::A on windows or dep::B on linux",
    ];
    assert_eq!(brands(&types), BTreeSet::from(expected), "{types}");
}

fn brands(types: &str) -> BTreeSet<&str> {
    let after = types.split(r#"["@type"]: ""#).skip(1);
    after
        .map(|after| after.split_once('"').unwrap().0)
        .collect()
}

#[test]
fn a_type_is_the_same_one_whatever_name_a_crate_has_for_it() {
    let merged = |path: &str| {
        let on = |os, definition| plan_with_types(os, &[("shop::open", path, definition)]);
        Plan::merge([on("linux", "::unix::A"), on("windows", "::windows::B")]).unwrap()
    };
    let [one, other] = ["dep::Handle", "shop::Handle"].map(|path| merged(path).luau_types());
    assert_eq!(brands(&one), brands(&other));
}

/// The plan has two types, and each comes from another version of `dep`.
fn define_in_versions(plan: &mut Plan, ids: [u64; 2]) {
    for (of, id) in plan.each_held_type_mut().zip(ids) {
        let mut definition = of.definitions.pop_first().unwrap();
        definition.0.crate_id = Some(id);
        of.definitions.extend([definition]);
    }
}

fn hide_second_type(plan: &mut Plan) {
    hide(plan.each_held_type_mut().skip(1));
}

fn hide<'a>(types: impl Iterator<Item = &'a mut HeldType>) {
    for of in types {
        of.hidden_on = of.definitions.values().flatten().cloned().collect();
    }
}

/// The module of this version of `shop` does not know the methods of the other one, but some other module can give them.
#[test]
fn a_type_of_another_version_of_the_crate_can_have_any_method() {
    let functions = [
        ("shop::new", "shop::inside::Till", "::inside::Till"),
        ("shop::old", "shop::Token", "::Token"),
    ];
    let mut plan = plan_with_types("linux", &functions);
    define_in_versions(&mut plan, [0xa1, 0xb2]);
    plan.crate_ids = BTreeSet::from([0xa1]);
    for of in plan.each_held_type_mut() {
        let definitions = std::mem::take(&mut of.definitions).into_iter();
        let in_shop = definitions.map(|(mut definition, systems)| {
            definition.crate_name = "shop".to_owned();
            (definition, systems)
        });
        of.definitions = in_shop.collect();
    }
    hide(plan.each_held_type_mut());
    let types = plan.luau_types();
    let after = |brand| types.split_once(brand).unwrap().1.lines().next().unwrap();
    assert!(
        !after("shop#a1::inside::Till").contains("__index"),
        "{types}"
    );
    assert!(after("shop#b2::Token").contains("__index: any"), "{types}");
}

/// As from two versions of `dep`, none of which `shop` passes on.
#[test]
fn two_types_with_one_path_stay_two() {
    let functions = [
        ("shop::old", "dep::Token", "::Token"),
        ("shop::new", "dep::Token", "::Token"),
    ];
    let on = |os| {
        let mut plan = plan_with_types(os, &functions);
        define_in_versions(&mut plan, [0xa1, 0xb2]);
        hide(plan.each_held_type_mut());
        plan
    };
    let types = Plan::merge([on("linux"), on("windows")])
        .unwrap()
        .luau_types();
    let expected = BTreeSet::from(["dep#a1::Token", "dep#b2::Token"]);
    assert_eq!(brands(&types), expected, "{types}");
    assert_eq!(types.matches("export type dep_Token").count(), 2, "{types}");
}

/// The second type has the path of the first one, but is another one.
const PUBLIC_AND_HIDDEN_TOKEN: [(&str, &str, &str); 2] = [
    ("shop::Token::copy", "shop::Token", "::Token"),
    ("shop::old", "shop::Token", "::Token"),
];

/// As from an older version of `shop`, which something that it uses still has.
#[test]
fn a_hidden_type_does_not_get_the_methods_of_what_has_its_path() {
    let mut plan = plan_with_types("linux", &PUBLIC_AND_HIDDEN_TOKEN);
    define_in_versions(&mut plan, [0xa1, 0xb2]);
    hide_second_type(&mut plan);
    let types = plan.luau_types();
    let functions = "type TokenFunctions = {\n    copy: () -> Token,\n}";
    assert!(types.contains(functions), "{types}");
    assert!(types.contains("old: () -> Token_,"), "{types}");
    assert_eq!(types.matches("type Token_").count(), 1, "{types}");
    assert!(!types.contains("Token_Functions"), "{types}");
}

/// As before, from each system with its own ids.
#[test]
fn a_public_type_is_one_on_all_systems_beside_a_hidden_one_with_its_path() {
    let on = |os, ids| {
        let mut plan = plan_with_types(os, &PUBLIC_AND_HIDDEN_TOKEN);
        define_in_versions(&mut plan, ids);
        hide_second_type(&mut plan);
        plan
    };
    let plans = [on("linux", [0xa1, 0xb2]), on("windows", [0xc3, 0xd4])];
    let types = Plan::merge(plans).unwrap().luau_types();
    let public = r#"dep#a1::Token on linux or dep#c3::Token on windows"#;
    let expected = BTreeSet::from([public, "dep#b2::Token", "dep#d4::Token"]);
    assert_eq!(brands(&types), expected, "{types}");
}

#[test]
fn a_name_can_be_a_type_on_one_system_and_a_module_on_another() {
    let on_linux = plan_with_types(
        "linux",
        &[("shop::Handle::open", "shop::Handle", "::Handle")],
    );
    let on_windows = plan("windows", &["shop::Handle"], &["shop::Handle::open"]);
    let bindings = Plan::merge([on_linux, on_windows]).unwrap().bindings();
    for line in [
        r#"#[cfg(target_os = "linux")] methods_of: ::std::option::Option::Some("#,
        r#"#[cfg(not(target_os = "linux"))] methods_of: ::std::option::Option::None,"#,
    ] {
        assert!(bindings.contains(line), "{bindings}");
    }
}

/// As when an older version of `shop` has the type on Linux, where this one has a module instead.
#[test]
fn a_type_only_has_the_methods_of_its_path_where_the_path_leads_to_it() {
    let mut on_linux = plan_with_types("linux", &[("shop::open", "shop::Token", "::Token")]);
    hide(on_linux.each_held_type_mut());
    on_linux
        .items
        .extend(plan("linux", &["shop::Token"], &["shop::Token::copy"]).items);
    let functions = [
        ("shop::open", "shop::Token", "::Token"),
        ("shop::Token::parse", "shop::Token", "::Token"),
    ];
    let on_windows = plan_with_types("windows", &functions);
    let plan = Plan::merge([on_linux, on_windows]).unwrap();
    let bindings = plan.bindings();
    for line in [
        r#"#[cfg(target_os = "windows")] methods_of: ::std::option::Option::Some("#,
        r#"#[cfg(not(target_os = "windows"))] methods_of: ::std::option::Option::None,"#,
    ] {
        assert!(bindings.contains(line), "{bindings}");
    }
    let types = plan.luau_types();
    let (_, functions) = types.split_once("type TokenFunctions = {").unwrap();
    let (functions, _) = functions.split_once('}').unwrap();
    assert!(functions.contains("parse:"), "{types}");
    assert!(
        functions.contains("--- Scripts only get it on windows."),
        "{types}"
    );
    assert!(!functions.contains("copy:"), "{types}");
}

/// The Luau types of a function `price` that takes one value and gives one, for two systems.
fn types_of_price(on: [(&str, LuauType, LuauType); 2]) -> String {
    types_of_price_with_parameters(on.map(|(os, takes, gives)| (os, vec![takes], gives)))
}

/// The same for one that takes any number of values.
fn types_of_price_with_parameters(on: [(&str, Vec<LuauType>, LuauType); 2]) -> String {
    let plans = on.map(|(os, takes, gives)| {
        let mut plan = plan(os, &[], &["shop::price"]);
        let Answer::Offered(Offer::Function(bindings)) = &mut plan.items[0].answer else {
            unreachable!()
        };
        let of = |luau| Type {
            rust: "_".to_owned(),
            luau,
        };
        let parameters = takes.into_iter().map(|takes| Parameter {
            name: None,
            of: of(takes),
        });
        bindings[0].parameters = parameters.collect();
        bindings[0].result = of(gives);
        plan
    });
    Plan::merge(plans).unwrap().luau_types()
}

fn optional(of: LuauType) -> LuauType {
    LuauType::Optional(Box::new(of))
}

/// As with C's `long`. The types hold for all systems, or the documentation says what is only there on some.
#[test]
fn what_a_call_gives_can_differ_between_systems() {
    let types = types_of_price([
        ("linux", LuauType::I64, LuauType::I64),
        ("windows", LuauType::Number, LuauType::Number),
    ]);
    assert!(
        types.contains("price: (number) -> (number | i64),"),
        "{types}"
    );
    let types = types_of_price([
        ("linux", LuauType::U64, LuauType::Nothing),
        ("windows", LuauType::U64, LuauType::Text),
    ]);
    assert!(
        types.contains("price: (number | u64) -> (nil | string),"),
        "{types}"
    );
    let several = |second| LuauType::Several(vec![LuauType::Number, second]);
    let types = types_of_price([
        ("linux", LuauType::Text, several(LuauType::Text)),
        ("windows", LuauType::Text, several(LuauType::Boolean)),
    ]);
    assert!(
        types.contains("price: (string) -> (number, boolean | string),"),
        "{types}"
    );
    let types = types_of_price([
        ("linux", LuauType::Text, several(LuauType::Text)),
        ("windows", LuauType::Text, LuauType::Number),
    ]);
    assert!(types.contains("price: (string) -> ...any,"), "{types}");
    let types = types_of_price([
        ("linux", optional(LuauType::I64), optional(LuauType::I64)),
        ("windows", optional(LuauType::Number), LuauType::Number),
    ]);
    assert!(
        types.contains("price: (number?) -> (number | i64?),"),
        "{types}"
    );
    let types = types_of_price([
        ("linux", optional(LuauType::U64), LuauType::Text),
        ("windows", LuauType::Text, LuauType::Number),
    ]);
    assert!(
        types.contains("price: ((string) -> number) & (((number | u64)?) -> string),"),
        "{types}"
    );
}

/// `price(nil)` fits both signatures, and Luau takes the first one. So each has to give what the other one does.
#[test]
fn what_is_nil_on_several_systems_has_the_results_of_all() {
    let types = types_of_price([
        ("linux", optional(LuauType::Number), LuauType::Number),
        ("windows", optional(LuauType::Text), LuauType::Text),
    ]);
    assert!(
        types.contains(
            "price: ((number?) -> (number | string)) & ((string?) -> (number | string)),"
        ),
        "{types}"
    );
    let several = LuauType::Several(vec![LuauType::Text, LuauType::Text]);
    let types = types_of_price([
        ("linux", optional(LuauType::Text), several),
        ("windows", LuauType::Text, LuauType::Text),
    ]);
    assert!(
        types.contains("price: ((string) -> ...any) & ((string?) -> ...any),"),
        "{types}"
    );
}

/// `price("pears")` fits both signatures if what is behind it can be left out.
#[test]
fn an_optional_argument_on_one_system_can_be_left_out() {
    let price = |second| {
        types_of_price_with_parameters([
            ("linux", vec![LuauType::Text, second], LuauType::Number),
            ("windows", vec![LuauType::Text], LuauType::Text),
        ])
    };
    let types = price(optional(LuauType::Number));
    assert!(
        types.contains(
            "price: ((string) -> (string | number)) & ((string, number?) -> (string | number)),"
        ),
        "{types}"
    );
    let types = price(LuauType::Number);
    assert!(
        types.contains("price: ((string) -> string) & ((string, number) -> number),"),
        "{types}"
    );
}

#[test]
fn the_functions_of_a_module_are_no_methods_of_a_type_on_another_system() {
    let on_linux = plan_with_types("linux", &[("shop::open", "shop::Handle", "::Handle")]);
    let on_windows = plan("windows", &["shop::Handle"], &["shop::Handle::list"]);
    let types = Plan::merge([on_linux, on_windows]).unwrap().luau_types();
    let (of_type, of_module) = types.split_once("\nreturn ").unwrap();
    assert!(!of_type.contains("list"), "{types}");
    assert!(of_module.contains("        list: () -> (),"), "{types}");
}

#[test]
fn a_method_says_where_a_value_does_not_have_it() {
    let handle = ("shop::open", "shop::Handle", "::Handle");
    let on_linux = plan_with_types(
        "linux",
        &[handle, ("shop::Handle::copy", handle.1, handle.2)],
    );
    let on_windows = plan_with_types("windows", &[handle]);
    let types = Plan::merge([on_linux, on_windows]).unwrap().luau_types();
    let methods =
        "HandleFunctions = {\n    --- Scripts only get it on linux.\n    copy: () -> Handle,\n}";
    assert!(types.contains(methods), "{types}");
}

#[test]
fn a_type_with_other_parameters_on_another_system_is_refused() {
    let functions = [("shop::open", "shop::Handle", "::Handle")];
    let on_linux = plan_with_types("linux", &functions);
    let mut on_windows = plan_with_types("windows", &functions);
    for of in on_windows.each_held_type_mut() {
        of.parameters = vec!["T".to_owned()];
    }
    let error = Plan::merge([on_linux, on_windows]).err();
    assert_eq!(
        error.as_deref(),
        Some("`shop::Handle` does not have the same type parameters on all systems")
    );
}

/// Each system can have a function of its own, whose author chooses the names.
#[test]
fn a_type_parameter_can_have_another_name_on_another_system() {
    let chosen = |name: &str| LuauType::Chosen(name.to_owned());
    let types = types_of_price([
        ("linux", chosen("T"), optional(chosen("T"))),
        ("windows", chosen("U"), chosen("U")),
    ]);
    assert!(
        types.contains("price: <T>(T & item) -> (T? | T),"),
        "{types}"
    );
    // On Windows, the caller chooses something else than on Linux.
    let types = types_of_price_with_parameters([
        ("linux", vec![chosen("T"), LuauType::Text], chosen("T")),
        ("windows", vec![LuauType::Text, chosen("U")], chosen("U")),
    ]);
    assert!(
        types.contains(
            "price: (<U>(string, U & item) -> (U | any)) & (<T>(T & item, string) -> (any | T)),"
        ),
        "{types}"
    );
    let types = types_of_price_with_parameters([
        ("linux", vec![chosen("A"), chosen("B")], chosen("B")),
        ("windows", vec![chosen("T"), chosen("T")], LuauType::Number),
    ]);
    assert!(
        types.contains("price: (<A, B>(A & item, B & item) -> (B | number)) & (<T>(T & item, T & item) -> (T | number)),"),
        "{types}"
    );
}

/// As from two modules of the crate, one for each system.
#[test]
fn what_a_loop_gives_can_have_another_name_on_another_system() {
    let on = |os: &str, name: &str| {
        let mut plan = plan_with_types(os, &[("shop::open", "shop::Rows", "::Rows")]);
        for of in plan.each_held_type_mut() {
            of.parameters = vec![name.to_owned()];
            of.definitions = BTreeMap::from([(
                Definition {
                    crate_name: "shop".to_owned(),
                    crate_id: None,
                    path: "::Rows".to_owned(),
                },
                of.definitions.values().flatten().cloned().collect(),
            )]);
        }
        plan.items.push(Item {
            path: "shop::Rows".to_owned(),
            kind: "struct",
            documentation: String::new(),
            systems: plan.systems.clone(),
            answer: Answer::Offered(Offer::Table(Some(loop_over(LuauType::Chosen(
                name.to_owned(),
            ))))),
            missing: Vec::new(),
            origin: Origin::default(),
        });
        plan
    };
    let types = Plan::merge([on("linux", "T"), on("windows", "U")])
        .unwrap()
        .luau_types();
    assert!(types.contains("__iter: (Rows<T>) -> () -> T?,"), "{types}");
}

fn loop_over(luau: LuauType) -> Loop {
    Loop::Offered(Box::new(Binding {
        is_async: false,
        parameters: Vec::new(),
        result: Type {
            rust: "_".to_owned(),
            luau,
        },
        error: None,
        source: "WITH_LOOP".to_owned(),
        native: None,
    }))
}

/// As when all functions of the type are for Linux only, but another function gives it on Windows too.
#[test]
fn a_type_can_have_its_loop_on_one_system_only() {
    let open = ("shop::open", "shop::Handle", "::Handle");
    let mut on_linux = plan_with_types("linux", &[open]);
    on_linux.items.push(Item {
        path: "shop::Handle".to_owned(),
        kind: "struct",
        documentation: String::new(),
        systems: on_linux.systems.clone(),
        answer: Answer::Offered(Offer::Table(Some(loop_over(LuauType::Number)))),
        missing: Vec::new(),
        origin: Origin::default(),
    });
    let on_windows = plan_with_types("windows", &[open]);
    let bindings = Plan::merge([on_linux, on_windows]).unwrap().bindings();
    assert!(
        bindings.contains("  methods_of: ::std::option::Option::Some(WITH_LOOP),"),
        "{bindings}"
    );
}

#[test]
fn a_type_parameter_is_not_printed_with_the_name_of_something_else() {
    let chosen = |name: &str| LuauType::Chosen(name.to_owned());
    let mut plan = plan_with_types("linux", &[("shop::price", "shop::Value", "::Value")]);
    let Answer::Offered(Offer::Function(bindings)) = &mut plan.items[0].answer else {
        unreachable!()
    };
    // `Value_` would be free for `Value`, if the function did not have it already.
    let parameters = ["Value", "Value_", "item", "string"].map(|name| Parameter {
        name: None,
        of: Type {
            rust: "_".to_owned(),
            luau: chosen(name),
        },
    });
    bindings[0].parameters = parameters.to_vec();
    let types = plan.luau_types();
    assert!(
        types.contains(
            "price: <Value_, Value__, item_, string_>(Value_ & item, Value__ & item, item_ & item, string_ & item) -> Value,"
        ),
        "{types}"
    );
}

/// As with `impl<A> Stock<A>` for a `struct Stock<T>`, and a method with parameters of its own with those names.
#[test]
fn a_method_keeps_its_own_type_parameters_apart_from_those_of_the_type() {
    let chosen = |name: &str| LuauType::Chosen(name.to_owned());
    let mut plan = plan_with_types("linux", &[("shop::Stock::mix", "shop::Stock", "::Stock")]);
    for of in plan.each_held_type_mut() {
        of.parameters = vec!["T".to_owned()];
        // Only a type of the crate itself has its methods in the file.
        let (mut definition, systems) = of.definitions.pop_first().unwrap();
        definition.crate_name = "shop".to_owned();
        of.definitions.insert(definition, systems);
    }
    let Answer::Offered(Offer::Function(bindings)) = &mut plan.items[0].answer else {
        unreachable!()
    };
    let LuauType::Held(of, choices) = &mut bindings[0].result.luau else {
        unreachable!()
    };
    choices.push(chosen("A"));
    let itself = LuauType::Held(of.clone(), vec![chosen("A")]);
    let parameters = [itself, chosen("T"), chosen("T_")].map(|luau| Parameter {
        name: None,
        of: Type {
            rust: "_".to_owned(),
            luau,
        },
    });
    bindings[0].parameters = parameters.to_vec();
    let types = plan.luau_types();
    let method = "mix: <T__, T_>(Stock<T>, T__ & item, T_ & item) -> Stock<T>,";
    assert!(types.contains(method), "{types}");
}

#[test]
fn a_module_keeps_its_modules_where_its_path_is_a_type_with_parameters_elsewhere() {
    let mut on_linux = plan_with_types("linux", &[("shop::open", "shop::Handle", "::Handle")]);
    for of in on_linux.each_held_type_mut() {
        of.parameters = vec!["T".to_owned()];
    }
    let on_windows = plan(
        "windows",
        &["shop::Handle", "shop::Handle::inner"],
        &["shop::Handle::inner::list"],
    );
    let types = Plan::merge([on_linux, on_windows]).unwrap().luau_types();
    let (of_type, of_crate) = types.split_once("\nreturn ").unwrap();
    assert!(!of_type.contains("list"), "{types}");
    assert!(of_crate.contains("            list: () -> (),"), "{types}");
}

#[test]
fn a_package_leaves_nothing_out_without_its_metadata() {
    assert_eq!(LeftOut::from_metadata(&json!(null)), Ok(LeftOut::default()));
    assert_eq!(LeftOut::from_metadata(&json!({})), Ok(LeftOut::default()));
}

#[test]
fn what_cannot_be_read_as_left_out_is_named() {
    for (metadata, named) in [
        (json!("shop::exit"), "`package.metadata.module-bindgen`"),
        (json!({"function-left-out": {}}), "`function-left-out`"),
        (
            json!({"loops-left-out": ["shop::Basket"]}),
            "loops-left-out` is not a table",
        ),
        (
            json!({"functions-left-out": {"shop::exit": true}}),
            "\"shop::exit\"",
        ),
        (
            json!({"functions-left-out": {"shop::exit": " "}}),
            "\"shop::exit\"",
        ),
        (
            json!({"loops-left-out": {"shop::Basket": "one\ntwo"}}),
            "\"shop::Basket\"",
        ),
        (
            json!({"functions-left-out": {"shop::exit": {"only-on": ["linux"]}}}),
            "\"shop::exit\"` needs a reason",
        ),
        (
            json!({"functions-left-out": {"shop::exit": {"reason": "no", "only": []}}}),
            "\"shop::exit\"` cannot have `only`",
        ),
        (
            json!({"functions-left-out": {"shop::exit": {"reason": "no", "only-on": []}}}),
            "\"shop::exit\"` needs `only-on`",
        ),
        (
            json!({"functions-left-out": {"shop::exit": {"reason": "no", "only-on": "linux"}}}),
            "\"shop::exit\"` needs `only-on`",
        ),
        (
            json!({"loops-left-out": {"shop::Basket": {"reason": "no", "only-on": [1]}}}),
            "\"shop::Basket\"` needs `only-on`",
        ),
    ] {
        let error = LeftOut::from_metadata(&metadata).unwrap_err();
        assert!(error.contains(named), "{error}");
    }
}

/// Of the crate `shop` on a system, with these functions.
fn system_plan(os: &str, functions: &[&str]) -> SystemPlan {
    let mut plan = plan(os, &[], functions);
    for item in &mut plan.items {
        item.origin.paths = vec![item.path.clone()];
        item.origin.function = Some(item.path.clone());
        let Answer::Offered(Offer::Function(bindings)) = &mut item.answer else {
            unreachable!()
        };
        bindings[0].native = Some(Ok(bindings[0].source.clone()));
    }
    SystemPlan(plan)
}

fn leaving_out(functions: serde_json::Value) -> LeftOut {
    LeftOut::from_metadata(&json!({"functions-left-out": functions})).unwrap()
}

/// On a system of each of these, all of which have `shop::exit`.
fn merged_without_exit(only_on: &str) -> Result<NativePlan, String> {
    let plans = ["linux", "windows"].map(|os| system_plan(os, &["shop::exit"]));
    let exit = json!({"reason": "no", "only-on": [only_on, "windows"]});
    NativePlan::merge(plans, &leaving_out(json!({"shop::exit": exit})))
}

#[test]
fn only_on_names_an_os_a_processor_or_both() {
    let arch = plan("linux", &[], &[]).systems.pop_first().unwrap().arch;
    for name in ["linux", &arch, &format!("linux with {arch}")] {
        let module = merged_without_exit(name).unwrap();
        assert_eq!(module.offered_functions(), 0, "{name}");
    }
    for name in ["lunix", "linux with sparc", "windows with linux"] {
        let error = merged_without_exit(name).err().unwrap();
        assert!(error.starts_with("`shop::exit` is on linux too"), "{error}");
    }
}

#[test]
fn an_entry_for_other_systems_than_those_of_the_module_is_fine_if_nothing_is_there() {
    let entry = json!({"shop::drive": {"reason": "no", "only-on": ["windows"]}});
    let merged = |function: &str| {
        let plans = [system_plan("linux", &[function])];
        NativePlan::merge(plans, &leaving_out(entry.clone()))
    };
    assert_eq!(merged("shop::exit").unwrap().offered_functions(), 1);
    let error = merged("shop::drive").err().unwrap();
    assert!(
        error.contains("which its `only-on` does not name"),
        "{error}"
    );
}

#[test]
fn every_doubt_about_every_entry_is_named_at_once() {
    let plans = [
        system_plan("linux", &["shop::end"]),
        system_plan("windows", &["shop::abort"]),
    ];
    let left_out = leaving_out(json!({
        "shop::abort": {"reason": "no", "only-on": ["linux"]},
        "shop::end": "no",
        "shop::quit": {"reason": "no", "only-on": ["linux"]},
    }));
    let error = NativePlan::merge(plans, &left_out).err().unwrap();
    assert_eq!(
        error.lines().collect::<Vec<_>>(),
        [
            "there is no function `shop::abort` to leave out on linux: say with `only-on` which systems have it, and add an entry for its path there if it has another",
            "`shop::abort` is on windows too, which its `only-on` does not name",
            "there is no function `shop::end` to leave out on windows: say with `only-on` which systems have it, and add an entry for its path there if it has another",
            "there is no function `shop::quit` to leave out: `module-bindgen CRATE` prints the paths",
        ]
    );
}
