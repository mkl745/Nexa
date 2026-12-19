//! Navigation stack and deterministic animation timing (Phase 09 9F).
//!
//! Realises `docs/ui/NAVIGATION_ANIMATION.md` and `ADR-0029`:
//!
//! - [`stack`]: pure value [`NavStack`] with monotonic [`RouteId`]s mapped to
//!   distinct [`crate::Context`] subtrees so covered routes preserve `State<T>`
//!   across `push`/`pop`, and popped/replaced routes run full 9B.4 unmount.
//! - [`animation`]: engine-owned, integer-only, host-clock-injected
//!   [`AnimationClock`], [`Easing`], [`TransitionKind`], and
//!   [`TransitionState`] (no OS wall clocks, no platform animation delegates,
//!   `NFR-LAY-01/02`).

pub mod animation;
pub mod stack;

pub use animation::{
    Animation, AnimationClock, Easing, PERMILLE_MAX, TransitionKind,
    TransitionState, TransitionTransform, TransitionTransforms, lerp_i32,
    lerp_u32, step_progress_permille, transition_transforms,
};
pub use stack::{
    NAV_VERSION, NavOutcome, NavStack, ROUTE_SLOT, RouteEntry, RouteId,
    RouteParams,
};

#[cfg(test)]
mod tests;
