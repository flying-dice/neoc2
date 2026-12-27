//! The public names of a crate, as rustc has resolved them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rustc_data_structures::fx::FxIndexMap;
use rustc_hir::{
    Mutability, PrimTy,
    def::{DefKind, Res},
    def_id::{CrateNum, DefId},
};
use rustc_middle::{
    middle::{
        resolve::{ModChild, Reexport},
        stability::EvalResult,
    },
    ty::{
        self, GenericArgsRef, TyCtxt, TypingEnv,
        fast_reject::{SimplifiedType, TreatParams, simplify_type},
        print::with_no_trimmed_paths,
        util::CheckRegions,
    },
};
use rustc_span::{DUMMY_SP, Ident, Symbol, kw};
use rustc_trait_selection::traits::{ObligationCause, ObligationCtxt};

use crate::rustc::{short, solve};

/// A public item, under the best of its paths.
pub struct Named {
    pub target: Target,
    /// As Rust source has to write it.
    pub path: String,
    pub through: Through,
    /// Whether it is a table in Luau, with the names of what is inside.
    pub is_table: bool,
    /// Why scripts cannot use any of its paths.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Defined(DefId),
    /// rustc has no `DefId` for these.
    Primitive(PrimTy),
}

/// How the paths of an item lead to it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Through {
    ItsOwnNames,
    /// It is in the type of this alias. Only aliases lead there, or this one chooses its type parameters.
    Alias(DefId),
    /// It is in a type such as `[T]`.
    NoName,
}

/// The smallest path is the best one: one that scripts can use first, then the shortest, then the first in
/// the alphabet. This is our decision, since all of them lead to the item.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    /// Whether there is a `problem`. The fields are compared from the top, so a path without one comes first.
    has_problem: bool,
    length: usize,
    /// Without the `r#` of keywords, which would change the order.
    text: String,
    /// As Rust source has to write it, with `r#`.
    source: String,
    /// Why scripts cannot use it.
    problem: Option<String>,
}

impl Path {
    fn of_one_name(text: String, source: String) -> Self {
        Self {
            has_problem: false,
            length: 1,
            text,
            source,
            problem: None,
        }
    }

    /// The first problem is the one that counts.
    fn add_problem(&mut self, problem: impl FnOnce() -> Option<String>) {
        self.problem = self.problem.take().or_else(problem);
        self.has_problem = self.problem.is_some();
    }
}

/// All public items of a crate, in an order that only depends on the crate.
pub fn public_items(tcx: TyCtxt<'_>, krate: CrateNum, name: &str) -> Vec<Named> {
    // Our source names the crate first, so only those that it uses come before it.
    let others = tcx.postorder_cnums(()).iter().copied();
    let mut names = Names {
        tcx,
        krate,
        known_crates: others
            .take_while(|&other| other != krate)
            .chain([krate])
            .collect(),
        found: FxIndexMap::default(),
        types: HashSet::new(),
    };
    names.enter_modules(name);
    names.enter_types();
    names.enter_variants();
    names.enter_types_without_a_name();
    names.best()
}

/// Where Rust source finds each struct, enum and union: by its own path, or else by that of an alias.
pub fn paths_of_types(tcx: TyCtxt<'_>, items: &[Named]) -> HashMap<DefId, String> {
    let mut paths = HashMap::new();
    for named in items.iter().filter(|named| named.problem.is_none()) {
        let Target::Defined(id) = named.target else {
            continue;
        };
        match tcx.def_kind(id) {
            DefKind::Struct | DefKind::Enum | DefKind::Union => {
                paths.insert(id, named.path.clone());
            }
            // One with parameters is no path without its arguments.
            DefKind::TyAlias if tcx.generics_of(id).count() == 0 => {
                let of = tcx.type_of(id).instantiate_identity().skip_norm_wip();
                if let ty::Adt(definition, arguments) = *of.kind()
                    // Nor is an alias that chooses them a path for the type with others. The bindings only have the defaults.
                    && has_defaults(tcx, definition.did(), arguments)
                {
                    let path = || named.path.clone();
                    paths.entry(definition.did()).or_insert_with(path);
                }
            }
            _ => {}
        }
    }
    paths
}

/// Whether each parameter of a type is what it is by default.
fn has_defaults<'tcx>(tcx: TyCtxt<'tcx>, of: DefId, arguments: GenericArgsRef<'tcx>) -> bool {
    let parameters = &tcx.generics_of(of).own_params;
    parameters
        .iter()
        .zip(arguments)
        .all(|(parameter, argument)| {
            let default = parameter.default_value(tcx);
            default.is_some_and(|of| of.instantiate(tcx, arguments).skip_norm_wip() == argument)
        })
}

