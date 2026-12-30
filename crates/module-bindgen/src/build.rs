//! Has rustc build the bindings together, down to machine code. Only that shows whether a path works in Rust
//! source, whether a `const { assert!(..) }` holds, whether `luau-vm` takes the binding, and whether all of
//! them can be in one program.

use std::{collections::BTreeMap, error::Error};

use rustc_hir::def_id::DefPathHash;

use crate::{
    bindings::{LINT_ATTRIBUTE, adding_method, nest_native},
    plan::{Answer, Binding, Item, LuauType, Needs, NotNative, Offer},
    rustc::Rustc,
    source::{Alternatives, Host, native_module_without_calls},
};

/// For each call the binding that rustc accepts, or what it says against the last one. With `native_host`, rustc also builds the
/// sources for a native module, and each binding that it refuses there says so.
pub fn build(
    rustc: &Rustc<'_>,
    crates: &str,
    calls: Vec<Alternatives>,
    native_host: Option<Host>,
) -> Result<Vec<Result<Binding, String>>, Box<dyn Error>> {
    let builder = Builder {
        rustc,
        preamble: format!("{LINT_ATTRIBUTE}\n{crates}\n"),
        to_build: BindingToBuild::of,
    };
    builder.check_without_calls(BindingToBuild::new("|| {}", false, None))?;
    let mut calls: Vec<_> = calls.into_iter().map(Ok).collect();
    builder.settle(&[], &mut calls)?;
    if let Some(host) = native_host {
        let mut builder = Builder {
            to_build: BindingToBuild::of_native,
            ..builder
        };
        builder.check_native_module(host)?;
        builder.settle_native(&mut calls)?;
    }
    let bindings = calls.into_iter().map(|call| call.map(|call| call.best));
    Ok(bindings.collect())
}

/// The bindings of a function that a native module can have, with their sources for it.
pub fn native_bindings(bindings: &[Binding]) -> Vec<Binding> {
    let with_native = bindings.iter().filter_map(|binding| {
        let source = binding.native.as_ref()?.as_ref().ok()?;
        Some(Binding {
            source: source.clone(),
            ..binding.clone()
        })
    });
    with_native.collect()
}

/// A native module has one function for a name, with an `Either` of the sources of its signatures. So rustc builds that too,
/// for each function with several. Where it refuses one, it builds what is left without the signatures that have
/// [what a script chooses](against_chosen), then without those that give the [values of pairs in each other](against_nested), and then without all that have
/// [several results, or an optional 64-bit integer](against_newer), so that these take no signature from a function. Where it
/// refuses that too, no signature of the function can be in the native module.
///
/// `neoc-module` has no `Either` with objects, so where a signature has one, the function first
/// [gives up some](refuse_beside_objects), of which those with an [object among several results](against_object_result) are the first.
pub fn build_native_functions(
    rustc: &Rustc<'_>,
    crates: &str,
    items: &mut [Item],
) -> Result<(), Box<dyn Error>> {
    let builder = Builder {
        rustc,
        preamble: format!("{LINT_ATTRIBUTE}\n{crates}\n"),
        to_build: BindingToBuild::of_native,
    };
    let (functions, mut attempts): (Vec<_>, Vec<_>) = combine_signatures(items).into_iter().unzip();
    builder.settle(&[], &mut attempts)?;
    for (function, attempt) in functions.into_iter().zip(attempts) {
        function.take_outcome(items, attempt);
    }
    Ok(())
}

/// A function whose signatures rustc is to build together.
struct Combined {
    /// Where its item is.
    place: usize,
    /// For each smaller set of signatures that rustc can also build, in turn, why the others are not in it.
    steps: Vec<Against>,
}

/// Why a signature is not beside others, if it is one to leave out.
type Against = fn(&Binding) -> Option<NotNative>;

impl Combined {
    /// Takes from the function what rustc has refused.
    fn take_outcome(self, items: &mut [Item], attempt: Attempt) {
        let Some(bindings) = bindings_of(&mut items[self.place]) else {
            return;
        };
        match attempt {
            Err(message) => {
                let against = refused_by_rustc(&message);
                refuse_native(bindings, |_| Some(against.clone()));
            }
            Ok(function) => {
                // rustc has refused all before the step that it accepted, if it took one.
                let taken = self.steps.len() - function.otherwise.len();
                if let Some(&against) = self.steps[..taken].last() {
                    refuse_native(bindings, against);
                }
            }
        }
    }
}

fn bindings_of(item: &mut Item) -> Option<&mut Vec<Binding>> {
    match &mut item.answer {
        Answer::Offered(Offer::Function(bindings)) => Some(bindings),
        _ => None,
    }
}

