//! Value-based navigation stack (`docs/ui/NAVIGATION_ANIMATION.md` §§2–4,
//! `ADR-0029`).

use std::collections::BTreeMap;

use crate::{Context, Key};

/// Schema version of the navigation stack (NA §2.1).
pub const NAV_VERSION: u32 = 1;

/// Reserved slot ordinal for route-scoped [`Context`] roots.
pub const ROUTE_SLOT: u64 = 0x4E41_5600;

/// Monotonically allocated, never-reused route instance identity (NA §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RouteId(pub u64);

impl RouteId {
    /// Returns the raw numeric id.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Derives the unique [`Context`] root for this route instance so two
    /// pushes of the same `route_name` never collide in state/hooks/deps.
    #[must_use]
    pub fn context(self) -> Context {
        Context::root().child(ROUTE_SLOT, Key::from_i64(self.0 as i64))
    }
}

/// Immutable route parameter snapshot passed at navigation time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteParams(pub BTreeMap<String, String>);

impl RouteParams {
    /// Creates empty params.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a key/value parameter (builder style).
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.0.insert(key.into(), value.into());
        self
    }

    /// Looks up a parameter value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

/// One entry in the navigation stack (NA §2.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteEntry {
    /// Unique instance identity.
    pub route_id: RouteId,
    /// Logical route name (e.g. `"home"`, `"detail"`).
    pub route_name: String,
    /// Immutable parameter snapshot.
    pub params: RouteParams,
}

/// Outcome of a navigation operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavOutcome {
    /// A new route was pushed; previous top (if any) is preserved as covered.
    Pushed {
        /// Newly active route.
        entered: RouteEntry,
        /// Previously active route (now covered).
        covered: Option<RouteId>,
    },
    /// Top route was popped and should be unmounted after exit transition.
    Popped {
        /// Route removed from the stack (teardown target).
        exited: RouteEntry,
        /// Route revealed as the new active top.
        revealed: RouteId,
    },
    /// Top route was replaced with a fresh route instance.
    Replaced {
        /// Old top route (teardown target).
        exited: RouteEntry,
        /// New top route.
        entered: RouteEntry,
    },
    /// `pop`/`back` requested when stack has only one route (root-exit signal;
    /// see `OQ-NAV-01`).
    RootExit,
    /// Stack was empty.
    Empty,
}

/// Immutable-style navigation stack owning monotonic [`RouteId`] allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavStack {
    /// Schema version (`1`).
    pub version: u32,
    entries: Vec<RouteEntry>,
    next_id: u64,
}

impl NavStack {
    /// Creates a new stack with a single initial root route.
    #[must_use]
    pub fn new(root_name: impl Into<String>, params: RouteParams) -> Self {
        let entry = RouteEntry {
            route_id: RouteId(1),
            route_name: root_name.into(),
            params,
        };
        Self {
            version: NAV_VERSION,
            entries: vec![entry],
            next_id: 2,
        }
    }

    fn alloc_id(&mut self) -> RouteId {
        let id = RouteId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Current stack entries from bottom (root) to top (active).
    #[must_use]
    pub fn entries(&self) -> &[RouteEntry] {
        &self.entries
    }

    /// Number of entries on the stack.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no entries remain.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The currently active (top) route, if any.
    #[must_use]
    pub fn top(&self) -> Option<&RouteEntry> {
        self.entries.last()
    }

    /// Looks up a route entry by [`RouteId`].
    #[must_use]
    pub fn get(&self, id: RouteId) -> Option<&RouteEntry> {
        self.entries.iter().find(|e| e.route_id == id)
    }

    /// Pushes a new route onto the stack, preserving the previous top.
    pub fn push(&mut self, route_name: impl Into<String>, params: RouteParams) -> NavOutcome {
        let covered = self.entries.last().map(|e| e.route_id);
        let entered = RouteEntry {
            route_id: self.alloc_id(),
            route_name: route_name.into(),
            params,
        };
        self.entries.push(entered.clone());
        NavOutcome::Pushed { entered, covered }
    }

    /// Pops the top route if `len > 1`; otherwise signals [`NavOutcome::RootExit`].
    pub fn pop(&mut self) -> NavOutcome {
        match self.entries.len() {
            0 => NavOutcome::Empty,
            1 => NavOutcome::RootExit,
            _ => {
                let exited = self.entries.pop().expect("len > 1");
                let revealed = self.entries.last().expect("len >= 1").route_id;
                NavOutcome::Popped { exited, revealed }
            }
        }
    }

    /// Alias for [`Self::pop`] (platform back gesture/button normal form).
    pub fn back(&mut self) -> NavOutcome {
        self.pop()
    }

    /// Replaces the top route with a fresh instance.
    pub fn replace(&mut self, route_name: impl Into<String>, params: RouteParams) -> NavOutcome {
        let Some(exited) = self.entries.pop() else {
            return NavOutcome::Empty;
        };
        let entered = RouteEntry {
            route_id: self.alloc_id(),
            route_name: route_name.into(),
            params,
        };
        self.entries.push(entered.clone());
        NavOutcome::Replaced { exited, entered }
    }
}