struct Names<'tcx> {
    tcx: TyCtxt<'tcx>,
    krate: CrateNum,
    known_crates: Vec<CrateNum>,
    /// What gets a line in the report: an item, once for each `Through`. The best of its paths comes first.
    found: FxIndexMap<(Target, Through), BTreeSet<Path>>,
    /// Those of them that are a type, or an alias that is a table.
    types: HashSet<Target>,
}

impl<'tcx> Names<'tcx> {
    /// Each module is entered once, by its best path, since scripts get it as one table. So a function in it that
    /// shares its name with a module or a type gets no path through another name of the module.
    fn enter_modules(&mut self, name: &str) {
        let root = self.krate.as_def_id();
        let source = Ident::with_dummy_span(Symbol::intern(name)).to_string();
        let path = Path::of_one_name(name.to_owned(), source);
        self.add(Target::Defined(root), path.clone(), Through::ItsOwnNames);
        let mut pending = BTreeMap::from([(path, root)]);
        let mut entered = HashSet::new();
        while let Some((path, module)) = pending.pop_first() {
            if !entered.insert(module) {
                continue;
            }
            for child in self.tcx.module_children(module) {
                let Some(item) = self.leads_to(child) else {
                    continue;
                };
                let mut path = self.inside(&path, child.ident, child.res.opt_def_id());
                if is_extern_crate(child) {
                    let problem =
                        "a compiled crate does not say whether its `extern crate` is hidden";
                    path.add_problem(|| Some(problem.to_owned()));
                } else if let Some(module) = child.res.module_like_def_id() {
                    pending.insert(path.clone(), module);
                }
                self.add(item, path, Through::ItsOwnNames);
            }
        }
    }

    /// The public item under this name, if nothing on the way to it is hidden.
    ///
    /// A compiled crate does not keep `#[doc(hidden)]` for an `extern crate` or an `extern` block. So the report
    /// says that of the crate, and of the functions in the block that would be offered.
    fn leads_to(&self, child: &ModChild) -> Option<Target> {
        let uses = child.reexport_chain.iter().filter_map(|used| used.id());
        let mut passed = uses.chain(child.res.opt_def_id());
        if !child.vis.is_public()
            || child.ident.name == kw::Underscore
            || passed.any(|id| self.tcx.is_doc_hidden(id))
        {
            return None;
        }
        match child.res {
            // It has the name of its type, which has a line.
            Res::Def(DefKind::Ctor(..), _) => None,
            Res::Def(_, id) => Some(Target::Defined(id)),
            Res::PrimTy(primitive) => Some(Target::Primitive(primitive)),
            _ => None,
        }
    }

    /// Like a module, each type is entered once, by its best path.
    fn enter_types(&mut self) {
        let named = self.found.iter();
        let named: Vec<_> = named
            .filter_map(|(&(item, _), paths)| {
                Some((item, self.type_of(item)?, paths.first()?.clone()))
            })
            .collect();
        for (item, (of, through), path) in named {
            self.types.insert(item);
            self.enter_type(of, &path, through);
        }
    }

    /// The type that is a table under the names of this item.
    fn type_of(&self, item: Target) -> Option<(SimplifiedType, Through)> {
        let id = match item {
            Target::Primitive(primitive) => {
                return Some((simplified(primitive), Through::ItsOwnNames));
            }
            Target::Defined(id) => id,
        };
        match self.tcx.def_kind(id) {
            DefKind::Struct | DefKind::Enum | DefKind::Union | DefKind::ForeignTy => {
                let of = self.tcx.type_of(id).instantiate_identity().skip_norm_wip();
                let of = simplify_type(self.tcx, of, TreatParams::AsRigid)?;
                Some((of, Through::ItsOwnNames))
            }
            DefKind::TyAlias => Some((self.known_as(id)?, Through::Alias(id))),
            _ => None,
        }
    }

    /// The type that only aliases lead to, or for which this one chooses type parameters. An alias from
    /// another crate than its type is none, or every crate with a `Result` of its own would list all
    /// functions of Rust's.
    fn known_as(&self, alias: DefId) -> Option<SimplifiedType> {
        let declared = self.tcx.type_of(alias).instantiate_identity();
        let env = TypingEnv::non_body_analysis(self.tcx, alias);
        // Nobody can use an alias on which rustc gives up.
        let normalized = solve(self.tcx, |_| {
            self.tcx.try_normalize_erasing_regions(env, declared)
        })?
        .ok()?;
        let chooses = |all| {
            self.tcx
                .uses_unique_generic_params(all, CheckRegions::No)
                .is_err()
        };
        let is_choice = matches!(normalized.kind(), ty::Adt(_, all) if chooses(all));
        let simplified = simplify_type(self.tcx, normalized, TreatParams::AsRigid)?;
        let id = simplified.def()?;
        // A trait has a name of its own, but `dyn Trait` has none. A name that is not in stable Rust counts too.
        // As of Rust 1.100, the only stable aliases for such a type choose its parameter, as `AtomicU8` does.
        let is_named =
            !matches!(simplified, SimplifiedType::Trait(_)) && self.has_a_name(Target::Defined(id));
        (id.krate == alias.krate && (is_choice || !is_named)).then_some(simplified)
    }