/// What rustc is to build for each function with several signatures. What cannot be beside an object goes here already.
fn combine_signatures(items: &mut [Item]) -> Vec<(Combined, Attempt)> {
    let mut all = Vec::new();
    for (place, item) in items.iter_mut().enumerate() {
        let Some(bindings) = bindings_of(item) else {
            continue;
        };
        let mut native = native_bindings(bindings);
        if native.len() > 1 && native.iter().any(has_object) {
            native = refuse_beside_objects(bindings, &native);
        }
        let [_, _, ..] = &native[..] else {
            continue;
        };
        let mut steps = Vec::new();
        let mut otherwise = Vec::new();
        let mut fewest = native.len();
        for against in [against_chosen, against_nested, against_newer] {
            let left = left_without(&native, against);
            if !left.is_empty() && left.len() < fewest {
                fewest = left.len();
                steps.push(against as Against);
                otherwise.push(together(&left));
            }
        }
        let attempt = Ok(Alternatives {
            function: None,
            loops_over: None,
            best: together(&native),
            otherwise,
        });
        all.push((Combined { place, steps }, attempt));
    }
    all
}

/// Those that `against` has no reason for.
fn left_without(
    native: &[Binding],
    against: impl Fn(&Binding) -> Option<NotNative>,
) -> Vec<Binding> {
    let left = native.iter().filter(|one| against(one).is_none());
    left.cloned().collect()
}

fn together(of: &[Binding]) -> Binding {
    Binding {
        source: nest_native(of),
        ..of[0].clone()
    }
}

/// For several signatures of which one has an object. rustc would say less clearly that they cannot be together. Gives those that are
/// left, which are one, or several without objects.
///
/// The newer ones go first, and what is left is then judged as if they had never been there, so that they take no other signature.
/// Those that give an object that can be missing only go if that is not enough. Those with an object among several results are the
/// newest, so each step gives them up.
fn refuse_beside_objects(bindings: &mut [Binding], native: &[Binding]) -> Vec<Binding> {
    let against_optional: fn(&_) -> _ =
        |one| against_newer(one).or_else(|| against_optional_object(one));
    let nothing: Against = |_| None;
    for step in [
        nothing,
        against_chosen,
        against_nested,
        against_newer,
        against_optional,
    ] {
        let against = |one: &Binding| step(one).or_else(|| against_object_result(one));
        let left = left_without(native, against);
        if left.len() == 1 || (!left.is_empty() && !left.iter().any(has_object)) {
            refuse_native(bindings, against);
            return left;
        }
    }
    let reason = "a native module cannot have several signatures with objects";
    let against = NotNative::needing(Needs::Objects, reason);
    refuse_native(bindings, |_| Some(against.clone()));
    Vec::new()
}

fn has_object(binding: &Binding) -> bool {
    binding.types().any(|of| !of.luau.held().is_empty())
}

/// Why a signature can be the one that an `Either` cannot combine with others, although it could be in a native module
/// alone: it has what a script chooses, an object with a type parameter, several results, or a 64-bit integer that can be
/// missing. Native modules had the other kinds before these.
fn against_newer(binding: &Binding) -> Option<NotNative> {
    against_chosen(binding)
        .or_else(|| against_results(binding, 2))
        .or_else(|| against_optional_large(binding))
}

/// Why a signature with the values of pairs in each other is left out before the others that [`against_newer`] has a
/// reason for: only these are more than 2, and native modules had pairs before them.
fn against_nested(binding: &Binding) -> Option<NotNative> {
    against_chosen(binding).or_else(|| against_results(binding, 3))
}

/// Why a signature with what a script chooses, or with an object that holds some, is left out before all others: native modules had
/// pairs, also in each other, before these.
fn against_chosen(binding: &Binding) -> Option<NotNative> {
    if binding.types().any(|of| is_item(&of.luau)) {
        let reason = "a native module cannot have what a script chooses beside the other signatures of this function";
        return Some(NotNative::needing(Needs::AnyValue, reason));
    }
    let has_parameters = |of: &LuauType| of.held().iter().any(|of| !of.parameters.is_empty());
    if binding.types().any(|of| has_parameters(&of.luau)) {
        let reason = "a native module cannot have an object of a type with a type parameter beside the other signatures of this function";
        return Some(NotNative::needing(Needs::Objects, reason));
    }
    None
}

/// The reason against a signature that has at least `fewest` results.
fn against_results(binding: &Binding, fewest: usize) -> Option<NotNative> {
    let result = match &binding.result.luau {
        LuauType::Optional(inside) => inside,
        other => other,
    };
    let has_them = matches!(result, LuauType::Several(all) if all.len() >= fewest);
    has_them.then(|| {
        let reason = "a native module cannot have several results beside the other signatures of this function";
        NotNative::needing(Needs::SeveralResults, reason)
    })
}

