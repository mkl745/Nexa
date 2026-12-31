//! 13F-impl-3 input-path tests: normalization, dispatch, focus, resize,
//! focus-loss, close, and the TextField engine-owned editing path.
//!
//! Everything here is host-independent: synthetic X11 event structs are fed
//! through `handle_x_event` (the exact function the event loop calls), and
//! the keymap is constructed in-process. No X server is involved; the
//! window/event-loop leg lives in CI under Xvfb.
//!
//! Committed golden fixture: **unchanged** by this slice
//! (`tests/framebuffer_golden.v1.json`, `c23f0e9c79cdf1ee`); the binding of
//! the TextField `value` to a `State<String>` does not paint.

use nexa_desktop::DesktopSession;
use nexa_desktop::input::{
    self, DesktopKey, PointerButton, classify_keysym, normalize_button, px_extent_to_lu,
    px_to_lu_point,
};
use nexa_desktop::session::FIXTURE_DENSITY;
use nexa_desktop::x11_present::{WmAtoms, handle_x_event};
use nexa_ui::Context;
use nexa_ui::Key;
use nexa_ui::a11y::SemanticNode;
use nexa_ui::layout::{Lu, NodeId, NodeIdFrame};
use nexa_ui::render::display_list::Command;
use nexa_ui::render::renderer::lu_to_px;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConfigureNotifyEvent, FocusOutEvent, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    KeyPressEvent,
};

const WM_PROTOCOLS: u32 = 100;
const WM_DELETE_WINDOW: u32 = 101;

fn wm_atoms() -> WmAtoms {
    WmAtoms {
        protocols: WM_PROTOCOLS,
        delete_window: WM_DELETE_WINDOW,
    }
}

fn new_session() -> DesktopSession {
    DesktopSession::build().expect("fixture session builds")
}

fn button_id() -> NodeId {
    NodeId::from_context(&Context::root().child(2, Key::none()))
}

fn text_field_id() -> NodeId {
    NodeId::from_context(&Context::root().child(5, Key::none()))
}

fn node_frame(session: &DesktopSession, id: &NodeId) -> nexa_ui::layout::Rect {
    session
        .scene
        .find(id)
        .map(|node| node.frame)
        .expect("node exists in the committed scene")
}

/// Device-pixel center of a node's engine frame (density is 160/160).
fn node_center_px(session: &DesktopSession, id: &NodeId) -> (i64, i64) {
    let frame = node_frame(session, id);
    let x0 = lu_to_px(frame.x, FIXTURE_DENSITY);
    let y0 = lu_to_px(frame.y, FIXTURE_DENSITY);
    let w = lu_to_px(Lu::from_raw(frame.width.raw()), FIXTURE_DENSITY);
    let h = lu_to_px(Lu::from_raw(frame.height.raw()), FIXTURE_DENSITY);
    (x0 + w / 2, y0 + h / 2)
}

/// Walking the semantics tree collecting the focused node id.
fn focused_semantics_id(node: &SemanticNode) -> Option<NodeId> {
    if node.state.focused {
        return Some(node.id.clone());
    }
    node.children.iter().find_map(focused_semantics_id)
}

fn semantics_focused(session: &DesktopSession) -> Option<NodeId> {
    focused_semantics_id(&session.semantics.root)
}

fn focus_indicator_node(session: &DesktopSession) -> Option<NodeId> {
    session
        .list
        .commands
        .iter()
        .find_map(|command| match command {
            Command::FocusIndicator { node, .. } => Some(node.clone()),
            _ => None,
        })
}

