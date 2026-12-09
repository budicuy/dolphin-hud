use dolphin_hud_engine::input_filter::{
    CursorBlockState, InterposedEvent, InterposedEventRing, OwedReleaseState, SavedGameGrab,
    TidBypassGuard, is_current_thread_bypassed, is_menu_blocking, reset_on_shutdown,
    set_menu_blocking, set_window_focused,
};

#[test]
fn test_owed_release_core_and_raw_are_independent() {
    let mut owed = OwedReleaseState::new();
    let mut km = [0u8; 32];
    // X11 keycode 25 (W: evdev 17 + 8 = 25) -> byte 3, bit 1
    km[25 / 8] |= 1 << (25 % 8);
    // Button 1 (LMB) held before menu opens
    let btn_mask = 1u8 << 0;

    owed.snapshot_x11(&km, btn_mask);

    // Review Focus #2: raw button release arriving first must NOT clear core button owed bit
    assert!(owed.check_and_clear_raw_button(1));
    assert!(!owed.check_and_clear_raw_button(1));
    assert!(owed.check_and_clear_core_button(1));
    assert!(!owed.check_and_clear_core_button(1));

    // Same for keyboard: raw key release must NOT clear core key owed bit
    assert!(owed.check_and_clear_raw_key(25));
    assert!(!owed.check_and_clear_raw_key(25));
    assert!(owed.check_and_clear_core_key(25));
    assert!(!owed.check_and_clear_core_key(25));

    // Key/button NOT held before menu open never passes release
    assert!(!owed.check_and_clear_core_key(38));
    assert!(!owed.check_and_clear_raw_key(38));
    assert!(!owed.check_and_clear_core_button(3));
    assert!(!owed.check_and_clear_raw_button(3));
}

#[test]
fn test_cursor_block_saves_releases_defers_and_restores_only_on_matching_display() {
    let mut cb = CursorBlockState::new();
    let dpy_a: usize = 0x1000;
    let dpy_b: usize = 0x2000;

    let grab1 = SavedGameGrab {
        active: true,
        display: dpy_a,
        grab_window: 0x111,
        owner_events: 0,
        event_mask: 0x4C,
        pointer_mode: 1,
        keyboard_mode: 1,
        confine_to: 0x111,
        cursor: 0,
    };
    cb.record_game_grab(grab1, false);

    // Opening menu schedules ungrab ONLY on dpy_a (Review Focus #3)
    cb.on_menu_open(Some((400, 300, 200, 150)));
    assert_eq!(cb.frozen_cursor(), (400, 300, 200, 150));
    assert!(!cb.take_pending_ungrab_for_display(dpy_b));
    assert!(cb.take_pending_ungrab_for_display(dpy_a));
    assert!(!cb.take_pending_ungrab_for_display(dpy_a));

    // While menu open, game requests a new grab -> deferred
    let grab2 = SavedGameGrab {
        grab_window: 0x222,
        ..grab1
    };
    cb.record_game_grab(grab2, true);

    // Closing menu schedules regrab with deferred grab2 ONLY on dpy_a
    cb.on_menu_close();
    assert!(cb.take_pending_regrab_for_display(dpy_b).is_none());
    let restored = cb
        .take_pending_regrab_for_display(dpy_a)
        .expect("expected deferred grab2 to be restored");
    assert_eq!(restored.grab_window, 0x222);
    assert!(cb.take_pending_regrab_for_display(dpy_a).is_none());

    // If game explicitly ungrabs while menu is open, closing menu does NOT re-grab
    cb.on_menu_open(None);
    cb.record_game_ungrab(true);
    cb.on_menu_close();
    assert!(cb.take_pending_regrab_for_display(dpy_a).is_none());
}

#[test]
fn test_interposed_event_ring_fifo_and_overflow_safe() {
    let mut ring = InterposedEventRing::new();
    for i in 0..300i32 {
        ring.push(InterposedEvent::Motion { x: i, y: i * 2 });
    }
    let mut out = [InterposedEvent::None; 300];
    let n = ring.drain(&mut out);
    assert_eq!(n, 256);
    // Oldest entries dropped on overflow; newest 256 preserved in FIFO order
    assert_eq!(out[0], InterposedEvent::Motion { x: 44, y: 88 });
    assert_eq!(out[255], InterposedEvent::Motion { x: 299, y: 598 });
    assert_eq!(ring.drain(&mut out), 0);
}

#[test]
fn test_tid_bypass_guard_nested_and_cleanup() {
    assert!(!is_current_thread_bypassed());
    {
        let _g1 = TidBypassGuard::enter();
        assert!(is_current_thread_bypassed());
        {
            let _g2 = TidBypassGuard::enter();
            assert!(is_current_thread_bypassed());
        }
        assert!(is_current_thread_bypassed());
    }
    assert!(!is_current_thread_bypassed());
}

#[test]
fn test_focus_loss_pauses_menu_blocking_and_focus_gain_resumes() {
    reset_on_shutdown();
    assert!(!is_menu_blocking());

    set_menu_blocking(true, None, None);
    assert!(is_menu_blocking());

    set_window_focused(false);
    assert!(!is_menu_blocking());

    set_window_focused(true);
    assert!(is_menu_blocking());

    set_menu_blocking(false, None, None);
    assert!(!is_menu_blocking());
    reset_on_shutdown();
}
