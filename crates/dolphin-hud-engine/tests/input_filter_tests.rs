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
    let _g = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

static GLOBAL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn test_x11_core_vs_xi2_raw_no_double_click_to_ui() {
    use dolphin_hud_engine::input_filter::x11_hooks::{
        EventDecision, filter_x11_core_event, filter_xi2_raw_event,
    };
    use dolphin_hud_sys::ffi::x11::{BUTTON_PRESS, XButtonEvent, XEvent, XI_RAW_BUTTON_PRESS};

    let _g = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    set_menu_blocking(true, Some(&[0; 32]), Some((100, 100, 50, 60, 0)));

    let core_ev = XEvent {
        xbutton: XButtonEvent {
            type_: BUTTON_PRESS,
            serial: 1,
            send_event: 0,
            display: core::ptr::null_mut(),
            window: 1,
            root: 1,
            subwindow: 0,
            time: 0,
            x: 50,
            y: 60,
            x_root: 100,
            y_root: 100,
            state: 0,
            button: 1,
            same_screen: 1,
        },
    };
    assert_eq!(filter_x11_core_event(&core_ev), EventDecision::Swallow);
    assert_eq!(
        filter_xi2_raw_event(XI_RAW_BUTTON_PRESS, 1, 0.0, 0.0),
        EventDecision::Swallow
    );

    let mut drained = [InterposedEvent::None; 8];
    let n = dolphin_hud_engine::input_filter::drain_events(&mut drained);
    // Review Focus #1: only 1 ButtonPress delivered to HUD UI (no double-click from XI2 raw)
    assert_eq!(n, 1);
    assert_eq!(
        drained[0],
        InterposedEvent::ButtonPress {
            button: 1,
            x: 50,
            y: 60,
            has_pos: true
        }
    );
    reset_on_shutdown();
}

#[test]
fn test_x11_non_input_events_always_pass_and_focus_out_never_latches_blocking_off() {
    use dolphin_hud_engine::input_filter::x11_hooks::{EventDecision, filter_x11_core_event};
    use dolphin_hud_sys::ffi::x11::{FOCUS_IN, FOCUS_OUT, XEvent};

    let _g = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    set_menu_blocking(true, None, None);

    // ConfigureNotify (22) always passes
    let mut cfg_ev = XEvent::default();
    cfg_ev.type_ = 22;
    assert_eq!(filter_x11_core_event(&cfg_ev), EventDecision::Pass);

    // FocusOut always passes AND must NOT latch blocking off (Wine/Proton subwindow FocusOut
    // would otherwise permanently disable blocking once hooks return to the closed fast-path).
    let mut fout = XEvent::default();
    fout.type_ = FOCUS_OUT;
    assert_eq!(filter_x11_core_event(&fout), EventDecision::Pass);
    assert!(is_menu_blocking());

    // FocusIn always passes and blocking stays active
    let mut fin = XEvent::default();
    fin.type_ = FOCUS_IN;
    assert_eq!(filter_x11_core_event(&fin), EventDecision::Pass);
    assert!(is_menu_blocking());

    reset_on_shutdown();
}

#[test]
fn test_x11_blocking_next_event_returns_no_expose_when_queue_drained() {
    use dolphin_hud_engine::input_filter::x11_hooks::make_no_expose_event;
    use dolphin_hud_sys::ffi::x11::NO_EXPOSE;

    let ev = make_no_expose_event(core::ptr::null_mut());
    assert_eq!(unsafe { ev.type_ }, NO_EXPOSE);
}

#[test]
fn test_x11_query_pointer_and_keymap_masking() {
    use dolphin_hud_engine::input_filter::x11_hooks::{
        mask_query_keymap_for_game, mask_query_pointer_for_game,
    };
    use dolphin_hud_sys::ffi::x11::{BUTTON1_MASK, BUTTON3_MASK};

    let _g = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();

    let mut initial_km = [0u8; 32];
    initial_km[25 / 8] |= 1 << (25 % 8); // W held before menu open
    // LMB held before menu open
    set_menu_blocking(true, Some(&initial_km), Some((500, 400, 250, 200, 1 << 0)));

    let mut rx = 999;
    let mut ry = 888;
    let mut wx = 777;
    let mut wy = 666;
    let mut mask = BUTTON1_MASK | BUTTON3_MASK;
    mask_query_pointer_for_game(&mut rx, &mut ry, &mut wx, &mut wy, &mut mask);
    assert_eq!((rx, ry, wx, wy), (500, 400, 250, 200));
    assert_eq!(mask, BUTTON1_MASK); // RMB stripped, owed LMB kept

    let mut live_km = [0xFFu8; 32];
    mask_query_keymap_for_game(&mut live_km);
    assert_eq!(live_km, initial_km);

    reset_on_shutdown();
}