    fn has_a_name(&self, item: Target) -> bool {
        self.found.contains_key(&(item, Through::ItsOwnNames))
    }

    /// The fields of all variants. A `use` can give a variant a better path than its type has, or the only
    /// one.
    fn enter_variants(&mut self) {
        let found = self.found.iter();
        let variants: Vec<_> = found
            .filter_map(|(&(item, through), paths)| match item {
                Target::Defined(id) if self.tcx.def_kind(id) == DefKind::Variant => {
                    Some((id, paths.first()?.clone(), through))
                }
                _ => None,
            })
            .collect();
        for (id, path, through) in variants {
            self.add_inside(id, &path, through);
        }
    }

    /// Functions and constants, fields and variants.
    fn enter_type(&mut self, of: SimplifiedType, path: &Path, through: Through) {
        if let Some(id) = of.def() {
            self.add_inside(id, path, through);
        }
        for block in self.blocks(of) {
            let applies = match through {
                Through::Alias(alias) => self.is_for(block, alias),
                Through::ItsOwnNames | Through::NoName => true,
            };
            if applies {
                self.add_inside(block, path, through);
            }
        }
    }

    /// Whether the functions of the `impl` are there for the type that the alias stands for. This leaves out
    /// the bounds of the `impl`, so that a function that they rule out has a line, which names the bound.
    fn is_for(&self, block: DefId, alias: DefId) -> bool {
        let is_equal = solve(self.tcx, |infcx| {
            let ocx = ObligationCtxt::new(infcx);
            let (cause, env) = (ObligationCause::dummy(), ty::ParamEnv::empty());
            let [impl_type, alias_type] = [block, alias].map(|id| {
                let any = infcx.fresh_args_for_item(DUMMY_SP, id);
                ocx.normalize(&cause, env, self.tcx.type_of(id).instantiate(self.tcx, any))
            });
            ocx.eq(&cause, env, impl_type, alias_type).is_ok()
                && ocx.try_evaluate_obligations().no_errors()
        });
        // If rustc gives up here, it does so for each function too, which then has a line that says it.
        is_equal.unwrap_or(true)
    }

    /// What the crate adds to types that it has no name for.
    fn enter_types_without_a_name(&mut self) {
        for block in self.nameless_blocks() {
            let of = self
                .tcx
                .type_of(block)
                .instantiate_identity()
                .skip_norm_wip();
            let of = self.tcx.erase_and_anonymize_regions(of);
            let name = format!("<{}>", with_no_trimmed_paths!(short(self.tcx, of)));
            let path = Path::of_one_name(name.clone(), name);
            self.add_inside(block, &path, Through::NoName);
        }
    }

    /// The `impl` blocks for types without a name, as long as nothing in them has a line yet.
    fn nameless_blocks(&self) -> Vec<DefId> {
        // Only Rust's own crates can add to these. As of Rust 1.100, they add to no others.
        let built_in = [
            SimplifiedType::Slice,
            SimplifiedType::Array,
            SimplifiedType::Ptr(Mutability::Not),
            SimplifiedType::Ptr(Mutability::Mut),
        ];
        let primitive = PrimTy::ALL.into_iter();
        let nameless =
            primitive.filter(|&primitive| !self.has_a_name(Target::Primitive(primitive)));
        let of_the_crate = built_in.into_iter().chain(nameless.map(simplified));
        let mut blocks: Vec<DefId> = of_the_crate
            .flat_map(|of| self.tcx.crate_incoherent_impls((self.krate, of)))
            .copied()
            .collect();
        for (item, _) in self.found.keys() {
            if let &Target::Defined(id) = item
                && self.tcx.def_kind(id) == DefKind::Trait
            {
                blocks.extend(self.blocks(SimplifiedType::Trait(id)));
            }
        }
        // An alias can be a name for some of them.
        let block_of = |&(item, _): &_| match item {
            Target::Defined(id) => self.tcx.opt_parent(id),
            Target::Primitive(_) => None,
        };
        let listed: HashSet<DefId> = self.found.keys().filter_map(block_of).collect();
        blocks.retain(|id| !listed.contains(id));
        blocks
    }

    /// The `impl` blocks of a type, without those of crates that this one knows nothing about.
    fn blocks(&self, of: SimplifiedType) -> Vec<DefId> {
        let own = of
            .def()
            .into_iter()
            .flat_map(|id| self.tcx.inherent_impls(id));
        let known = self.known_crates.iter();
        let added = known.flat_map(|&krate| self.tcx.crate_incoherent_impls((krate, of)));
        own.chain(added).copied().collect()
    }

