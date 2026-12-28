//! Rendering architecture implementation (Phase 09 9D).
//!
//! Realises the seven-stage pipeline of `docs/ui/RENDERING_ARCHITECTURE.md`
//! and `ADR-0024` over the 9C Layout IR and 9E text/graphics/accessibility
//! deliverables:
//!
//! 1. [`scene`]: pure value [`Scene`] built by [`build_scene`] over the
//!    committed tree and [`crate::layout::LayoutIr`], with mandatory
//!    staleness checking (`SceneError::InputMismatch`).
//! 2. [`display_list`]: pure [`DisplayList`] emitted by [`emit_display_list`]
//!    from a [`Scene`] and optional focus identity, carrying 9E glyph runs
//!    (`DrawText`) and paint tokens (`TokenId`).
//! 3. [`renderer`]: platform-agnostic [`Renderer`] trait, [`Capabilities`],
//!    and exact integer device-pixel conversion (`lu_to_px`, `frame_to_px`).
//! 4. [`input`]: hit-testing (`hit_test`), [`NormalizedInput`], and dispatch
//!    routing exclusively through [`crate::UiRuntime::event_dispatch`].
//!
//! Stages ③ and ④ are pure functions with no clock, locale, platform API, or
//! `State<T>` reads (RND-INV-8, RND-R-05). Layout geometry comes strictly
//! from the 9C Layout IR (NFR-LAY-01/02, RND-R-03).

pub mod display_list;
pub mod input;
pub mod renderer;
pub mod scene;

pub use display_list::{
    Command, DisplayList, LIST_VERSION, LIST_VERSION_V2, emit_display_list,
    emit_route_transition,
};
pub use input::{
    DispatchOutcome, HitOutcome, NormalizedInput, dispatch_input, hit_test, hit_test_px,
};
pub use renderer::{
    Capabilities, DensityRatio, DeviceRect, RenderError, Renderer, frame_to_px, lu_to_px, px_to_lu,
};
pub use scene::{
    Content, Interaction, LeafPresentation, NativeSlotKind, SCENE_VERSION, Scene, SceneDiagnostic,
    SceneError, SceneKind, SceneNode, SceneViewport, TextBinding, build_scene,
    build_scene_with_values,
};

#[cfg(test)]
mod tests;
