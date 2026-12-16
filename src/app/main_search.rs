use super::prelude::*;

const SEARCH_DEBOUNCE_MS: u32 = 150;
const SEARCH_IDLE_DEBOUNCE_MS: u32 = 75;
const SEARCH_NEXT_TICK_MS: u32 = 1;

pub(crate) unsafe fn layout_children(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    let plan = state.layout().search_host_plan(state.search_on);
    let mut search_host = WindowsMainSearchControlHost::new();
    search_host.set_search_bounds(state.search_hwnd, plan.input_rect);
    search_host.set_search_visible(state.search_hwnd, plan.visible);
}

pub(super) unsafe fn refresh_search_font(state: &mut AppState) {
    let old_font = state.search_font;
    let request = NativeMainSearchStyleRequest {
        handle: state.search_hwnd,
        font_family: ui_text_font_family().to_string(),
        font_px: platform_dpi::scale_for_window(state.hwnd,
            if state.settings.content_font_size == 0 { 14 } else { state.settings.content_font_size() }),
        previous_resource: (!old_font.is_null()).then_some(old_font),
    };
    match WindowsMainSearchControlHost::new().apply_search_style(request) {
        NativeMainSearchStylePresentation::Applied(resource) => {
            state.search_font = resource.unwrap_or(null_mut());
        }
        NativeMainSearchStylePresentation::Failed => {
            state.search_font = null_mut();
        }
    }
}

pub(crate) unsafe fn reset_search_ui_state(state: &mut AppState) {
    let Some(plan) = state.list.search_reset_plan() else {
        return;
    };
    if !state.hwnd.is_null() && state.search_debounce_timer {
        stop_search_debounce_timer(state.hwnd, state);
    }
    state.list.apply_search_reset_plan(plan);
    state.search_composing = false;
    WindowsMainSearchControlHost::new().set_search_text(state.search_hwnd, "");
    state.refilter();
    if !state.hwnd.is_null() {
        layout_children(state.hwnd);
        repaint_main_window(state.hwnd, true);
    }
}

pub(crate) unsafe fn prepare_search_ui_for_show(hwnd: HWND, state: &mut AppState) {
    if state.settings.persistent_search_box {
        state.search_on = true;
        layout_children(hwnd);
        repaint_main_window(hwnd, false);
    } else {
        reset_search_ui_state(state);
    }
}

pub(super) unsafe fn activate_window_for_search_input(hwnd: HWND, state: &mut AppState) {
    let mut main_window_host = WindowsMainWindowHost::new(Some(wnd_proc));
    main_window_host.set_main_window_activation_policy(hwnd, true);
    main_window_host.activate_main_window(hwnd);
    WindowsMainSearchControlHost::new().focus_search(state.search_hwnd);
}

pub(super) unsafe fn search_visibility_plan_for_request(
    state: &AppState,
    request: MainSearchVisibilityRequest,
) -> MainSearchVisibilityPlan {
    main_search_visibility_plan(MainSearchVisibilityInput {
        request,
        search_on: state.search_on,
        search_text_empty: state.search_text.is_empty(),
        persistent_search_box: state.settings.persistent_search_box,
        main_window_noactivate: state.main_window_noactivate,
        quick_window: state.role == WindowRole::Quick,
    })
}

pub(super) unsafe fn apply_search_visibility_plan(
    hwnd: HWND,
    state: &mut AppState,
    plan: MainSearchVisibilityPlan,
) {
    if plan.stop_debounce_timer && state.search_debounce_timer {
        stop_search_debounce_timer(hwnd, state);
    }
    state.search_on = plan.search_on;
    if plan.clear_search_text {
        state.search_composing = false;
        state.search_text.clear();
        WindowsMainSearchControlHost::new().set_search_text(state.search_hwnd, "");
    }
    if plan.clear_selection {
        state.list.clear_selection();
    }
    if plan.refilter {
        state.refilter();
    }
    if plan.relayout {
        layout_children(hwnd);
    }
    if plan.activate_window {
        activate_window_for_search_input(hwnd, state);
    } else if matches!(
        plan.action,
        crate::app_core::MainSearchVisibilityAction::Open
    ) {
        WindowsMainSearchControlHost::new().focus_search(state.search_hwnd);
    }
    if plan.invalidate {
        repaint_main_window(hwnd, true);
    }
}

pub(super) unsafe fn close_search_ui(hwnd: HWND, state: &mut AppState) {
    let plan = search_visibility_plan_for_request(state, MainSearchVisibilityRequest::Close);
    apply_search_visibility_plan(hwnd, state, plan);
}

unsafe fn dismiss_search_overlays(hwnd: HWND, state: &mut AppState) {
    cancel_hover_request(hwnd);
    hide_hover_preview();
    state.hover_idx = -1;
    state.hover_quick_action = None;
    state.scroll_date_hint_until = None;
}

fn schedule_search(hwnd: HWND, state: &mut AppState, delay: u32) {
    start_flagged_timer(hwnd, ID_TIMER_SEARCH_DEBOUNCE, delay, &mut state.search_debounce_timer);
}

pub(super) unsafe fn search_composition_changed(hwnd: HWND, edit: HWND, composing: bool) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() || (*ptr).search_hwnd != edit {
        return;
    }
    set_search_composition(hwnd, &mut *ptr, composing);
}