    /// Adds what is public in an `impl` or a type.
    fn add_inside(&mut self, container: DefId, path: &Path, through: Through) {
        let inside = match self.tcx.def_kind(container) {
            DefKind::Impl { .. } if self.tcx.is_doc_hidden(container) => return,
            DefKind::Enum => {
                let variants = self.tcx.adt_def(container).variants().iter();
                variants.map(|variant| variant.def_id).collect()
            }
            DefKind::Impl { .. } | DefKind::Struct | DefKind::Union | DefKind::Variant => {
                self.tcx.associated_item_def_ids(container).to_vec()
            }
            _ => return,
        };
        for id in inside {
            if let Some(name) = self.tcx.opt_item_ident(id)
                && self.tcx.visibility(id).is_public()
                && !self.tcx.is_doc_hidden(id)
            {
                let path = self.inside(path, name, Some(id));
                self.add(Target::Defined(id), path, through);
            }
        }
    }

    fn inside(&self, path: &Path, name: Ident, id: Option<DefId>) -> Path {
        // Whether a name is a keyword depends on the edition of our source, and not on that of the crate.
        let name = Ident::with_dummy_span(name.name);
        let mut inside = Path {
            length: path.length + 1,
            text: format!("{}::{}", path.text, name.name),
            source: format!("{}::{name}", path.source),
            ..path.clone()
        };
        inside.add_problem(|| self.unstable(id?));
        inside
    }

    fn unstable(&self, id: DefId) -> Option<String> {
        match self.tcx.eval_stability(id, None, DUMMY_SP, None) {
            EvalResult::Deny { feature, .. } => {
                Some(format!("it is not in stable Rust (`{feature}`)"))
            }
            _ => None,
        }
    }

    fn add(&mut self, item: Target, path: Path, through: Through) {
        self.found.entry((item, through)).or_default().insert(path);
    }

    /// Rust tells a function from a type of the same name, but a table in Luau has one place for both. The
    /// type gets it, under its best path, and the function needs another path.
    fn best(&self) -> Vec<Named> {
        let lines = self.found.iter();
        let lines: Vec<_> = lines
            .map(|(&(item, through), paths)| (item, through, paths, self.is_table(item)))
            .collect();
        let tables = lines.iter().filter(|(.., is_table)| *is_table);
        let places = tables.filter_map(|(_, _, paths, _)| paths.first());
        let usable = places.filter(|path| !path.has_problem);
        let taken: HashSet<&str> = usable.map(|path| &*path.text).collect();
        lines
            .into_iter()
            .map(|(item, through, paths, is_table)| {
                self.named(item, through, paths, is_table, &taken)
            })
            .collect()
    }

    fn named(
        &self,
        target: Target,
        through: Through,
        paths: &BTreeSet<Path>,
        is_table: bool,
        taken: &HashSet<&str>,
    ) -> Named {
        let is_function =
            matches!(target, Target::Defined(id) if self.tcx.def_kind(id).is_fn_like());
        let mut free = paths
            .iter()
            .filter(|path| !is_function || !taken.contains(&*path.text));
        let best = free.next();
        let problem = match best {
            _ if through == Through::NoName => {
                Some("the crate has no name for the type that it is in".to_owned())
            }
            None => Some("a module or a type has the same path".to_owned()),
            Some(path) => path.problem.clone(),
        };
        let path = best.or(paths.first()).map(|path| path.source.clone());
        Named {
            target,
            path: path.unwrap_or_default(),
            through,
            is_table,
            problem,
        }
    }

    fn is_table(&self, item: Target) -> bool {
        matches!(item, Target::Defined(id) if self.tcx.def_kind(id) == DefKind::Mod)
            || self.types.contains(&item)
    }
}

/// Whether the item has its name from an `extern crate`. A `*` passes the name on, so it does not count.
fn is_extern_crate(child: &ModChild) -> bool {
    let mut names = child.reexport_chain.iter();
    let name = names.find(|name| !matches!(name, Reexport::Glob(_)));
    matches!(name, Some(Reexport::ExternCrate(_)))
}

fn simplified(primitive: PrimTy) -> SimplifiedType {
    match primitive {
        PrimTy::Int(of) => SimplifiedType::Int(of),
        PrimTy::Uint(of) => SimplifiedType::Uint(of),
        PrimTy::Float(of) => SimplifiedType::Float(of),
        PrimTy::Str => SimplifiedType::Str,
        PrimTy::Bool => SimplifiedType::Bool,
        PrimTy::Char => SimplifiedType::Char,
    }
}
