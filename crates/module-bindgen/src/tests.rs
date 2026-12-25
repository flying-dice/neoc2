use crate::plan::{Answer, Item, LUAU_KEYWORDS, Offer};

#[test]
fn luau_takes_some_names_after_a_dot() {
    let is_luau_name = |path: &str| {
        let item = Item {
            path: path.to_owned(),
            kind: "field",
            documentation: String::new(),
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
