//! The public names of a crate, as rustc has resolved them.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rustc_data_structures::fx::FxIndexMap;
use rustc_driver::catch_fatal_errors;
use rustc_hir::{
    Mutability, PrimTy,
    def::{DefKind, Res},
    def_id::{CrateNum, DefId},
};
use rustc_infer::infer::TyCtxtInferExt;
use rustc_middle::{
    middle::{resolve::ModChild, stability::EvalResult},
    ty::{
        self, TyCtxt, TypingEnv, TypingMode,
        fast_reject::{SimplifiedType, TreatParams, simplify_type},
        print::with_no_trimmed_paths,
    },
};
use rustc_span::{DUMMY_SP, Ident, Symbol, kw};
use rustc_trait_selection::traits::{ObligationCause, ObligationCtxt};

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
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Through {
    ItsOwnNames,
    /// Nothing else leads to the type that it is in.
    Alias(DefId),
    /// It is in a type such as `[T]`.
    NoName,
}

/// The smallest path is the best one: a stable one first, then the shortest, then the first in the
/// alphabet. This is our decision, since all of them lead to the item.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    /// What a part of it needs that stable Rust does not have.
    feature: Option<String>,
    length: usize,
    text: String,
}

/// All public items of a crate, in an order that only depends on the crate.
pub fn public_items(tcx: TyCtxt<'_>, krate: CrateNum, name: &str) -> Vec<Named> {
    // They are sorted so that a crate comes after those that it uses.
    let others = tcx.postorder_cnums(()).iter().copied();
    let mut names = Names {
        tcx,
        krate,
        known_crates: others
            .take_while(|&other| other != krate)
            .chain([krate])
            .collect(),
        found: FxIndexMap::default(),
    };
    names.enter_modules(name);
    names.enter_types();
    names.enter_aliases();
    names.enter_types_without_a_name();
    names.best()
}

struct Names<'tcx> {
    tcx: TyCtxt<'tcx>,
    krate: CrateNum,
    known_crates: Vec<CrateNum>,
    found: FxIndexMap<Target, Found>,
}

struct Found {
    paths: BTreeSet<Path>,
    through: Through,
}

impl<'tcx> Names<'tcx> {
    /// Each module is entered once, by its best path.
    fn enter_modules(&mut self, name: &str) {
        let root = self.krate.as_def_id();
        let path = Path {
            feature: None,
            length: 1,
            text: Ident::with_dummy_span(Symbol::intern(name)).to_string(),
        };
        self.add(Target::Defined(root), [path.clone()], Through::ItsOwnNames);
        let mut ahead = BTreeMap::from([(path, root)]);
        let mut entered = HashSet::new();
        while let Some((path, module)) = ahead.pop_first() {
            if !entered.insert(module) {
                continue;
            }
            for child in self.tcx.module_children(module) {
                let Some(item) = self.leads_to(child) else {
                    continue;
                };
                let path = self.inside(&path, child.ident, child.res.opt_def_id());
                if let Some(module) = child.res.module_like_def_id() {
                    ahead.insert(path.clone(), module);
                }
                self.add(item, [path], Through::ItsOwnNames);
            }
        }
    }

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

    /// Functions and constants of types, and fields.
    fn enter_types(&mut self) {
        for (item, paths) in self.found_until_now() {
            if let Target::Defined(id) = item {
                match self.tcx.def_kind(id) {
                    DefKind::Struct | DefKind::Union | DefKind::Variant => {
                        self.add_inside(id, &paths, Through::ItsOwnNames);
                    }
                    DefKind::TyAlias => continue,
                    _ => {}
                }
            }
            for block in self.blocks_of(item) {
                self.add_inside(block, &paths, Through::ItsOwnNames);
            }
        }
    }

    /// Only what nothing else leads to, and only what the crate itself defines. Otherwise every crate
    /// with a `Result` of its own would list all functions of Rust's.
    fn enter_aliases(&mut self) {
        let found = self.found_until_now().into_iter();
        let aliases = found.filter_map(|(item, paths)| match item {
            Target::Defined(id) if self.tcx.def_kind(id) == DefKind::TyAlias => Some((paths, id)),
            _ => None,
        });
        // The first path wins if several lead there.
        for (paths, alias) in BTreeMap::from_iter(aliases) {
            // rustc gives up on a type without an end. Then nobody can use the alias.
            let blocks = catch_fatal_errors(|| self.blocks_of_alias(alias));
            for block in blocks.unwrap_or_default() {
                self.add_inside(block, &paths, Through::Alias(alias));
            }
        }
    }

