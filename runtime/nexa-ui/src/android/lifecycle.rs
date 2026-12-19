//! Android Activity lifecycle ↔ Nexa lifecycle mapping (Phase 09 9G).

/// Android Activity lifecycle events forwarded across the JNI/NDK bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActivityEvent {
    /// `Activity.onCreate` — initialize runtime and mount root route.
    Create,
    /// `Activity.onStart` — surface becoming visible.
    Start,
    /// `Activity.onResume` — resume host frame ticks (Choreographer).
    Resume,
    /// `Activity.onPause` — pause host frame ticks.
    Pause,
    /// `Activity.onStop` — stop presentation (keep covered route state).
    Stop,
    /// `Activity.onDestroy` — tear down committed tree and cancel tasks.
    Destroy,
    /// System back button / predictive back gesture.
    BackPressed,
}

/// Nexa runtime action corresponding to an [`ActivityEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AndroidLifecycleAction {
    /// Mount root route and run `on mount` hooks.
    MountRoot,
    /// Mark surface ready for presentation.
    SurfaceStart,
    /// Start/resume Choreographer frame-tick pump.
    ResumeFrames,
    /// Pause Choreographer frame-tick pump (no busy-loop).
    PauseFrames,
    /// Suspend presentation while preserving `State<T>` handles.
    SuspendPresentation,
    /// Invoke `UiRuntime::tree_shutdown()` (parent-before-children unmount,
    /// clear hooks, drop state slots reverse-order, cancel async tasks).
    ShutdownTree,
    /// Route to `NavStack::back()`; finish Activity on `NavOutcome::RootExit`.
    NavigateBack,
}

/// Pure mapping from Android Activity event to Nexa runtime action.
#[must_use]
pub const fn map_activity_event(event: ActivityEvent) -> AndroidLifecycleAction {
    match event {
        ActivityEvent::Create => AndroidLifecycleAction::MountRoot,
        ActivityEvent::Start => AndroidLifecycleAction::SurfaceStart,
        ActivityEvent::Resume => AndroidLifecycleAction::ResumeFrames,
        ActivityEvent::Pause => AndroidLifecycleAction::PauseFrames,
        ActivityEvent::Stop => AndroidLifecycleAction::SuspendPresentation,
        ActivityEvent::Destroy => AndroidLifecycleAction::ShutdownTree,
        ActivityEvent::BackPressed => AndroidLifecycleAction::NavigateBack,
    }
}
