use super::prelude::*;

unsafe fn screen_point_hits_window_scope(hwnd: HWND, pt: POINT) -> bool {
    if !platform_window::exists(hwnd) || !platform_window::is_visible(hwnd) {
        return false;
    }
    if platform_window::point_in_rect_screen(&pt, &platform_window::dock_rect(hwnd)) {
        return true;
    }
    platform_window::cursor_over_window_tree(hwnd, pt)
}

unsafe fn window_class_name(hwnd: HWND) -> String {
    platform_window::class_name(hwnd)
}

unsafe fn screen_point_hits_popup_menu(pt: POINT) -> bool {
    let hwnd = platform_window::window_from_point(pt);
    if hwnd.is_null() {
        return false;
    }
    let root = platform_window::root_ancestor(hwnd);
    let target = if root.is_null() { hwnd } else { root };
    window_class_name(target) == "#32768"
}

unsafe fn any_visible_window_requires_quick_escape_try() -> bool {
    for hwnd in window_host_hwnds_try() {
        if !platform_window::is_visible(hwnd) {
            continue;
        }
        let ptr = get_state_ptr(hwnd);
        if ptr.is_null() {
            continue;
        }
        let state = &*ptr;
        if state.role == WindowRole::Quick || state.main_window_noactivate {
            return true;
        }
    }
    false
}

unsafe fn should_ignore_outside_click_for_point_in_hosts(pt: POINT, hosts: [HWND; 2]) -> bool {
    if screen_point_hits_popup_menu(pt) {
        return true;
    }
    if WindowsWindowIdentityHost::new().is_current_process_window(platform_window::window_from_point(pt)) {
        return true;
    }
    for hwnd in hosts {
        if screen_point_hits_window_scope(hwnd, pt) {
            return true;
        }
        let ptr = get_state_ptr(hwnd);
        if !ptr.is_null() {
            if screen_point_hits_window_scope((*ptr).settings_hwnd, pt) {
                return true;
            }
            if !(*ptr).settings_hwnd.is_null() {
                let st_ptr =
                    platform_window::user_data((*ptr).settings_hwnd) as *mut SettingsWndState;
                if !st_ptr.is_null() && screen_point_hits_window_scope((*st_ptr).dropdown_popup, pt)
                {
                    return true;
                }
            }
        }
    }
    let popup = current_vv_popup_hwnd();
    screen_point_hits_window_scope(popup, pt)
}

unsafe fn should_ignore_outside_click_for_point(pt: POINT) -> bool {
    should_ignore_outside_click_for_point_in_hosts(pt, window_host_hwnds())
}

pub(super) unsafe fn edge_window_scope_contains_point(hwnd: HWND, pt: POINT) -> bool {
    if screen_point_hits_window_scope(hwnd, pt) {
        return true;
    }
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        let popup = current_vv_popup_hwnd();
        return screen_point_hits_window_scope(popup, pt);
    }
    let popup = current_vv_popup_hwnd();
    screen_point_hits_window_scope(popup, pt)
}

unsafe fn window_needs_outside_hide_timer(hwnd: HWND) -> bool {
    if !platform_window::exists(hwnd) || !platform_window::is_visible(hwnd) {
        return false;
    }
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return false;
    }
    let state = &*ptr;
    window_auto_hide_on_blur(state) && !platform_window::is_minimized(hwnd)
}

unsafe fn refresh_outside_hide_timers() {
    let hosts = window_host_hwnds_try();
    let needs_hook = hosts
        .into_iter()
        .any(|hwnd| window_needs_outside_hide_timer(hwnd))
        || mouse_side_button_bindings_enabled(hosts[0])
        || vv_hook_state().lock().is_ok_and(|hook| hook.enabled);
    if needs_hook {
        ensure_outside_click_mouse_hook();
    } else {
        disable_outside_click_mouse_hook();
    }
    let hook_installed = outside_click_mouse_hook_handle()
        .lock()
        .ok()
        .map(|handle| *handle != 0)
        .unwrap_or(false);
    for hwnd in window_host_hwnds() {
        if !platform_window::exists(hwnd) {
            continue;
        }
        if !hook_installed && window_needs_outside_hide_timer(hwnd) {
            timer::start(hwnd, ID_TIMER_OUTSIDE_HIDE, 120);
        } else {
            timer::stop(hwnd, ID_TIMER_OUTSIDE_HIDE);
        }
    }
}