/// A synthetic two-level (unshifted/shifted) server keymap covering the
/// keys the v0.1 path maps. Layout chosen to differ from any real server,
/// so tests cannot accidentally depend on Xvfb's keymap.
fn synthetic_keymap() -> input::Keymap {
    let rows: [[u32; 2]; 10] = [
        [input::XK_TAB, 0xfe20],              // keycode 8  (ISO_Left_Tab shifted)
        [input::XK_RETURN, input::XK_RETURN], // 9
        [u32::from(b'h'), u32::from(b'H')],   // 10
        [u32::from(b'i'), u32::from(b'I')],   // 11
        [u32::from(b'a'), u32::from(b'A')],   // 12
        [input::XK_BACKSPACE, input::XK_BACKSPACE], // 13
        [input::XK_LEFT, input::XK_LEFT],     // 14
        [input::XK_RIGHT, input::XK_RIGHT],   // 15
        [input::XK_SPACE, input::XK_SPACE],   // 16
        [input::XK_ESCAPE, input::XK_ESCAPE], // 17
    ];
    let flat: Vec<u32> = rows.into_iter().flatten().collect();
    input::Keymap::from_reply(8, 2, &flat)
}

fn key_event(keycode: u8, shift: bool) -> Event {
    Event::KeyPress(KeyPressEvent {
        response_type: KEY_PRESS_EVENT,
        detail: keycode,
        sequence: 0,
        time: 0,
        root: 1,
        event: 42,
        child: 0,
        root_x: 0,
        root_y: 0,
        event_x: 0,
        event_y: 0,
        state: x11rb::protocol::xproto::KeyButMask::from(if shift { 1u16 } else { 0u16 }),
        same_screen: true,
    })
}

fn stale_id() -> NodeId {
    NodeId::from_path([NodeIdFrame { slot: 99, key: 0 }])
}

// --- normalization -------------------------------------------------------

#[test]
fn keymap_two_levels_and_reverse_lookup() {
    let keymap = synthetic_keymap();
    assert_eq!(keymap.keycode_count(), 10);
    assert_eq!(keymap.keysym(8, false), Some(input::XK_TAB));
    assert_eq!(keymap.keysym(8, true), Some(0xfe20));
    assert_eq!(keymap.keysym(10, false), Some(u32::from(b'h')));
    assert_eq!(keymap.keysym(10, true), Some(u32::from(b'H')));
    assert_eq!(keymap.keysym(10, true), Some(u32::from(b'H')));
    assert_eq!(keymap.keysym(200, false), None);
    assert_eq!(keymap.find_keysym(input::XK_TAB), Some((8, false)));
    assert_eq!(keymap.find_keysym(u32::from(b'H')), Some((10, true)));
    assert_eq!(keymap.find_keysym(0x4e2d), None); // unmapped CJK keysym
}

#[test]
fn classify_keysym_covers_v01_set() {
    assert_eq!(classify_keysym(input::XK_TAB), DesktopKey::Tab);
    assert_eq!(classify_keysym(input::XK_RETURN), DesktopKey::Enter);
    assert_eq!(classify_keysym(input::XK_SPACE), DesktopKey::Space);
    assert_eq!(classify_keysym(input::XK_ESCAPE), DesktopKey::Escape);
    assert_eq!(classify_keysym(input::XK_BACKSPACE), DesktopKey::Backspace);
    assert_eq!(classify_keysym(input::XK_DELETE), DesktopKey::Delete);
    assert_eq!(classify_keysym(input::XK_LEFT), DesktopKey::Left);
    assert_eq!(classify_keysym(input::XK_RIGHT), DesktopKey::Right);
    assert_eq!(classify_keysym(input::XK_UP), DesktopKey::Up);
    assert_eq!(classify_keysym(input::XK_DOWN), DesktopKey::Down);
    assert_eq!(classify_keysym(u32::from(b'h')), DesktopKey::Text('h'));
    assert_eq!(classify_keysym(u32::from(b'H')), DesktopKey::Text('H'));
    assert_eq!(classify_keysym(u32::from(b'0')), DesktopKey::Text('0'));
    assert_eq!(classify_keysym(0x00e9), DesktopKey::Text('é')); // Latin-1
    assert_eq!(classify_keysym(0x7f), DesktopKey::Unmapped(0x7f));
    assert_eq!(classify_keysym(0x4e2d), DesktopKey::Unmapped(0x4e2d));
    assert_eq!(classify_keysym(0xfe20), DesktopKey::Unmapped(0xfe20)); // ISO_Left_Tab
}

