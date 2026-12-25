use crate::plan::{
    Answer, Binding, CodeSource, Item, LUAU_KEYWORDS, LuauType, Offer, Plan, System, Systems, Type,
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
            parameters: Vec::new(),
            result: nothing.clone(),
            error: None,
            source: format!("::{path}"),
        }])
    };
    let modules = modules.iter().map(|path| (*path, Offer::Table));
    let functions = functions.iter().map(|path| (*path, function(path)));
    let items = modules.chain(functions).map(|(path, offer)| Item {
        path: path.to_owned(),
        kind: "item",
        documentation: String::new(),
        systems: systems.clone(),
        answer: Answer::Offered(offer),
    });
    Plan {
        crate_name: "shop".to_owned(),
        items: items.collect(),
        systems: systems.clone(),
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
            answer: Answer::Offered(Offer::Table),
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