unsafe fn window_needs_edge_auto_hide_timer(hwnd: HWND) -> bool {
    if !platform_window::exists(hwnd) || !platform_window::is_visible(hwnd) {
        return false;
    }
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return false;
    }
    if platform_window::is_visible((*ptr).settings_hwnd) {
        return false;
    }
    (*ptr).settings.edge_auto_hide
}

unsafe fn edge_auto_hide_timer_interval(hwnd: HWND) -> u32 {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return EDGE_AUTO_HIDE_TIMER_MS;
    }
    if edge_animation_active(&*ptr) {
        EDGE_AUTO_HIDE_ANIM_TIMER_MS
    } else {
        EDGE_AUTO_HIDE_TIMER_MS
    }
}

unsafe fn refresh_edge_auto_hide_timers() {
    for hwnd in window_host_hwnds() {
        if !platform_window::exists(hwnd) {
            continue;
        }
        if window_needs_edge_auto_hide_timer(hwnd) {
            timer::start(
                hwnd,
                ID_TIMER_EDGE_AUTO_HIDE,
                edge_auto_hide_timer_interval(hwnd),
            );
        } else {
            timer::stop(hwnd, ID_TIMER_EDGE_AUTO_HIDE);
        }
    }
}

unsafe extern "system" fn quick_escape_keyboard_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(event) = platform_hook::keyboard_event(code, wparam, lparam) else {
        return platform_hook::call_next(code, wparam, lparam);
    };
    if event.is_injected() {
        return platform_hook::call_next(code, wparam, lparam);
    }

    let [main, quick] = window_host_hwnds_try();

    // A focused search edit handles its own shortcuts and IME cancellation.
    if !quick.is_null() && platform_window::is_foreground(quick) {
        let ptr = get_state_ptr(quick);
        if ptr.as_ref().is_some_and(|app| app.search_on && !app.main_window_noactivate) {
            return platform_hook::call_next(code, wparam, lparam);
        }
    }
    let ctrl_down = platform_hotkey::control_pressed();
    if platform_hotkey::is_find_vk(event.vk_code) && ctrl_down {
        if platform_window::is_visible(quick) {
            platform_window::post_hwnd_message(
                quick,
                WM_KEYDOWN,
                platform_hotkey::find_wparam(),
                0,
            );
            return 1;
        }
        if platform_window::is_visible(main) {
            let ptr = get_state_ptr(main);
            if !ptr.is_null() && (*ptr).main_window_noactivate {
                platform_window::post_hwnd_message(
                    main,
                    WM_KEYDOWN,
                    platform_hotkey::find_wparam(),
                    0,
                );
                return 1;
            }
        }
        return platform_hook::call_next(code, wparam, lparam);
    }

    if !platform_hotkey::is_escape_vk(event.vk_code) {
        return platform_hook::call_next(code, wparam, lparam);
    }
    // VV owns its whole physical Esc sequence, including release and repeats.
    if vv_hook_state().try_lock().is_ok_and(|hook| hook.session.active()) {
        return platform_hook::call_next(code, wparam, lparam);
    }
    if platform_window::is_visible(quick) {
        platform_window::post_hwnd_message(quick, WM_KEYDOWN, platform_hotkey::escape_wparam(), 0);
        return 1;
    }

    if platform_window::is_visible(main) {
        let ptr = get_state_ptr(main);
        if !ptr.is_null() && (*ptr).main_window_noactivate {
            platform_window::post_hwnd_message(
                main,
                WM_KEYDOWN,
                platform_hotkey::escape_wparam(),
                0,
            );
            return 1;
        }
    }

    platform_hook::call_next(code, wparam, lparam)
}