    fn blocks_of_alias(&self, alias: DefId) -> Vec<DefId> {
        let blocks = self.blocks_of(Target::Defined(alias)).into_iter();
        blocks
            .filter(|&block| block.krate == self.krate && self.is_for(block, alias))
            .collect()
    }

    /// Whether the functions of the `impl` are there for the type that the alias stands for.
    fn is_for(&self, block: DefId, alias: DefId) -> bool {
        let infcx = self.tcx.infer_ctxt().build(TypingMode::non_body_analysis());
        let ocx = ObligationCtxt::new(&infcx);
        let (cause, env) = (ObligationCause::dummy(), ty::ParamEnv::empty());
        let [one, other] = [block, alias].map(|id| {
            let any = infcx.fresh_args_for_item(DUMMY_SP, id);
            ocx.normalize(&cause, env, self.tcx.type_of(id).instantiate(self.tcx, any))
        });
        ocx.eq(&cause, env, one, other).is_ok() && ocx.try_evaluate_obligations().no_errors()
    }

    /// What the crate adds to types that it has no name for. A trait has one, but `dyn Trait` has not.
    fn enter_types_without_a_name(&mut self) {
        let built_in = [
            SimplifiedType::Slice,
            SimplifiedType::Array,
            SimplifiedType::Ptr(Mutability::Not),
            SimplifiedType::Ptr(Mutability::Mut),
        ];
        let primitive = PrimTy::ALL.into_iter().map(simplified);
        let of_the_crate = built_in.into_iter().chain(primitive);
        let mut blocks: Vec<DefId> = of_the_crate
            .flat_map(|of| self.tcx.crate_incoherent_impls((self.krate, of)))
            .copied()
            .collect();
        for (item, _) in self.found_until_now() {
            if let Target::Defined(id) = item
                && self.tcx.def_kind(id) == DefKind::Trait
            {
                blocks.extend(self.blocks(SimplifiedType::Trait(id)));
            }
        }
        for block in blocks {
            let of = self
                .tcx
                .type_of(block)
                .instantiate_identity()
                .skip_norm_wip();
            let of = self.tcx.erase_and_anonymize_regions(of);
            let path = Path {
                feature: None,
                length: 1,
                text: with_no_trimmed_paths!(format!("<{of}>")),
            };
            self.add_inside(block, &BTreeSet::from([path]), Through::NoName);
        }
    }

    fn found_until_now(&self) -> Vec<(Target, BTreeSet<Path>)> {
        let found = self.found.iter();
        found
            .map(|(&item, found)| (item, found.paths.clone()))
            .collect()
    }

    /// The `impl` blocks of a type.
    fn blocks_of(&self, item: Target) -> Vec<DefId> {
        let of = match item {
            Target::Primitive(primitive) => Some(simplified(primitive)),
            Target::Defined(id) => match self.tcx.def_kind(id) {
                DefKind::Struct
                | DefKind::Enum
                | DefKind::Union
                | DefKind::ForeignTy
                | DefKind::TyAlias => {
                    let of = self.tcx.type_of(id).instantiate_identity();
                    let env = TypingEnv::non_body_analysis(self.tcx, id);
                    let of = self.tcx.try_normalize_erasing_regions(env, of).ok();
                    of.and_then(|of| simplify_type(self.tcx, of, TreatParams::AsRigid))
                }
                _ => None,
            },
        };
        of.map(|of| self.blocks(of)).unwrap_or_default()
    }

    /// Without those of crates that this one knows nothing about.
    fn blocks(&self, of: SimplifiedType) -> Vec<DefId> {
        let own = of
            .def()
            .into_iter()
            .flat_map(|id| self.tcx.inherent_impls(id));
        let known = self.known_crates.iter();
        let added = known.flat_map(|&krate| self.tcx.crate_incoherent_impls((krate, of)));
        own.chain(added).copied().collect()
    }