#[test]
fn button_normalization() {
    assert_eq!(normalize_button(1), PointerButton::Primary);
    assert_eq!(normalize_button(2), PointerButton::Other(2));
    assert_eq!(normalize_button(3), PointerButton::Other(3));
    assert_eq!(normalize_button(4), PointerButton::Other(4)); // wheel up
    assert_eq!(normalize_button(5), PointerButton::Other(5)); // wheel down
}

#[test]
fn px_to_lu_floor_rule() {
    let one = FIXTURE_DENSITY;
    assert_eq!(px_to_lu_point(0, 0, one), (Lu::ZERO, Lu::ZERO));
    assert_eq!(px_to_lu_point(320, 480, one).0.raw(), 320 * 64);
    // 3/2 density (150%): floor(px * 64 * 2 / 3)
    let three_halves = nexa_ui::render::renderer::DensityRatio { num: 3, den: 2 };
    assert_eq!(px_to_lu_point(1, 0, three_halves).0.raw(), 42); // floor(128/3) = 42
    assert_eq!(px_extent_to_lu(300, one).unwrap().raw(), 300 * 64);
    assert!(px_extent_to_lu(0, one).is_err());
}

// --- keyboard: Tab/Enter/Space preorder --------------------------------

#[test]
fn initial_focus_is_the_button_and_semantics_agree() {
    let session = new_session();
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
    assert_eq!(semantics_focused(&session).as_ref(), Some(&button_id()));
    assert_eq!(focus_indicator_node(&session).as_ref(), Some(&button_id()));
}

#[test]
fn tab_navigates_preorder_and_wraps() {
    let mut session = new_session();
    session.handle_key_press(input::XK_TAB, false);
    assert_eq!(session.focus.as_ref(), Some(&text_field_id()));
    assert_eq!(semantics_focused(&session).as_ref(), Some(&text_field_id()));
    assert_eq!(
        focus_indicator_node(&session).as_ref(),
        Some(&text_field_id())
    );
    session.handle_key_press(input::XK_TAB, false);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
    session.handle_key_press(input::XK_TAB, true); // shift+tab wraps backwards
    assert_eq!(session.focus.as_ref(), Some(&text_field_id()));
    session.handle_key_press(input::XK_TAB, true);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
}

#[test]
fn enter_and_space_activate_the_focused_button() {
    let mut by_enter = new_session();
    by_enter.handle_key_press(input::XK_RETURN, false);
    assert_eq!(by_enter.click_count.get(), 1);
    assert_eq!(by_enter.focus.as_ref(), Some(&button_id()));

    let mut by_space = new_session();
    by_space.handle_key_press(input::XK_SPACE, false);
    assert_eq!(by_space.click_count.get(), 1);

    // Shift does not change activation semantics for Enter/Space.
    let mut shifted = new_session();
    shifted.handle_key_press(input::XK_RETURN, true);
    assert_eq!(shifted.click_count.get(), 1);
}

#[test]
fn enter_inside_text_field_submits_instead_of_clicking() {
    let mut session = new_session();
    session.handle_key_press(input::XK_TAB, false); // focus TextField
    session.handle_key_press(input::XK_RETURN, false);
    assert_eq!(session.submit_count.get(), 1);
    assert_eq!(session.click_count.get(), 0);
    // Space inside a TextField must not activate anything.
    session.handle_key_press(input::XK_SPACE, false);
    assert_eq!(session.click_count.get(), 0);
    assert_eq!(session.submit_count.get(), 1);
}

#[test]
fn escape_and_unmapped_keys_are_noops() {
    let mut session = new_session();
    session.handle_key_press(input::XK_ESCAPE, false);
    session.handle_key_press(0x4e2d, false); // CJK keysym: unmapped
    session.handle_key_release(input::XK_ESCAPE, false);
    assert_eq!(session.click_count.get(), 0);
    assert_eq!(session.input_count.get(), 0);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
}

// --- TextField engine-owned editing --------------------------------------

fn bound_value(session: &DesktopSession) -> String {
    session
        .text_field_state
        .as_ref()
        .expect("fixture TextField is bound")
        .get()
}