/// Why a signature with an object among several results is left out before all others: native modules had none of these.
fn against_object_result(binding: &Binding) -> Option<NotNative> {
    let result = match &binding.result.luau {
        LuauType::Optional(inside) => inside,
        other => other,
    };
    let has_one =
        matches!(result, LuauType::Several(all) if all.iter().any(|one| !one.held().is_empty()));
    has_one.then(|| {
        let reason = "a native module cannot have an object among several results beside the other signatures of this function";
        NotNative::needing(Needs::Objects, reason)
    })
}

fn against_optional_large(binding: &Binding) -> Option<NotNative> {
    let is_optional_large = |of: &LuauType| matches!(of, LuauType::Optional(inside) if matches!(**inside, LuauType::U64 | LuauType::I64));
    let has_optional_large = binding.types().any(|of| is_optional_large(&of.luau));
    has_optional_large.then(|| {
        NotNative::new(
            "a native module cannot have a 64-bit integer in an `Option` beside the other signatures of this function",
        )
    })
}

/// Whether a value is an item itself, and not only an object that holds some.
fn is_item(of: &LuauType) -> bool {
    match of {
        LuauType::Chosen(_) | LuauType::Any => true,
        LuauType::Optional(inside) => is_item(inside),
        LuauType::Several(all) => all.iter().any(is_item),
        _ => false,
    }
}

fn against_optional_object(binding: &Binding) -> Option<NotNative> {
    let gives_one = matches!(&binding.result.luau, LuauType::Optional(inside) if matches!(**inside, LuauType::Held(..)));
    gives_one.then(|| {
        let reason = "a native module cannot have an object in an `Option` beside the other signatures of this function";
        NotNative::needing(Needs::Objects, reason)
    })
}

/// Takes from a function each signature that the native module could have had and that `against` has a reason for. The
/// others keep their own reason.
fn refuse_native(bindings: &mut [Binding], against: impl Fn(&Binding) -> Option<NotNative>) {
    let built = bindings
        .iter_mut()
        .filter(|binding| matches!(binding.native, Some(Ok(_))));
    for binding in built {
        if let Some(against) = against(binding) {
            binding.native = Some(Err(against));
        }
    }
}

fn refused_by_rustc(message: &str) -> NotNative {
    NotNative::new(format!("rustc refuses it: {message}"))
}

/// What is left to try for a call, or what rustc says against the last binding.
type Attempt = Result<Alternatives, String>;

/// A binding for a build, in which rustc can still refuse it.
#[derive(Clone)]
struct BindingToBuild {
    /// What gives it to `vm`, or makes it.
    expression: String,
    /// The function that it calls, if any.
    function: Option<DefPathHash>,
}

impl BindingToBuild {
    fn new(source: &str, is_async: bool, function: Option<DefPathHash>) -> Self {
        let offer = if is_async { "offer_async" } else { "offer" };
        Self {
            expression: format!("vm.{offer}(c\"\", {source})"),
            function,
        }
    }

    /// The source of the call is the one for a native module.
    fn of_native(call: &Alternatives) -> Self {
        let source = &call.best.source;
        let expression = match &call.loops_over {
            // As a function pointer, rustc builds the closure, and so checks all that `iterable` asks for.
            Some(held) => format!(
                "(|methods: ::neoc_module::Methods<{held}>| {{ let _ = methods.iterable({source}); }}) as fn(_)"
            ),
            None => {
                let method = adding_method(call.best.is_async);
                format!("::neoc_module::Module::new().{method}(\"\", {source})")
            }
        };
        Self {
            expression,
            function: call.function,
        }
    }

    fn of(call: &Alternatives) -> Self {
        let source = &call.best.source;
        if call.function.is_some() {
            return Self::new(source, call.best.is_async, call.function);
        }
        Self {
            expression: source.clone(),
            function: None,
        }
    }
}

struct Builder<'a> {
    rustc: &'a Rustc<'a>,
    /// What comes before the bindings, in lines of its own.
    preamble: String,
    /// What makes of a call what rustc is to build.
    to_build: fn(&Alternatives) -> BindingToBuild,
}

struct BindingError {
    /// Where in the build the binding is that it is about, if rustc says it.
    place: Option<usize>,
    message: String,
}