#[test]
fn test_wayland_listener_preserves_user_data_and_gates_pointer_version() {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use dolphin_hud_engine::input_filter::wl_hooks::{
        WL_KEYBOARD_WRAPPER_IMPL, WL_POINTER_WRAPPER_IMPL, WL_REL_POINTER_WRAPPER_IMPL,
        register_wl_keyboard_slot, register_wl_pointer_slot, register_wl_rel_pointer_slot,
        unregister_wl_proxy_slot, wl_pointer_version_allows,
    };
    use dolphin_hud_sys::ffi::wayland::{
        WL_KEYBOARD_KEY_STATE_PRESSED, WL_POINTER_BUTTON_STATE_PRESSED,
        WL_POINTER_BUTTON_STATE_RELEASED, WlKeyboardListener, WlPointerListener, WlProxy,
        ZwpRelativePointerV1Listener,
    };

    static SEEN_USER_DATA: AtomicUsize = AtomicUsize::new(0);
    static POINTER_BTN_CALLS: AtomicU32 = AtomicU32::new(0);
    static POINTER_MOTION_CALLS: AtomicU32 = AtomicU32::new(0);
    static REL_MOTION_CALLS: AtomicU32 = AtomicU32::new(0);
    static KBD_KEY_CALLS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn orig_motion(
        data: *mut c_void,
        _p: *mut WlProxy,
        _t: u32,
        _sx: i32,
        _sy: i32,
    ) {
        SEEN_USER_DATA.store(data as usize, Ordering::Relaxed);
        POINTER_MOTION_CALLS.fetch_add(1, Ordering::Relaxed);
    }
    unsafe extern "C" fn orig_button(
        data: *mut c_void,
        _p: *mut WlProxy,
        _s: u32,
        _t: u32,
        _b: u32,
        _st: u32,
    ) {
        SEEN_USER_DATA.store(data as usize, Ordering::Relaxed);
        POINTER_BTN_CALLS.fetch_add(1, Ordering::Relaxed);
    }
    unsafe extern "C" fn orig_rel(
        data: *mut c_void,
        _p: *mut WlProxy,
        _hi: u32,
        _lo: u32,
        _dx: i32,
        _dy: i32,
        _dxu: i32,
        _dyu: i32,
    ) {
        SEEN_USER_DATA.store(data as usize, Ordering::Relaxed);
        REL_MOTION_CALLS.fetch_add(1, Ordering::Relaxed);
    }
    unsafe extern "C" fn orig_key(
        data: *mut c_void,
        _p: *mut WlProxy,
        _s: u32,
        _t: u32,
        _k: u32,
        _st: u32,
    ) {
        SEEN_USER_DATA.store(data as usize, Ordering::Relaxed);
        KBD_KEY_CALLS.fetch_add(1, Ordering::Relaxed);
    }

    let _g = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    SEEN_USER_DATA.store(0, Ordering::Relaxed);
    POINTER_BTN_CALLS.store(0, Ordering::Relaxed);
    POINTER_MOTION_CALLS.store(0, Ordering::Relaxed);
    REL_MOTION_CALLS.store(0, Ordering::Relaxed);
    KBD_KEY_CALLS.store(0, Ordering::Relaxed);

    assert!(wl_pointer_version_allows(0, 1));
    assert!(!wl_pointer_version_allows(0, 5));
    assert!(wl_pointer_version_allows(4, 1));
    assert!(!wl_pointer_version_allows(4, 5));
    assert!(!wl_pointer_version_allows(4, 8));
    assert!(wl_pointer_version_allows(8, 8));

    let fake_ptr = 0x1001 as *mut WlProxy;
    let fake_kbd = 0x1002 as *mut WlProxy;
    let fake_rel = 0x1003 as *mut WlProxy;
    let user_data = 0xDEAD_BEEF as *mut c_void;

    let ptr_listener = WlPointerListener {
        enter: None,
        leave: None,
        motion: Some(orig_motion),
        button: Some(orig_button),
        axis: None,
        frame: None,
        axis_source: None,
        axis_stop: None,
        axis_discrete: None,
        axis_value120: None,
        axis_relative_direction: None,
    };
    let kbd_listener = WlKeyboardListener {
        keymap: None,
        enter: None,
        leave: None,
        key: Some(orig_key),
        modifiers: None,
        repeat_info: None,
    };
    let rel_listener = ZwpRelativePointerV1Listener {
        relative_motion: Some(orig_rel),
    };

    register_wl_pointer_slot(fake_ptr, (&ptr_listener as *const WlPointerListener).cast(), 4);
    register_wl_keyboard_slot(fake_kbd, (&kbd_listener as *const WlKeyboardListener).cast(), 4);
    register_wl_rel_pointer_slot(
        fake_rel,
        (&rel_listener as *const ZwpRelativePointerV1Listener).cast(),
        1,
    );

    // 1. Menu closed: LMB pressed (tracked as held), keyboard F12 pressed (passes AND feeds HUD)
    unsafe {
        (WL_POINTER_WRAPPER_IMPL.button.unwrap())(
            user_data,
            fake_ptr,
            1,
            10,
            272, // BTN_LEFT
            WL_POINTER_BUTTON_STATE_PRESSED,
        );
        (WL_KEYBOARD_WRAPPER_IMPL.key.unwrap())(
            user_data,
            fake_kbd,
            2,
            11,
            88, // KEY_F12
            WL_KEYBOARD_KEY_STATE_PRESSED,
        );
    }
    assert_eq!(SEEN_USER_DATA.load(Ordering::Relaxed), 0xDEAD_BEEF);
    assert_eq!(POINTER_BTN_CALLS.load(Ordering::Relaxed), 1);
    assert_eq!(KBD_KEY_CALLS.load(Ordering::Relaxed), 1);

    // 2. Open menu: motion & rel_motion & new RMB press swallowed; owed LMB release passes!
    let mut drained = [InterposedEvent::None; 16];
    let _ = dolphin_hud_engine::input_filter::drain_events(&mut drained);
    set_menu_blocking(true, None, None);

    unsafe {
        // v8 callback on v4 proxy must not read out-of-bounds or crash
        (WL_POINTER_WRAPPER_IMPL.axis_value120.unwrap())(user_data, fake_ptr, 0, 120);
        (WL_POINTER_WRAPPER_IMPL.motion.unwrap())(user_data, fake_ptr, 12, 100 * 256, 200 * 256);
        (WL_REL_POINTER_WRAPPER_IMPL.relative_motion.unwrap())(
            user_data, fake_rel, 0, 13, 10 * 256, -5 * 256, 10 * 256, -5 * 256,
        );
        // New RMB press while menu open -> swallowed
        (WL_POINTER_WRAPPER_IMPL.button.unwrap())(
            user_data,
            fake_ptr,
            3,
            14,
            273, // BTN_RIGHT
            WL_POINTER_BUTTON_STATE_PRESSED,
        );
        // Owed LMB release -> passes to game!
        (WL_POINTER_WRAPPER_IMPL.button.unwrap())(
            user_data,
            fake_ptr,
            4,
            15,
            272, // BTN_LEFT
            WL_POINTER_BUTTON_STATE_RELEASED,
        );
    }
    assert_eq!(POINTER_MOTION_CALLS.load(Ordering::Relaxed), 0);
    assert_eq!(REL_MOTION_CALLS.load(Ordering::Relaxed), 0);
    assert_eq!(POINTER_BTN_CALLS.load(Ordering::Relaxed), 2); // initial press + owed release

    unregister_wl_proxy_slot(fake_ptr);
    unregister_wl_proxy_slot(fake_kbd);
    unregister_wl_proxy_slot(fake_rel);
    reset_on_shutdown();
}