#[test]
fn text_field_editing_round_trip() {
    let mut session = new_session();
    session.handle_key_press(input::XK_TAB, false); // focus TextField
    session.handle_key_press(u32::from(b'h'), false);
    session.handle_key_press(u32::from(b'i'), false);
    assert_eq!(bound_value(&session), "hi");
    assert_eq!(session.cursor, 2);
    assert_eq!(session.input_count.get(), 2);

    session.handle_key_press(input::XK_BACKSPACE, false);
    assert_eq!(bound_value(&session), "h");
    assert_eq!(session.cursor, 1);
    assert_eq!(session.input_count.get(), 3);

    session.handle_key_press(input::XK_LEFT, false);
    session.handle_key_press(u32::from(b'x'), false); // insert at position 0
    assert_eq!(bound_value(&session), "xh");
    assert_eq!(session.cursor, 1);

    session.handle_key_press(input::XK_RIGHT, false); // caret to end
    session.handle_key_press(u32::from(b'y'), false);
    assert_eq!(bound_value(&session), "xhy");
    assert_eq!(session.input_count.get(), 5);

    // Editing is anchored to the focused TextField only.
    session.handle_key_press(input::XK_TAB, false); // focus Button
    session.handle_key_press(u32::from(b'z'), false); // not a TextField: no edit
    assert_eq!(bound_value(&session), "xhy");
    assert_eq!(session.input_count.get(), 5);
}

#[test]
fn text_field_focus_notification_fires_on_tab() {
    let mut session = new_session();
    assert_eq!(session.focus_count.get(), 0);
    session.handle_key_press(input::XK_TAB, false); // Button -> TextField
    assert_eq!(session.focus_count.get(), 1); // TextField on_focus(true)
    session.handle_key_press(input::XK_TAB, false); // TextField -> Button
    // The engine fires on_focus on both edges (payload 0/1); the TextField
    // handler runs once more on the false edge. The Button has no on_focus.
    assert_eq!(session.focus_count.get(), 2);
}

// --- pointer: hit-test, focus-follows-pointer ----------------------------

#[test]
fn click_hits_test_and_activates_button() {
    let mut session = new_session();
    let (cx, cy) = node_center_px(&session, &button_id());
    session.handle_button_press(cx, cy, 1);
    session.handle_button_release(cx, cy, 1);
    assert_eq!(session.click_count.get(), 1);
    assert_eq!(session.primary_clicks, 1);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
}

#[test]
fn click_on_text_field_moves_focus_before_dispatch() {
    let mut session = new_session();
    let (cx, cy) = node_center_px(&session, &text_field_id());
    session.handle_button_press(cx, cy, 1);
    session.handle_button_release(cx, cy, 1);
    assert_eq!(session.focus.as_ref(), Some(&text_field_id()));
    assert_eq!(session.focus_count.get(), 1);
    assert_eq!(session.click_count.get(), 0); // TextField has no on_click
}

#[test]
fn release_without_press_does_not_dispatch() {
    let mut session = new_session();
    let (cx, cy) = node_center_px(&session, &button_id());
    session.handle_button_release(cx, cy, 1);
    assert_eq!(session.click_count.get(), 0);
    assert_eq!(session.primary_clicks, 0);
}

#[test]
fn wheel_and_other_buttons_are_recorded_not_dispatched() {
    let mut session = new_session();
    let (cx, cy) = node_center_px(&session, &button_id());
    for button in [2, 3, 4, 5] {
        session.handle_button_press(cx, cy, button);
        session.handle_button_release(cx, cy, button);
    }
    assert_eq!(session.ignored_button_count, 8);
    assert_eq!(session.click_count.get(), 0);
}

#[test]
fn motion_is_recorded_not_dispatched() {
    let mut session = new_session();
    let (cx, cy) = node_center_px(&session, &button_id());
    session.handle_motion(cx, cy);
    assert_eq!(session.motion_count, 1);
    assert!(session.motion_lu.is_some());
    assert_eq!(session.click_count.get(), 0);
    assert_eq!(session.input_count.get(), 0);
}

