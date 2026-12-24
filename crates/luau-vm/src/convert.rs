//! Turns Luau source into source that LuaJIT reads. Only for the trial of LuaJIT.
//!
//! darklua does the syntax: types, `continue`, `+=`, `if` expressions, texts with `{}` and attributes. What it leaves alone is
//! here: `//`, a `for` loop straight over a table, and `prelude.lua` with the functions of Luau's library that LuaJIT lacks.

use std::str;

use darklua_core::{
    Configuration, GeneratorParameters, Options, Resources,
    nodes::{BinaryOperator, Block, Expression, FunctionCall, GenericForStatement, Prefix},
    process::{DefaultVisitor, NodeProcessor, NodeVisitor},
    rules::{
        Context, ConvertLuauNumber, RemoveAttribute, RemoveCompoundAssignment, RemoveContinue,
        RemoveIfExpression, RemoveInterpolatedString, RemoveTypes, Rule, RuleConfiguration,
        RuleConfigurationError, RuleMetadata, RuleProcessResult, RuleProperties,
    },
};

/// Runs once in each VM, before any script.
pub(crate) const PRELUDE: &[u8] = include_bytes!("prelude.lua");

/// The source as it is if darklua cannot read it, so that LuaJIT says what is wrong.
pub(crate) fn to_luajit(source: &[u8]) -> Vec<u8> {
    str::from_utf8(source)
        .ok()
        .and_then(convert)
        .map_or_else(|| source.to_owned(), String::into_bytes)
}

/// Whether a `for` may loop straight over a table. LuaJIT reads that too, and fails only when it runs.
///
/// It looks at each word `in`, also in texts and comments. There it can only be wrong by converting for nothing.
pub(crate) fn may_loop_over_table(source: &[u8]) -> bool {
    let mut words = source
        .split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
        .filter(|word| !word.is_empty());
    while words.any(|word| word == b"in") {
        if !matches!(words.next(), Some(b"pairs" | b"ipairs" | b"next")) {
            return true;
        }
    }
    false
}

fn convert(source: &str) -> Option<String> {
    const FILE: &str = "script.luau";
    let rules: [Box<dyn Rule>; 8] = [
        Box::new(RemoveTypes::default()),
        Box::new(RemoveCompoundAssignment::default()),
        Box::new(CallPrelude::default()),
        Box::new(RemoveContinue::default()),
        Box::new(RemoveIfExpression::default()),
        Box::new(RemoveInterpolatedString::default()),
        Box::new(ConvertLuauNumber::default()),
        Box::new(RemoveAttribute::default()),
    ];
    let configuration = rules.into_iter().fold(
        Configuration::empty().with_generator(GeneratorParameters::RetainLines),
        Configuration::with_rule,
    );
    let resources = Resources::from_memory();
    resources.write(FILE, source).ok()?;
    let options = Options::new(FILE).with_configuration(configuration);
    darklua_core::process(&resources, options)
        .ok()?
        .result()
        .ok()?;
    resources.get(FILE).ok()
}

/// Makes `for k, v in t do` into `for k, v in __iterate(t) do`, unless it calls `pairs`, `ipairs` or `next`, and `a // b` into
/// `__floor_divide(a, b)`. darklua would make that `math.floor(a / b)`, which is wrong for a `u64` or `i64`.
#[derive(Debug, Default)]
struct CallPrelude(RuleMetadata);

impl NodeProcessor for CallPrelude {
    fn process_expression(&mut self, expression: &mut Expression) {
        if let Expression::Binary(binary) = expression
            && binary.operator() == BinaryOperator::DoubleSlash
        {
            *expression = FunctionCall::from_name("__floor_divide")
                .with_argument(binary.left().clone())
                .with_argument(binary.right().clone())
                .into();
        }
    }

    fn process_generic_for_statement(&mut self, statement: &mut GenericForStatement) {
        let expressions = statement.mutate_expressions();
        let known = match &expressions[..] {
            [Expression::Call(call)] => matches!(
                call.get_prefix(),
                Prefix::Identifier(name) if ["pairs", "ipairs"].contains(&name.get_name().as_str())
            ),
            [Expression::Identifier(name), ..] => name.get_name() == "next",
            _ => false,
        };
        if !known {
            let call = expressions
                .drain(..)
                .fold(FunctionCall::from_name("__iterate"), |call, argument| {
                    call.with_argument(argument)
                });
            expressions.push(call.into());
        }
    }
}

impl Rule for CallPrelude {
    fn process(&self, block: &mut Block, _: &Context) -> RuleProcessResult {
        DefaultVisitor::visit_block(block, &mut Self::default());
        Ok(())
    }
}

impl RuleConfiguration for CallPrelude {
    fn configure(&mut self, _: RuleProperties) -> Result<(), RuleConfigurationError> {
        Ok(())
    }

    fn get_name(&self) -> &'static str {
        "call_prelude"
    }

    fn serialize_to_properties(&self) -> RuleProperties {
        RuleProperties::new()
    }

    fn set_metadata(&mut self, metadata: RuleMetadata) {
        self.0 = metadata;
    }

    fn metadata(&self) -> &RuleMetadata {
        &self.0
    }
}
