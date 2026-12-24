//! The ways to an item, and which of them is the best.

use rustdoc_types::Item;

use crate::{
    crates::{cfg_conditions, unstable_feature},
    judge::{Part, Refusal},
    plan::Location,
};

/// A way to an item, or a part of one.
#[derive(Clone, Default)]
pub struct Route {
    pub segments: Vec<String>,
    /// The item is there, but no path leads to it: rustdoc lists primitive types in the root of a
    /// crate, and what a `*` brings can be unknown.
    pub listed_only: bool,
    /// The first unstable feature that is needed on the way.
    pub unstable: Option<String>,
    /// Whether the conditions of the path do not hold here, so that rustc cannot see it.
    pub is_elsewhere: bool,
    /// Why rustc refuses the path.
    pub refused: Option<String>,
    only_on: Vec<String>,
}

/// What keeps a script from an item, the least first. The fields of [`Route`] tell more about each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Obstacle {
    None,
    ListedOnly,
    Elsewhere,
    Refused,
    Unstable,
}

impl Route {
    /// The way on to what has this name.
    pub fn step(mut self, name: &str) -> Self {
        self.segments.push(name.to_owned());
        self
    }

    /// The way on through this item, or to it.
    pub fn pass(mut self, item: &Item) -> Self {
        if self.unstable.is_none() {
            self.unstable = unstable_feature(item).map(str::to_owned);
        }
        self.add_conditions(cfg_conditions(item));
        self
    }

    /// The way on by a route that starts where this one ends.
    pub fn join(&self, next: &Self) -> Self {
        let mut route = self.clone();
        route.segments.extend_from_slice(&next.segments);
        route.listed_only |= next.listed_only;
        route.unstable = route.unstable.or_else(|| next.unstable.clone());
        route.add_conditions(next.only_on.iter().map(String::as_str));
        route
    }

    fn add_conditions<'a>(&mut self, conditions: impl Iterator<Item = &'a str>) {
        for condition in conditions {
            if !self.only_on.iter().any(|known| known == condition) {
                self.only_on.push(condition.to_owned());
            }
        }
    }

    /// Notes what rustc says about it.
    pub fn refuse(&mut self, refusal: Refusal) {
        if refusal.part == Part::Conditions {
            self.is_elsewhere = true;
        } else {
            self.refused = Some(refusal.reason);
        }
    }

    pub fn location(&self) -> Location {
        Location {
            path: self.segments.join("::"),
            only_on: self.only_on.clone(),
        }
    }

    /// The key to sort by, so that the way to use comes first. No condition is better than any.
    pub fn rank(&self) -> impl Ord {
        (self.distance(), &self.segments, &self.only_on)
    }

    /// First what keeps a script from this way, then its length.
    pub fn distance(&self) -> (Obstacle, usize) {
        (self.obstacle(), self.segments.len())
    }

    /// The worst, if there is more than one.
    pub fn obstacle(&self) -> Obstacle {
        if self.unstable.is_some() {
            Obstacle::Unstable
        } else if self.refused.is_some() {
            Obstacle::Refused
        } else if self.is_elsewhere {
            Obstacle::Elsewhere
        } else if self.listed_only {
            Obstacle::ListedOnly
        } else {
            Obstacle::None
        }
    }
}