pub(super) unsafe fn ensure_quick_escape_keyboard_hook() {
    let Ok(mut handle) = quick_escape_keyboard_hook_handle().lock() else {
        return;
    };
    if *handle == 0 {
        *handle = platform_hook::install_low_level_keyboard(Some(quick_escape_keyboard_hook_proc));
    }
}

pub(super) unsafe extern "system" fn outside_click_mouse_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(event) = platform_hook::mouse_button_event(code, wparam, lparam) else {
        return platform_hook::call_next(code, wparam, lparam);
    };
    let hosts = window_host_hwnds_try();
    if handle_mouse_side_button_binding(hosts[0], event) {
        return 1;
    }
    if !event.button_down {
        return platform_hook::call_next(code, wparam, lparam);
    }
    if !event.is_injected_or_lower_integrity() { vv_cancel_for_pointer(event.point); }
    if !hosts.iter().copied().any(|hwnd| window_needs_outside_hide_timer(hwnd)) {
        return platform_hook::call_next(code, wparam, lparam);
    }
    if should_ignore_outside_click_for_point_in_hosts(event.point, hosts) {
        return platform_hook::call_next(code, wparam, lparam);
    }
    for hwnd in hosts {
        if window_needs_outside_hide_timer(hwnd) {
            platform_window::post_hwnd_message(hwnd, WM_OUTSIDE_CLICK_REQUESTED, 0, 0);
        }
    }
    platform_hook::call_next(code, wparam, lparam)
}