    /// Adds what is public in an `impl`, or the public fields of a type.
    fn add_inside(&mut self, container: DefId, paths: &BTreeSet<Path>, through: Through) {
        if self.tcx.is_doc_hidden(container) {
            return;
        }
        for &id in self.tcx.associated_item_def_ids(container) {
            if let Some(name) = self.tcx.opt_item_ident(id)
                && self.tcx.visibility(id).is_public()
                && !self.tcx.is_doc_hidden(id)
            {
                let paths: Vec<_> = paths
                    .iter()
                    .map(|path| self.inside(path, name, Some(id)))
                    .collect();
                self.add(Target::Defined(id), paths, through);
            }
        }
    }

    fn inside(&self, path: &Path, name: Ident, id: Option<DefId>) -> Path {
        // Whether a name is a keyword depends on the edition of our source, and not on that of the crate.
        let name = Ident::with_dummy_span(name.name);
        Path {
            feature: path.feature.clone().or_else(|| self.unstable(id?)),
            length: path.length + 1,
            text: format!("{}::{name}", path.text),
        }
    }

    fn unstable(&self, id: DefId) -> Option<String> {
        match self.tcx.eval_stability(id, None, DUMMY_SP, None) {
            EvalResult::Deny { feature, .. } => Some(feature.to_string()),
            _ => None,
        }
    }

    /// Paths that lead there in another way than those before add nothing.
    fn add(&mut self, item: Target, paths: impl IntoIterator<Item = Path>, through: Through) {
        let found = self.found.entry(item).or_insert(Found {
            paths: BTreeSet::new(),
            through,
        });
        if found.through == through {
            found.paths.extend(paths);
        }
    }

    fn best(&self) -> Vec<Named> {
        let usable = |found: &Found| -> Vec<String> {
            let stable = found.paths.iter().filter(|path| path.feature.is_none());
            stable.map(|path| path.text.clone()).collect()
        };
        let first = self
            .found
            .iter()
            .filter(|(item, _)| self.comes_before_functions(**item));
        let taken: HashSet<String> = first.flat_map(|(_, found)| usable(found)).collect();
        let found = self.found.iter();
        found
            .map(|(&item, found)| self.named(item, found, &taken))
            .collect()
    }

    fn named(&self, target: Target, found: &Found, taken: &HashSet<String>) -> Named {
        let is_function =
            matches!(target, Target::Defined(id) if self.tcx.def_kind(id).is_fn_like());
        let mut free = found
            .paths
            .iter()
            .filter(|path| !is_function || !taken.contains(&path.text));
        let best = free.next();
        let problem = match best {
            _ if found.through == Through::NoName => {
                Some("the crate has no name for the type that it is in".to_owned())
            }
            None => Some("a module, a type or a variant has the same path".to_owned()),
            Some(Path {
                feature: Some(feature),
                ..
            }) => Some(format!("it is not in stable Rust (`{feature}`)")),
            Some(_) => None,
        };
        let path = best.or(found.paths.first()).map(|path| path.text.clone());
        Named {
            target,
            path: path.unwrap_or_default(),
            through: found.through,
            is_table: self.is_table(target),
            problem,
        }
    }

    /// Rust tells a function from a type of the same name, but a table in Luau has one place for both.
    /// And of a function and a variant that is a value, Rust takes the variant.
    fn comes_before_functions(&self, item: Target) -> bool {
        self.is_table(item)
            || matches!(item, Target::Defined(id) if self.tcx.def_kind(id) == DefKind::Variant
                && self.tcx.adt_def(self.tcx.parent(id)).variant_with_id(id).ctor.is_some())
    }

    fn is_table(&self, item: Target) -> bool {
        let Target::Defined(id) = item else {
            return true;
        };
        match self.tcx.def_kind(id) {
            DefKind::Mod | DefKind::Struct | DefKind::Enum | DefKind::Union => true,
            DefKind::TyAlias => self
                .found
                .values()
                .any(|found| found.through == Through::Alias(id)),
            _ => false,
        }
    }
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