#[test]
fn click_dispatches_at_the_release_point() {
    let mut session = new_session();
    let (bx, by) = node_center_px(&session, &button_id());
    // Press outside the button, release inside: dispatch lands at the
    // release point (button activated). This pins the DOM-`click`-like
    // release-point rule.
    session.handle_button_press(0, 0, 1);
    session.handle_button_release(bx, by, 1);
    assert_eq!(session.click_count.get(), 1);

    // Press inside, release outside the button: no activation.
    let mut moved = new_session();
    moved.handle_button_press(bx, by, 1);
    moved.handle_button_release(5, 470, 1); // over the TextField area is not a button; (5,470) hits nothing
    assert_eq!(moved.click_count.get(), 0);
}

// --- resize: relayout at the new logical viewport ------------------------

#[test]
fn resize_relayouts_at_new_lu_and_repaints() {
    let mut session = new_session();
    session.handle_configure(400, 240).expect("relayout");
    assert_eq!(session.viewport.width.raw(), 400 * 64);
    assert_eq!(session.viewport.height.raw(), 240 * 64);
    let (framebuffer, _stats) = session.repaint().expect("repaint after relayout");
    assert_eq!((framebuffer.width(), framebuffer.height()), (400, 240));
    // The display list re-emits at the new viewport with the same node set.
    assert_eq!(session.frame_outcome().display_list_commands, 7);
    // Zero-sized configure (iconify) keeps the previous viewport.
    session.handle_configure(0, 0).expect("iconify is a no-op");
    assert_eq!(session.viewport.width.raw(), 400 * 64);
}

#[test]
fn resize_kills_stale_focus() {
    let mut session = new_session();
    session.focus = Some(stale_id()); // a target that vanished from the scene
    session.handle_configure(200, 300).expect("relayout");
    assert_eq!(session.focus, None);
    assert_eq!(focus_indicator_node(&session), None);
}

// --- focus loss: host blur clears engine focus ---------------------------

#[test]
fn focus_out_clears_engine_focus_and_indicator() {
    let mut session = new_session();
    assert!(session.focus.is_some());
    session.handle_focus_out();
    assert_eq!(session.focus, None);
    assert_eq!(focus_indicator_node(&session), None);
    assert_eq!(semantics_focused(&session), None);
    // FocusIn does not resurrect or auto-focus anything (web parity).
    session.handle_focus_in();
    assert_eq!(session.focus, None);
    assert!(session.x_focused);
}

// --- stale-target discard --------------------------------------------------

#[test]
fn stale_focus_target_is_discarded() {
    let mut session = new_session();
    session.focus = Some(stale_id());
    session.handle_key_press(input::XK_RETURN, false);
    assert_eq!(session.click_count.get(), 0);
    assert_eq!(session.focus, None); // dropped, never dispatched
    // A stale TextEdit target writes nothing and is not an edit.
    let mut edit_session = new_session();
    edit_session.focus = Some(stale_id());
    edit_session.handle_key_press(u32::from(b'h'), false);
    assert_eq!(edit_session.input_count.get(), 0);
}

// --- close requests ---------------------------------------------------------

#[test]
fn wm_delete_window_exits_cleanly() {
    let mut session = new_session();
    let event = Event::ClientMessage(ClientMessageEvent {
        response_type: 33,
        format: 32,
        sequence: 0,
        window: 42,
        type_: WM_PROTOCOLS,
        data: [WM_DELETE_WINDOW, 0, 0, 0, 0].into(),
    });
    let exit = handle_x_event(&mut session, &synthetic_keymap(), wm_atoms(), &event)
        .expect("close is not an error");
    assert!(exit);
    assert!(session.close_requested());

    // A different ClientMessage type must not close the loop.
    let mut other_session = new_session();
    let other = Event::ClientMessage(ClientMessageEvent {
        response_type: 33,
        format: 32,
        sequence: 0,
        window: 42,
        type_: 999,
        data: [WM_DELETE_WINDOW, 0, 0, 0, 0].into(),
    });
    let exit = handle_x_event(&mut other_session, &synthetic_keymap(), wm_atoms(), &other)
        .expect("unknown client message is ignored");
    assert!(!exit);
    assert!(!other_session.close_requested());
}