impl Builder<'_> {
    /// Fails for what rustc says against a binding without any call, which none of the calls can be the reason for.
    fn check_without_calls(&self, binding: BindingToBuild) -> Result<(), Box<dyn Error>> {
        match self.errors(&[binding])?.into_iter().next() {
            Some(error) => Err(error.message.into()),
            None => Ok(()),
        }
    }

    /// Fails if `neoc-module` lacks what the sources for a native module use. From then on, each build of one has the type
    /// that objects are of, for any value. Which types the library has is only known once rustc has settled the calls, and
    /// [`NativePlan::build_source`](crate::NativePlan) builds it with those.
    fn check_native_module(&mut self, host: Host) -> Result<(), Box<dyn Error>> {
        let without_calls = || BindingToBuild {
            expression: native_module_without_calls(host),
            function: None,
        };
        self.check_without_calls(without_calls())?;
        let held = host.held("T");
        self.preamble += &format!(
            "struct {held}(T);\n\
             impl<T: 'static> ::neoc_module::ScriptObject for {held} {{ const NAME: &'static str = \"\"; }}\n"
        );
        self.preamble += &host.loop_over_wrapper();
        self.check_without_calls(without_calls())
    }

    /// Settles the sources for a native module of the calls that rustc has accepted.
    fn settle_native(&self, calls: &mut [Attempt]) -> Result<(), Box<dyn Error>> {
        let with_native = calls.iter().enumerate().filter_map(|(place, call)| {
            let call = call.as_ref().ok()?;
            let source = call.best.native.as_ref()?.as_ref().ok()?.clone();
            let native = Alternatives {
                function: call.function,
                loops_over: call.loops_over.clone(),
                best: Binding {
                    source,
                    ..call.best.clone()
                },
                otherwise: Vec::new(),
            };
            Some((place, Ok(native)))
        });
        let (places, mut natives): (Vec<_>, Vec<_>) = with_native.unzip();
        self.settle(&[], &mut natives)?;
        for (place, native) in places.into_iter().zip(natives) {
            if let (Err(message), Ok(call)) = (native, &mut calls[place]) {
                call.best.native = Some(Err(refused_by_rustc(&message)));
            }
        }
        Ok(())
    }

    /// Tries the bindings until rustc accepts all that are left, in one build with those that it has accepted
    /// before. What it refuses can hide other errors.
    fn settle(
        &self,
        accepted: &[BindingToBuild],
        calls: &mut [Attempt],
    ) -> Result<(), Box<dyn Error>> {
        loop {
            let all = 0..calls.len();
            let left: Vec<_> = all.filter(|&index| calls[index].is_ok()).collect();
            if left.is_empty() {
                return Ok(());
            }
            let errors = self.errors(&[accepted, &self.best_of(calls)].concat())?;
            let Some(first) = errors.first().map(|error| error.message.clone()) else {
                return Ok(());
            };
            let mut refused = BTreeMap::new();
            for error in errors {
                let in_left = error
                    .place
                    .and_then(|place| place.checked_sub(accepted.len()));
                if let Some(&index) = in_left.and_then(|place| left.get(place)) {
                    refused.entry(index).or_insert(error.message);
                }
            }
            if refused.is_empty() {
                let &[only] = &left[..] else {
                    return self.settle_by_halves(accepted, calls);
                };
                refused.insert(only, first);
            }
            for (index, message) in refused {
                refuse(&mut calls[index], message);
            }
        }
    }

    /// For an error from deep inside the crate, rustc does not say which binding leads there. To find one takes
    /// several builds, so seconds among hundreds of bindings, but few crates have any.
    ///
    /// Some bindings are only in the way of each other, such as two that bring the same label of an `asm!`.
    /// The later one is refused, because the second half is built with what is accepted of the first one.
    fn settle_by_halves(
        &self,
        accepted: &[BindingToBuild],
        calls: &mut [Attempt],
    ) -> Result<(), Box<dyn Error>> {
        let (one, other) = calls.split_at_mut(calls.len() / 2);
        self.settle(accepted, one)?;
        self.settle(&[accepted, &self.best_of(one)].concat(), other)
    }

    /// The bindings to try next, without the calls that have none left.
    fn best_of(&self, calls: &[Attempt]) -> Vec<BindingToBuild> {
        let left = calls.iter().flatten();
        left.map(self.to_build).collect()
    }

    fn errors(&self, bindings: &[BindingToBuild]) -> Result<Vec<BindingError>, Box<dyn Error>> {
        let offers = bindings.iter().enumerate().map(|(place, binding)| {
            format!(
                "pub fn offer_{place}(vm: &mut luau_vm::Vm) {{ let _ = {}; }}\n",
                binding.expression
            )
        });
        let source = self.preamble.clone() + &offers.collect::<String>();
        let functions: Vec<_> = bindings.iter().map(|binding| binding.function).collect();
        // After the preamble, each binding has one line.
        let preamble_lines = self.preamble.lines().count();
        let errors = self.rustc.build(source, &functions)?.into_iter();
        let errors = errors.map(|error| BindingError {
            place: error.line.and_then(|line| line.checked_sub(preamble_lines)),
            message: error.message,
        });
        Ok(errors.collect())
    }
}

/// Goes on to the alternative, or keeps what rustc says if there is none.
fn refuse(call: &mut Attempt, message: String) {
    if let Ok(call) = call
        && !call.otherwise.is_empty()
    {
        call.best = call.otherwise.remove(0);
    } else {
        *call = Err(message);
    }
}
