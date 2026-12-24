//! The public names of a crate, as rustc has resolved them.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rustc_data_structures::fx::FxIndexMap;
use rustc_driver::catch_fatal_errors;
use rustc_hir::{
    Mutability, PrimTy,
    def::{CtorKind, DefKind, Res},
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

use crate::rustc::short;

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
    /// It is in a type that only aliases lead to, and this is one of them.
    Alias(DefId),
    /// It is in a type such as `[T]`.
    NoName,
}

/// The smallest path is the best one: a stable one first, then the shortest, then the first in the
/// alphabet. This is our decision, since all of them lead to the item.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    is_unstable: bool,
    length: usize,
    text: String,
    /// What a part of it needs that stable Rust does not have.
    feature: Option<String>,
}

impl Path {
    fn of_one_name(name: String) -> Self {
        Self {
            is_unstable: false,
            length: 1,
            text: name,
            feature: None,
        }
    }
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
    names.enter_types_without_a_name();
    names.best()
}

struct Names<'tcx> {
    tcx: TyCtxt<'tcx>,
    krate: CrateNum,
    known_crates: Vec<CrateNum>,
    /// An item has a line for each way that leads to it.
    found: FxIndexMap<(Target, Through), BTreeSet<Path>>,
}

impl<'tcx> Names<'tcx> {
    /// Each module is entered once, by its best path.
    fn enter_modules(&mut self, name: &str) {
        let root = self.krate.as_def_id();
        let name = Ident::with_dummy_span(Symbol::intern(name));
        let path = Path::of_one_name(name.to_string());
        let paths = BTreeSet::from([path.clone()]);
        self.add(Target::Defined(root), paths, Through::ItsOwnNames);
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
                self.add(item, BTreeSet::from([path]), Through::ItsOwnNames);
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

    fn enter_types(&mut self) {
        let named = self.found.iter();
        let named: Vec<_> = named
            .map(|(&(item, _), paths)| (item, paths.clone()))
            .collect();
        for (item, paths) in named {
            match (item, self.known_as(item)) {
                (Target::Defined(alias), Some(of)) => {
                    self.enter_type(Target::Defined(of), &paths, Through::Alias(alias));
                }
                _ => self.enter_type(item, &paths, Through::ItsOwnNames),
            }
        }
    }

    /// The type that the crate only has under this alias, and under others. An alias of another crate's
    /// type is none, or every crate with a `Result` of its own would list all functions of Rust's.
    fn known_as(&self, item: Target) -> Option<DefId> {
        let Target::Defined(alias) = item else {
            return None;
        };
        if self.tcx.def_kind(alias) != DefKind::TyAlias {
            return None;
        }
        let of = self.tcx.type_of(alias).instantiate_identity();
        let env = TypingEnv::non_body_analysis(self.tcx, alias);
        // rustc gives up on a type without an end. Then nobody can use the alias.
        let of = catch_fatal_errors(|| self.tcx.try_normalize_erasing_regions(env, of).ok());
        let id = of.ok()??.ty_adt_def()?.did();
        (id.krate == self.krate && !self.has_a_name(Target::Defined(id))).then_some(id)
    }

    fn has_a_name(&self, item: Target) -> bool {
        self.found.contains_key(&(item, Through::ItsOwnNames))
    }

    /// Functions and constants, fields, and variants with their fields.
    fn enter_type(&mut self, item: Target, paths: &BTreeSet<Path>, through: Through) {
        if let Target::Defined(id) = item {
            self.add_inside(id, paths, through);
        }
        for block in self.blocks_of(item) {
            if !matches!(through, Through::Alias(alias) if !self.is_for(block, alias)) {
                self.add_inside(block, paths, through);
            }
        }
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
        for block in blocks {
            let of = self
                .tcx
                .type_of(block)
                .instantiate_identity()
                .skip_norm_wip();
            let of = self.tcx.erase_and_anonymize_regions(of);
            let of = with_no_trimmed_paths!(short(self.tcx, of));
            let path = Path::of_one_name(format!("<{of}>"));
            self.add_inside(block, &BTreeSet::from([path]), Through::NoName);
        }
    }

    /// The `impl` blocks of a type.
    fn blocks_of(&self, item: Target) -> Vec<DefId> {
        let of = match item {
            Target::Primitive(primitive) => Some(simplified(primitive)),
            Target::Defined(id) => match self.tcx.def_kind(id) {
                DefKind::Struct | DefKind::Enum | DefKind::Union | DefKind::ForeignTy => {
                    let of = self.tcx.type_of(id).instantiate_identity().skip_norm_wip();
                    simplify_type(self.tcx, of, TreatParams::AsRigid)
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

    /// Adds what is public in an `impl` or a type.
    fn add_inside(&mut self, container: DefId, paths: &BTreeSet<Path>, through: Through) {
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
                let paths = paths.iter().map(|path| self.inside(path, name, Some(id)));
                let paths = paths.collect();
                if self.tcx.def_kind(id) == DefKind::Variant {
                    self.add_inside(id, &paths, through);
                }
                self.add(Target::Defined(id), paths, through);
            }
        }
    }

    fn inside(&self, path: &Path, name: Ident, id: Option<DefId>) -> Path {
        // Whether a name is a keyword depends on the edition of our source, and not on that of the crate.
        let name = Ident::with_dummy_span(name.name);
        let feature = path.feature.clone().or_else(|| self.unstable(id?));
        Path {
            is_unstable: feature.is_some(),
            length: path.length + 1,
            text: format!("{}::{name}", path.text),
            feature,
        }
    }

    fn unstable(&self, id: DefId) -> Option<String> {
        match self.tcx.eval_stability(id, None, DUMMY_SP, None) {
            EvalResult::Deny { feature, .. } => Some(feature.to_string()),
            _ => None,
        }
    }

    fn add(&mut self, item: Target, paths: BTreeSet<Path>, through: Through) {
        self.found.entry((item, through)).or_default().extend(paths);
    }

    fn best(&self) -> Vec<Named> {
        let first = self
            .found
            .iter()
            .filter(|((item, _), _)| self.comes_before_functions(*item));
        let usable = first
            .flat_map(|(_, paths)| paths)
            .filter(|path| !path.is_unstable);
        let taken: HashSet<&str> = usable.map(|path| &*path.text).collect();
        let found = self.found.iter();
        found
            .map(|(&(item, through), paths)| self.named(item, through, paths, &taken))
            .collect()
    }

    fn named(
        &self,
        target: Target,
        through: Through,
        paths: &BTreeSet<Path>,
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
            None => Some("a module, a type or a variant has the same path".to_owned()),
            Some(path) => path
                .feature
                .as_ref()
                .map(|feature| format!("it is not in stable Rust (`{feature}`)")),
        };
        let path = best.or(paths.first()).map(|path| path.text.clone());
        Named {
            target,
            path: path.unwrap_or_default(),
            through,
            is_table: self.is_table(target),
            problem,
        }
    }

    /// Rust tells a function from a type of the same name, but a table in Luau has one place for both.
    /// And of a function and a variant that is a value, Rust takes the variant.
    fn comes_before_functions(&self, item: Target) -> bool {
        self.is_table(item)
            || matches!(item, Target::Defined(id) if constructor(self.tcx, id).is_some())
    }

    fn is_table(&self, item: Target) -> bool {
        let Target::Defined(id) = item else {
            return true;
        };
        match self.tcx.def_kind(id) {
            DefKind::Mod | DefKind::Struct | DefKind::Enum | DefKind::Union => true,
            DefKind::TyAlias => self.known_as(item).is_some(),
            _ => false,
        }
    }
}

/// What Rust calls, or takes as a value, under the name of a variant without named fields.
pub fn constructor(tcx: TyCtxt<'_>, id: DefId) -> Option<(CtorKind, DefId)> {
    let is_variant = tcx.def_kind(id) == DefKind::Variant;
    is_variant.then(|| tcx.adt_def(tcx.parent(id)).variant_with_id(id).ctor)?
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