unsafe fn mouse_side_button_bindings_enabled(main: HWND) -> bool {
    if !platform_window::exists(main) {
        return false;
    }
    let ptr = get_state_ptr(main);
    if ptr.is_null() {
        return false;
    }
    let settings = &(*ptr).settings;
    configured_mouse_side_button_action(settings, platform_hook::MouseHookButton::X1).is_some()
        || configured_mouse_side_button_action(settings, platform_hook::MouseHookButton::X2).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseSideBindingAction {
    QuickWindow,
    VvMode,
    Notes,
}

fn configured_mouse_side_button_action(
    settings: &AppSettings,
    button: platform_hook::MouseHookButton,
) -> Option<MouseSideBindingAction> {
    if !settings.mouse_side_button_enabled {
        return None;
    }
    let configured = match button {
        platform_hook::MouseHookButton::X1 => &settings.mouse_side_button_1_action,
        platform_hook::MouseHookButton::X2 => &settings.mouse_side_button_2_action,
        _ => return None,
    };
    match normalize_mouse_side_button_action(configured) {
        "quick_window" => Some(MouseSideBindingAction::QuickWindow),
        "vv_mode" => Some(MouseSideBindingAction::VvMode),
        "notes" if settings.notes_plugin_enabled => Some(MouseSideBindingAction::Notes),
        _ => None,
    }
}

unsafe fn handle_mouse_side_button_binding(
    main: HWND,
    event: platform_hook::MouseHookEvent,
) -> bool {
    if event.is_injected_or_lower_integrity() || !mouse_side_button_bindings_enabled(main) {
        return false;
    }
    let ptr = get_state_ptr(main);
    if ptr.is_null() {
        return false;
    }
    let Some(action) = configured_mouse_side_button_action(&(*ptr).settings, event.button) else {
        return false;
    };
    match action {
        MouseSideBindingAction::Notes => {
            if event.button_down { platform_window::post_hwnd_message(main, WM_TOGGLE_NOTES, 0, 0); }
            true
        }
        MouseSideBindingAction::QuickWindow => {
            if event.button_down {
                platform_window::post_hwnd_message(main, WM_HOTKEY, HOTKEY_ID as usize, 0);
            }
            true
        }
        MouseSideBindingAction::VvMode => {
            if !event.button_down {
                return true;
            }
            let target = platform_window::foreground();
            if target.is_null() {
                return false;
            }
            vv_request_show(main, target, false);
            true
        }
    }
}

unsafe fn ensure_outside_click_mouse_hook() {
    let Ok(mut handle) = outside_click_mouse_hook_handle().lock() else {
        return;
    };
    if *handle == 0 {
        *handle = platform_hook::install_low_level_mouse(Some(outside_click_mouse_hook_proc));
    }
}

unsafe fn disable_outside_click_mouse_hook() {
    let Ok(mut handle) = outside_click_mouse_hook_handle().lock() else {
        return;
    };
    if *handle != 0 {
        platform_hook::uninstall(*handle);
        *handle = 0;
    }
}

unsafe fn disable_quick_escape_keyboard_hook() {
    let Ok(mut handle) = quick_escape_keyboard_hook_handle().lock() else {
        return;
    };
    if *handle != 0 {
        platform_hook::uninstall(*handle);
        *handle = 0;
    }
}

pub(crate) unsafe fn refresh_low_level_input_hooks() {
    refresh_outside_hide_timers();
    refresh_edge_auto_hide_timers();

    if any_visible_window_requires_quick_escape_try() {
        ensure_quick_escape_keyboard_hook();
    } else {
        disable_quick_escape_keyboard_hook();
    }
}

pub(crate) unsafe fn shutdown_low_level_input_hooks() {
    for hwnd in window_host_hwnds() {
        if platform_window::exists(hwnd) {
            timer::stop(hwnd, ID_TIMER_OUTSIDE_HIDE);
            timer::stop(hwnd, ID_TIMER_EDGE_AUTO_HIDE);
        }
    }
    disable_quick_escape_keyboard_hook();
    disable_outside_click_mouse_hook();
}

pub(super) unsafe fn handle_outside_click_requested(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() || !platform_window::is_visible(hwnd) {
        return;
    }
    let state = &*ptr;
    if !window_auto_hide_on_blur(state) || vv_popup_menu_active()
    {
        return;
    }
    hide_hover_preview();
    platform_window::hide(hwnd);
    refresh_low_level_input_hooks();
}

pub(super) unsafe fn handle_outside_hide_tick(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() || !platform_window::is_visible(hwnd) {
        return;
    }
    let state = &mut *ptr;
    if !window_auto_hide_on_blur(state) {
        timer::stop(hwnd, ID_TIMER_OUTSIDE_HIDE);
        return;
    }
    if vv_popup_menu_active() {
        return;
    }
    if let Some(pt) = platform_input::cursor_pos() {
        if should_ignore_outside_click_for_point(pt) {
            return;
        }
    }
    if !platform_input::any_mouse_button_down() {
        return;
    }
    handle_outside_click_requested(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_button_vv_binding_is_independent_of_regular_vv_switch() {
        let mut settings = AppSettings::default();
        settings.mouse_side_button_enabled = true;
        settings.vv_mode_enabled = false;
        settings.mouse_side_button_1_action = "vv_mode".to_string();

        assert_eq!(
            configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X1),
            Some(MouseSideBindingAction::VvMode)
        );
    }

    #[test]
    fn standard_mouse4_and_mouse5_bindings_stay_independent() {
        let mut settings = AppSettings::default();
        settings.mouse_side_button_enabled = true;
        settings.mouse_side_button_1_action = "quick_window".to_string();
        settings.mouse_side_button_2_action = "vv_mode".to_string();

        assert_eq!(
            configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X1),
            Some(MouseSideBindingAction::QuickWindow)
        );
        assert_eq!(
            configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X2),
            Some(MouseSideBindingAction::VvMode)
        );
    }
    #[test]
    fn note_side_binding_requires_both_plugin_and_binding_switches() {
        let mut settings = AppSettings::default();
        settings.mouse_side_button_enabled = true;
        settings.mouse_side_button_1_action = "notes".into();
        assert_eq!(configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X1), None);
        settings.notes_plugin_enabled = true;
        assert_eq!(configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X1), Some(MouseSideBindingAction::Notes));
        settings.mouse_side_button_enabled = false;
        assert_eq!(configured_mouse_side_button_action(&settings, platform_hook::MouseHookButton::X1), None);
    }
}