#[test]
fn destroy_notify_exits_cleanly() {
    let mut session = new_session();
    let event = Event::DestroyNotify(x11rb::protocol::xproto::DestroyNotifyEvent {
        response_type: 17,
        sequence: 0,
        event: 42,
        window: 42,
    });
    let exit = handle_x_event(&mut session, &synthetic_keymap(), wm_atoms(), &event)
        .expect("destroy is not an error");
    assert!(exit);
    assert!(session.close_requested());
}

// --- end-to-end through the pure X11 dispatch path ------------------------

#[test]
fn scripted_scenario_round_trip_through_synthetic_x11_events() {
    let mut session = new_session();
    let keymap = synthetic_keymap();
    let send = |session: &mut DesktopSession, keysym: u32| {
        let (keycode, shift) = keymap
            .find_keysym(keysym)
            .expect("keysym bound in test keymap");
        let event = key_event(keycode, shift);
        handle_x_event(session, &keymap, wm_atoms(), &event).expect("key dispatch");
    };
    send(&mut session, input::XK_TAB); // Button -> TextField
    send(&mut session, u32::from(b'h'));
    send(&mut session, u32::from(b'i'));
    send(&mut session, input::XK_TAB); // TextField -> Button
    send(&mut session, input::XK_RETURN); // activate Button
    assert_eq!(session.click_count.get(), 1);
    assert_eq!(bound_value(&session), "hi");
    assert_eq!(session.input_count.get(), 2);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));

    // Focus-out (host blur) clears engine focus; the indicator disappears.
    let blur = Event::FocusOut(FocusOutEvent {
        response_type: 10,
        detail: x11rb::protocol::xproto::NotifyDetail::ANCESTOR,
        sequence: 0,
        event: 42,
        mode: x11rb::protocol::xproto::NotifyMode::NORMAL,
    });
    let exit = handle_x_event(&mut session, &keymap, wm_atoms(), &blur).expect("focus-out");
    assert!(!exit);
    assert_eq!(session.focus, None);
}

// --- X11 event dispatch for resize/focus through handle_x_event ----------

#[test]
fn configure_notify_through_event_handler_relayouts() {
    let mut session = new_session();
    let event = Event::ConfigureNotify(ConfigureNotifyEvent {
        response_type: 22,
        sequence: 0,
        event: 42,
        window: 42,
        above_sibling: 0,
        x: 0,
        y: 0,
        width: 640,
        height: 400,
        border_width: 0,
        override_redirect: false,
    });
    let exit =
        handle_x_event(&mut session, &synthetic_keymap(), wm_atoms(), &event).expect("relayout");
    assert!(!exit);
    assert_eq!(session.viewport.width.raw(), 640 * 64);
    assert_eq!(session.viewport.height.raw(), 400 * 64);
    let (framebuffer, _stats) = session.repaint().expect("repaint after relayout");
    assert_eq!((framebuffer.width(), framebuffer.height()), (640, 400));
}

#[test]
fn key_release_is_accepted_and_ignored() {
    let mut session = new_session();
    let event = Event::KeyRelease(x11rb::protocol::xproto::KeyReleaseEvent {
        response_type: KEY_RELEASE_EVENT,
        detail: 8, // Tab keycode in the synthetic map
        sequence: 0,
        time: 0,
        root: 1,
        event: 42,
        child: 0,
        root_x: 0,
        root_y: 0,
        event_x: 0,
        event_y: 0,
        state: x11rb::protocol::xproto::KeyButMask::from(0u16),
        same_screen: true,
    });
    let exit = handle_x_event(&mut session, &synthetic_keymap(), wm_atoms(), &event)
        .expect("release is a no-op");
    assert!(!exit);
    assert_eq!(session.focus.as_ref(), Some(&button_id()));
}