unsafe fn set_search_composition(hwnd: HWND, state: &mut AppState, composing: bool) {
    if !state.search_on || state.search_composing == composing {
        return;
    }
    state.search_composing = composing;
    if composing {
        stop_search_debounce_timer(hwnd, state);
        dismiss_search_overlays(hwnd, state);
    } else if state.active_load_state().query.as_ref()
        != Some(&state.desired_query_for_tab(state.tab_index))
    {
        // The IME has already coalesced the keystrokes. Let EDIT finish
        // dispatching this commit before asking for the new page.
        schedule_search(hwnd, state, SEARCH_NEXT_TICK_MS);
    }
    repaint_main_window(hwnd, false);
}

pub(super) unsafe fn handle_search_control_command(
    hwnd: HWND,
    state: &mut AppState,
    id: usize,
    notification: u16,
) -> bool {
    if id != IDC_SEARCH as usize {
        return false;
    }
    match u32::from(notification) {
        EN_SETFOCUS => {
            dismiss_search_overlays(hwnd, state);
            repaint_main_window(hwnd, false);
            true
        }
        EN_KILLFOCUS => {
            set_search_composition(hwnd, state, false);
            true
        }
        EN_CHANGE => {
            let search_text = WindowsMainSearchControlHost::new().search_text(state.search_hwnd);
            // A programmatic reset also sends EN_CHANGE synchronously.
            if state.search_text == search_text {
                return true;
            }
            let already_pending = state.search_debounce_timer || state.search_composing;
            let replacing_query = state.active_load_state().loading;
            state.search_text = search_text;
            // Invalidate immediately, not after debounce: an older result must
            // never become selectable while the edit already shows a new query.
            let tab = state.tab_index;
            state.invalidate_tab_query(tab, false);
            mark_latest_page_request(hwnd as isize, tab, state.active_load_state().request_seq);
            state.clear_selection();
            dismiss_search_overlays(hwnd, state);
            if !state.search_composing {
                let delay = if state.search_text.trim().is_empty() {
                    SEARCH_NEXT_TICK_MS
                } else if replacing_query {
                    SEARCH_DEBOUNCE_MS
                } else {
                    SEARCH_IDLE_DEBOUNCE_MS
                };
                schedule_search(hwnd, state, delay);
            }
            // EDIT repaints its own text. The old page only needs one redraw
            // per burst to clear selection and mark the search as pending.
            if !already_pending {
                repaint_main_window(hwnd, false);
            }
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn focus_search_on_show(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if state.settings.direct_search && state.hotkey_passthrough_edit.is_null()
        && !state.plain_text_paste_mode
    {
        let plan = search_visibility_plan_for_request(state, MainSearchVisibilityRequest::Open);
        apply_search_visibility_plan(hwnd, state, plan);
    }
}

pub(super) unsafe fn route_search_input_message(message: &MSG) -> bool {
    if !matches!(message.message, WM_KEYDOWN | WM_CHAR) {
        return false;
    }
    let root = platform_window::root_ancestor(message.hwnd);
    if !is_app_window(root) {
        return false;
    }
    let state = get_state_ptr(root);
    if state.is_null() {
        return false;
    }
    let state = &mut *state;
    if message.hwnd == root && message.message == WM_CHAR && message.wParam >= 0x20
        && message.wParam != 0x7f && !state.main_window_noactivate
        && !super::secret_vault_ui::has_main_view(root)
    {
        let plan = search_visibility_plan_for_request(state, MainSearchVisibilityRequest::Open);
        apply_search_visibility_plan(root, state, plan);
        platform_window::send_message(state.search_hwnd, WM_CHAR, message.wParam, message.lParam);
        return true;
    }
    if state.search_hwnd != message.hwnd || state.search_composing || message.message != WM_KEYDOWN {
        return false;
    }
    let action = main_shortcut_action(
        hotkey::shortcut_key_from_vk(message.wParam as u32),
        hotkey::shortcut_modifiers_from_pressed_state(),
    );
    match action {
        Some(MainShortcutAction::ActivateSelection) if state.search_results_pending() => {
            // A quick Enter submits only. Never paste a previous page, even
            // when a key repeats while the worker is still running.
            if state.search_debounce_timer || state.active_load_state().error.is_some() {
                stop_search_debounce_timer(root, state);
                apply_search_filter(root, state);
            }
        }
        Some(MainShortcutAction::ActivateSelection) if message.lParam & (1 << 30) != 0 => {}
        Some(action @ (MainShortcutAction::MoveSelection { extend: false, .. }
            | MainShortcutAction::ActivateSelection | MainShortcutAction::ToggleSearch)) => {
            execute_main_shortcut_action(root, state, action);
        }
        _ => return false,
    }
    true
}

pub(super) unsafe fn refresh_search_theme_resources(state: &mut AppState) {
    if !state.search_brush.is_null() {
        platform_gdi::delete_object(state.search_brush as _);
    }
    state.search_brush = platform_gdi::create_solid_brush(state.theme.control_bg) as _;
    if !state.search_hwnd.is_null() {
        platform_gdi::invalidate_rect(state.search_hwnd, null(), 1);
    }
}

pub(super) unsafe fn main_search_control_color(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return None;
    }
    let state = &mut *ptr;
    if lparam as HWND != state.search_hwnd {
        return None;
    }
    if state.search_brush.is_null() {
        refresh_search_theme_resources(state);
    }
    let hdc = wparam as HDC;
    platform_gdi::set_bk_mode(hdc, 2);
    platform_gdi::set_bk_color(hdc, state.theme.control_bg);
    platform_gdi::set_text_color(hdc, state.theme.text);
    Some(state.search_brush as LRESULT)
}