#[test]
fn test_cursor_block_state_tracks_and_defers_xdefine_cursor() {
    let mut cbs = CursorBlockState::new();
    let win = 0x7777u64;
    let empty_cursor = 0x0010_0001u64;
    let rpg_cursor = 0x0010_0002u64;

    // Game hides cursor before menu opens.
    cbs.record_window_cursor(win, empty_cursor, false);
    assert_eq!(cbs.saved_cursor_for_window(win), Some(empty_cursor));

    // Menu opens; game tries to re-set cursor to rpg_cursor -> deferred, not lost.
    cbs.on_menu_open(None);
    cbs.record_window_cursor(win, rpg_cursor, true);
    assert_eq!(cbs.saved_cursor_for_window(win), Some(rpg_cursor));

    // Menu closes -> deferred cursor is promoted so LiveX11Driver restores the latest game cursor.
    cbs.on_menu_close();
    assert_eq!(cbs.saved_cursor_for_window(win), Some(rpg_cursor));

    // XUndefineCursor while menu closed clears back to 0 (None).
    cbs.record_window_cursor(win, 0, false);
    assert_eq!(cbs.saved_cursor_for_window(win), Some(0));
}

#[test]
fn test_shared_block_page_v2_tracks_clip_window_and_defers_cursor_across_processes() {
    use core::sync::atomic::Ordering;
    use dolphin_hud_engine::input_filter::{SharedBlockPage, evaluate_shared_peer_blocking};

    let page = SharedBlockPage::new_zeroed();
    let clip_win = 0x00C1_1F01u64;
    let whole_win = 0x0040_0002u64;
    let empty_cursor = 0x0020_0001u64;
    let game_cursor = 0x0020_0002u64;

    // 1. Peer (explorer.exe) grabs & hides cursor on clip_window + whole_window.
    page.record_grab_windows(clip_win, clip_win);
    page.record_window_cursor(clip_win, empty_cursor, false);
    page.record_window_cursor(whole_win, empty_cursor, false);
    assert!(page.cursor_generation.load(Ordering::Acquire) >= 2);
    assert_eq!(page.saved_cursor_for_window(clip_win), Some(empty_cursor));
    assert_eq!(page.saved_cursor_for_window(whole_win), Some(empty_cursor));

    // Collect deduplicated override windows: must contain both clip_window and whole_window.
    let mut wins = [0u64; 8];
    let n = page.collect_windows(&mut wins);
    assert_eq!(n, 2);
    assert!(wins[..n].contains(&clip_win));
    assert!(wins[..n].contains(&whole_win));

    // 2. Owner process opens F12 menu -> peer sees blocking active (non-stale heartbeat).
    page.owner_pid.store(1001, Ordering::Release);
    page.heartbeat_ns.store(10_000_000_000, Ordering::Release);
    page.menu_blocking.store(1, Ordering::Release);
    assert!(evaluate_shared_peer_blocking(&page, 2002, 10_500_000_000));
    assert!(!evaluate_shared_peer_blocking(&page, 1001, 10_500_000_000));

    // 3. While menu open, game attempts XDefineCursor(clip_win, game_cursor) -> deferred.
    page.record_window_cursor(clip_win, game_cursor, true);
    assert_eq!(page.saved_cursor_for_window(clip_win), Some(game_cursor));

    // 4. Menu closes -> commit deferred cursors; restore sees latest cursor.
    page.commit_deferred_cursors();
    assert_eq!(page.saved_cursor_for_window(clip_win), Some(game_cursor));

    // 5. Stale heartbeat (> 3s) auto-clears blocking so peer never deadlocks if owner crashes.
    assert!(!evaluate_shared_peer_blocking(&page, 2002, 14_000_000_000));
    assert_eq!(page.menu_blocking.load(Ordering::Acquire), 0);

    // 6. Explicit ungrab clears grab/confine windows.
    page.clear_grab_windows();
    assert_eq!(page.grab_window.load(Ordering::Acquire), 0);
    assert_eq!(page.confine_window.load(Ordering::Acquire), 0);
}
