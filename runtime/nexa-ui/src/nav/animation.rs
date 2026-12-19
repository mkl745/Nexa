//! Deterministic integer/fixed-point animation timing and screen transitions
//! (`docs/ui/NAVIGATION_ANIMATION.md` §§5–7, `ADR-0029`).
//!
//! No OS wall-clock reads and no floating-point arithmetic in the timing path.

use crate::layout::{Direction, Lu};
use crate::nav::stack::RouteId;

/// Maximum normalized progress in permille (`1000` == 100%).
pub const PERMILLE_MAX: u32 = 1000;

/// Host-supplied monotonic clock tick in integer milliseconds (ANI-INV-2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnimationClock {
    /// Current monotonic timestamp in milliseconds.
    pub now_ms: u64,
}

impl AnimationClock {
    /// Creates a clock at `now_ms`.
    #[must_use]
    pub const fn new(now_ms: u64) -> Self {
        Self { now_ms }
    }

    /// Advances the clock by `delta_ms` (saturating).
    pub fn advance(&mut self, delta_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(delta_ms);
    }
}

/// Deterministic integer easing curves over `[0, 1000]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Easing {
    /// `e(t) = t`.
    Linear,
    /// Fixed-point cubic ease-out: `1 - (1 - t)^3`.
    EaseOutCubic,
}

impl Easing {
    /// Evaluates the easing curve for `t ∈ [0, 1000]`.
    #[must_use]
    pub fn apply(self, t_permille: u32) -> u32 {
        let t = t_permille.min(PERMILLE_MAX);
        match self {
            Self::Linear => t,
            Self::EaseOutCubic => {
                let inv = u64::from(PERMILLE_MAX - t);
                let cubed = inv * inv * inv; // <= 1_000_000_000
                let scaled = cubed / 1_000_000; // <= 1000
                PERMILLE_MAX - scaled as u32
            }
        }
    }
}

/// One active animation descriptor (NA §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Animation {
    /// Stable animation id.
    pub id: u64,
    /// Host clock timestamp when the animation began.
    pub start_ms: u64,
    /// Duration in milliseconds (`0` completes immediately).
    pub duration_ms: u32,
    /// Easing curve.
    pub easing: Easing,
}

/// Computes normalized eased progress in `[0, 1000]` using integer math only.
#[must_use]
pub fn step_progress_permille(anim: Animation, clock: AnimationClock) -> u32 {
    let raw = if anim.duration_ms == 0 {
        PERMILLE_MAX
    } else {
        let elapsed = clock.now_ms.saturating_sub(anim.start_ms);
        let clamped = elapsed.min(u64::from(anim.duration_ms));
        ((clamped * u64::from(PERMILLE_MAX)) / u64::from(anim.duration_ms)) as u32
    };
    anim.easing.apply(raw)
}

/// Integer linear interpolation for `p ∈ [0, 1000]`.
#[must_use]
pub fn lerp_i32(a: i32, b: i32, p_permille: u32) -> i32 {
    let p = i64::from(p_permille.min(PERMILLE_MAX));
    let a64 = i64::from(a);
    let b64 = i64::from(b);
    (a64 + (b64 - a64) * p / i64::from(PERMILLE_MAX)) as i32
}

/// Unsigned integer linear interpolation for `p ∈ [0, 1000]`.
#[must_use]
pub fn lerp_u32(a: u32, b: u32, p_permille: u32) -> u32 {
    let p = i64::from(p_permille.min(PERMILLE_MAX));
    let a64 = i64::from(a);
    let b64 = i64::from(b);
    (a64 + (b64 - a64) * p / i64::from(PERMILLE_MAX)).max(0) as u32
}

/// MVP 4 screen transition kinds (NA §5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransitionKind {
    /// Instant cut (duration 0).
    None,
    /// Opacity cross-fade.
    Fade,
    /// Horizontal slide respecting [`Direction`].
    SlideHorizontal,
}

/// Active screen transition state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionState {
    /// Transition kind.
    pub kind: TransitionKind,
    /// Exiting route.
    pub exiting: RouteId,
    /// Entering route.
    pub entering: RouteId,
    /// True if this transition is a `pop`/`back` (reverses slide direction).
    pub is_pop: bool,
    /// Underlying timing descriptor.
    pub animation: Animation,
}

impl TransitionState {
    /// Returns true once `progress >= 1000`.
    #[must_use]
    pub fn is_complete(&self, clock: AnimationClock) -> bool {
        self.kind == TransitionKind::None
            || step_progress_permille(self.animation, clock) >= PERMILLE_MAX
    }
}

/// Composition transform applied at 9D display-list time (never mutates Layout IR).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionTransform {
    /// Opacity in permille `[0, 1000]`.
    pub opacity_permille: u32,
    /// Horizontal translation offset in LU.
    pub offset_x_lu: Lu,
}

/// Paired exiting/entering transforms for one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionTransforms {
    /// Transform for the exiting screen.
    pub exiting: TransitionTransform,
    /// Transform for the entering screen.
    pub entering: TransitionTransform,
    /// Eased progress in `[0, 1000]`.
    pub progress_permille: u32,
}

/// Computes deterministic integer transforms for a screen transition at `clock`.
#[must_use]
pub fn transition_transforms(
    state: &TransitionState,
    viewport_width: Lu,
    dir: Direction,
    clock: AnimationClock,
) -> TransitionTransforms {
    let p = if state.kind == TransitionKind::None {
        PERMILLE_MAX
    } else {
        step_progress_permille(state.animation, clock)
    };
    let w = viewport_width.raw();
    let sign = match (dir, state.is_pop) {
        (Direction::Ltr, false) | (Direction::Rtl, true) => 1,
        (Direction::Rtl, false) | (Direction::Ltr, true) => -1,
    };

    match state.kind {
        TransitionKind::None => TransitionTransforms {
            exiting: TransitionTransform {
                opacity_permille: 0,
                offset_x_lu: Lu::ZERO,
            },
            entering: TransitionTransform {
                opacity_permille: PERMILLE_MAX,
                offset_x_lu: Lu::ZERO,
            },
            progress_permille: PERMILLE_MAX,
        },
        TransitionKind::Fade => TransitionTransforms {
            exiting: TransitionTransform {
                opacity_permille: PERMILLE_MAX - p,
                offset_x_lu: Lu::ZERO,
            },
            entering: TransitionTransform {
                opacity_permille: p,
                offset_x_lu: Lu::ZERO,
            },
            progress_permille: p,
        },
        TransitionKind::SlideHorizontal => {
            let enter_x = lerp_i32(sign * w, 0, p);
            let exit_x = lerp_i32(0, -sign * w, p);
            TransitionTransforms {
                exiting: TransitionTransform {
                    opacity_permille: PERMILLE_MAX,
                    offset_x_lu: Lu::from_raw(exit_x),
                },
                entering: TransitionTransform {
                    opacity_permille: PERMILLE_MAX,
                    offset_x_lu: Lu::from_raw(enter_x),
                },
                progress_permille: p,
            }
        }
    }
}
