use super::prelude::*;

const VV_POPUP_CLASS: &str = "ZsClipVvPopup";
const VV_IMM_POINT_MAX_X_DRIFT: i32 = 120;
const VV_IMM_POINT_MAX_Y_DRIFT: i32 = 180;
const VV_PREVIEW_HOVER_TIMER: usize = 1;

#[cfg(test)]
#[path = "vv_paint_tests.rs"]
mod paint_tests;

#[derive(Copy, Clone)]
struct VvOverlayAnchor {
    left: i32,
    edge_y: i32,
    align_bottom: bool,
    exact_rect: bool,
}

fn vv_choose_overlay_edge(
    top: i32,
    bottom: i32,
    popup_height: i32,
    work_area: &RECT,
) -> (i32, bool) {
    let below_space = work_area.bottom - bottom;
    let above_space = top - work_area.top;
    let align_bottom = below_space < popup_height && above_space > below_space;
    let edge_y = if align_bottom { top } else { bottom };
    (edge_y, align_bottom)
}

fn vv_anchor_within(
    anchor: &VvOverlayAnchor,
    reference: &VvOverlayAnchor,
    max_dx: i32,
    max_dy: i32,
) -> bool {
    (anchor.left - reference.left).abs() <= max_dx
        && (anchor.edge_y - reference.edge_y).abs() <= max_dy
}

fn vv_imm_point_anchor_is_plausible(
    anchor: &VvOverlayAnchor,
    caret_anchor: Option<&VvOverlayAnchor>,
    focus_anchor: Option<&VvOverlayAnchor>,
) -> bool {
    if anchor.exact_rect {
        return true;
    }
    if let Some(caret) = caret_anchor {
        if vv_anchor_within(
            anchor,
            caret,
            VV_IMM_POINT_MAX_X_DRIFT,
            VV_IMM_POINT_MAX_Y_DRIFT,
        ) {
            return true;
        }
        if let Some(focus) = focus_anchor {
            return vv_anchor_within(
                anchor,
                focus,
                VV_IMM_POINT_MAX_X_DRIFT + 60,
                VV_IMM_POINT_MAX_Y_DRIFT + 40,
            );
        }
        return false;
    }
    if let Some(focus) = focus_anchor {
        return vv_anchor_within(
            anchor,
            focus,
            VV_IMM_POINT_MAX_X_DRIFT + 60,
            VV_IMM_POINT_MAX_Y_DRIFT + 40,
        );
    }
    true
}

pub(super) fn vv_popup_resolved_group_id(state: &AppState, group_id: i64) -> i64 {
    let source_tab = normalize_source_tab(state.settings.vv_source_tab);
    if group_id > 0
        && state
            .groups_for_tab(source_tab)
            .iter()
            .any(|g| g.id == group_id)
    {
        group_id
    } else {
        0
    }
}

fn vv_popup_layout() -> MainVvPopupLayout {
    MainVvPopupLayout::default()
}

fn vv_popup_layout_for_window(hwnd: HWND) -> MainVvPopupLayout {
    let size = unsafe {
        let owner = if hwnd == current_vv_popup_hwnd() {
            platform_window::user_data(hwnd) as HWND
        } else {
            window_host_hwnds()[0]
        };
        let ptr = get_state_ptr(owner);
        if ptr.is_null() {
            12
        } else {
            (*ptr).settings.content_font_size()
        }
    };
    vv_popup_layout()
        .with_content_font_size(size)
        .scaled(unsafe { platform_dpi::layout_dpi_for_window(hwnd) })
}

unsafe fn draw_vv_popup_text_command(hdc: HDC, command: &MainVvPopupTextCommand, th: Theme) {
    let rect: RECT = command.rect.into();
    // The render plan has already converted this size to physical pixels for
    // the target monitor, so using the regular DPI-scaled font path here would
    // apply the monitor scale twice.
    draw_text_ex_px(
        hdc as _,
        &command.text,
        &rect,
        main_theme_role_color(command.color, th),
        command.size,
        command.bold,
        main_text_command_centered(command.horizontal_align),
        main_text_command_font(command.font),
    );
}

fn vv_popup_group_name(state: &AppState) -> String {
    let source_tab = normalize_source_tab(state.settings.vv_source_tab);
    let all_label = if source_tab == 0 {
        "全部记录"
    } else {
        "全部短语"
    };
    group_name_for_display(
        state.groups_for_tab(source_tab),
        state.vv_popup_group_id,
        all_label,
    )
}

fn vv_popup_rebuild_items(state: &mut AppState) {
    state.vv_popup_hover_index = None;
    state.vv_popup_preview_index = None;
    unsafe {
        super::vv_preview::hide_vv_preview();
    }
    let group_id = vv_popup_resolved_group_id(state, state.vv_popup_group_id);
    state.vv_popup_group_id = group_id;
    let source_tab = normalize_source_tab(state.settings.vv_source_tab);
    state.vv_popup_items =
        db_load_vv_popup_items(source_tab as i64, group_id, MAIN_VV_POPUP_MAX_ITEMS)
            .into_iter()
            .enumerate()
            .map(|(i, item)| VvPopupEntry { index: i + 1, item })
            .collect();
}

unsafe fn vv_popup_show_group_menu(hwnd: HWND, state: &AppState) -> Option<i64> {
    let source_tab = normalize_source_tab(state.settings.vv_source_tab);
    let groups = state.groups_for_tab(source_tab);
    let current_group_id = vv_popup_resolved_group_id(state, state.vv_popup_group_id);
    let plan =
        main_group_filter_menu_plan(current_group_id, groups, false, ClipKindFilter::All, &[]);
    let entries = main_group_filter_popup_entries(
        &plan,
        translate(if source_tab == 0 {
            "全部记录"
        } else {
            "全部短语"
        })
        .into_owned(),
    );
    let layout = platform_window::client_rect(hwnd)
        .map(|rc| vv_popup_layout_for_window(hwnd).with_width(rc.right - rc.left))
        .unwrap_or_else(|| vv_popup_layout_for_window(hwnd));
    let rect: RECT = layout.group_rect().into();
    let mut pt = POINT {
        x: rect.left,
        y: rect.bottom + 4,
    };
    platform_window::client_to_screen(hwnd, &mut pt);
    vv_set_popup_menu_active(true);
    let cmd = platform_menu::WindowsPopupMenuHost::new().present_popup_menu(
        hwnd,
        pt.x,
        pt.y,
        NativePopupMenuPlacement::TopLeft,
        &entries,
    );
    vv_set_popup_menu_active(false);
    match main_group_filter_selection_for_id(cmd) {
        Some(MainGroupFilterSelection::All) => Some(0),
        Some(MainGroupFilterSelection::Group { index }) => groups.get(index).map(|g| g.id),
        Some(MainGroupFilterSelection::Kind { .. }) => None,
        None => None,
    }
}

unsafe fn vv_popup_hwnd(main_hwnd: HWND) -> HWND {
    let raw = *VV_POPUP_HWND.get_or_init(|| {
        let layout = vv_popup_layout_for_window(main_hwnd);
        let mut host = WindowsTransientWindowHost::new(VV_POPUP_CLASS, Some(vv_popup_wnd_proc));
        match host.create_transient_window(NativeTransientWindowRequest {
            owner: main_hwnd,
            bounds: UiRect::new(0, 0, layout.width, layout.header_h + 24),
        }) {
            NativeTransientWindowPresentation::Created(handle) => handle as isize,
            NativeTransientWindowPresentation::Failed => 0,
        }
    });
    raw as HWND
}

pub(super) fn current_vv_popup_hwnd() -> HWND {
    VV_POPUP_HWND.get().copied().unwrap_or(0) as HWND
}

unsafe fn vv_thread_caret_anchor(
    target: HWND,
    popup_height: i32,
    work_area: &RECT,
) -> Option<VvOverlayAnchor> {
    let caret = WindowsTextCaretHost::new().thread_caret_anchor(target)?;
    if !caret.has_vertical_span() {
        return None;
    }
    let (edge_y, align_bottom) =
        vv_choose_overlay_edge(caret.top, caret.bottom, popup_height, work_area);
    Some(VvOverlayAnchor {
        left: caret.left,
        edge_y,
        align_bottom,
        exact_rect: true,
    })
}

unsafe fn vv_accessible_caret_anchor(
    focus_hwnd: HWND,
    popup_height: i32,
    work_area: &RECT,
) -> Option<VvOverlayAnchor> {
    let caret = WindowsTextCaretHost::new().accessible_caret_anchor(focus_hwnd)?;
    if !caret.has_vertical_span() {
        return None;
    }
    let (edge_y, align_bottom) =
        vv_choose_overlay_edge(caret.top, caret.bottom, popup_height, work_area);
    Some(VvOverlayAnchor {
        left: caret.left,
        edge_y,
        align_bottom,
        exact_rect: true,
    })
}

unsafe fn vv_imm_overlay_anchor(
    focus_hwnd: HWND,
    popup_height: i32,
    work_area: &RECT,
) -> Option<VvOverlayAnchor> {
    let mut ime_host = WindowsImeHost::new();
    for index in 0..=3 {
        match ime_host.candidate_anchor(focus_hwnd, index) {
            Some(NativeImeCandidateAnchor::CandidatePoint { position }) => {
                let (edge_y, align_bottom) =
                    vv_choose_overlay_edge(position.y, position.y, popup_height, work_area);
                return Some(VvOverlayAnchor {
                    left: position.x,
                    edge_y,
                    align_bottom,
                    exact_rect: false,
                });
            }
            Some(NativeImeCandidateAnchor::ExcludeRect { rect }) => {
                let (edge_y, align_bottom) =
                    vv_choose_overlay_edge(rect.top, rect.bottom, popup_height, work_area);
                return Some(VvOverlayAnchor {
                    left: rect.left,
                    edge_y,
                    align_bottom,
                    exact_rect: true,
                });
            }
            None => {}
        }
    }

    if let Some(anchor) = ime_host.composition_anchor(focus_hwnd) {
        match anchor {
            NativeImeCompositionAnchor::Point { position } => {
                let (edge_y, align_bottom) =
                    vv_choose_overlay_edge(position.y, position.y, popup_height, work_area);
                return Some(VvOverlayAnchor {
                    left: position.x,
                    edge_y,
                    align_bottom,
                    exact_rect: false,
                });
            }
            NativeImeCompositionAnchor::Rect { rect } => {
                let (edge_y, align_bottom) =
                    vv_choose_overlay_edge(rect.top, rect.bottom, popup_height, work_area);
                return Some(VvOverlayAnchor {
                    left: rect.left,
                    edge_y,
                    align_bottom,
                    exact_rect: true,
                });
            }
        }
    }

    None
}

unsafe fn vv_focus_rect_anchor(
    focus_hwnd: HWND,
    popup_height: i32,
    work_area: &RECT,
) -> Option<VvOverlayAnchor> {
    let max_width = (work_area.right - work_area.left) - 40;
    let anchor = WindowsTextCaretHost::new().focus_rect_anchor(focus_hwnd, max_width, 180)?;
    let (edge_y, align_bottom) =
        vv_choose_overlay_edge(anchor.top, anchor.bottom, popup_height, work_area);
    Some(VvOverlayAnchor {
        left: anchor.left,
        edge_y,
        align_bottom,
        exact_rect: true,
    })
}

unsafe fn vv_cursor_anchor(popup_height: i32, work_area: &RECT) -> Option<VvOverlayAnchor> {
    let anchor = WindowsTextCaretHost::new().cursor_anchor()?;
    let (edge_y, align_bottom) =
        vv_choose_overlay_edge(anchor.top, anchor.bottom, popup_height, work_area);
    Some(VvOverlayAnchor {
        left: anchor.left,
        edge_y,
        align_bottom,
        exact_rect: false,
    })
}

unsafe fn vv_focus_hwnd_for_target(target: HWND) -> HWND {
    WindowsTextCaretHost::new().focus_handle_for_target(target)
}

fn present_vv_popup_window(popup: HWND, bounds: UiRect) {
    let mut host = WindowsTransientWindowHost::new(VV_POPUP_CLASS, Some(vv_popup_wnd_proc));
    host.present_transient_window(popup, bounds);
}

fn hide_vv_popup_window(popup: HWND) {
    let mut host = WindowsTransientWindowHost::new(VV_POPUP_CLASS, Some(vv_popup_wnd_proc));
    host.hide_transient_window(popup);
}

pub(super) fn destroy_vv_popup_window(popup: HWND) {
    unsafe {
        super::vv_preview::destroy_vv_preview();
    }
    let mut host = WindowsTransientWindowHost::new(VV_POPUP_CLASS, Some(vv_popup_wnd_proc));
    host.destroy_transient_window(popup);
}

unsafe fn vv_popup_move_near_target(state: &AppState, popup: HWND) -> bool {
    if !platform_window::exists(popup) {
        return false;
    }
    let focus_hwnd = vv_focus_hwnd_for_target(state.vv_popup_target);
    if focus_hwnd.is_null() {
        return false;
    }
    let layout = vv_popup_layout_for_window(focus_hwnd);
    let mut wa = platform_monitor::nearest_work_rect_for_window(focus_hwnd);
    let height = layout.height(state.vv_popup_items.len());
    let caret_anchor = vv_accessible_caret_anchor(focus_hwnd, height, &wa)
        .or_else(|| vv_thread_caret_anchor(focus_hwnd, height, &wa));
    let focus_anchor = vv_focus_rect_anchor(focus_hwnd, height, &wa);
    let imm_anchor = vv_imm_overlay_anchor(focus_hwnd, height, &wa).filter(|anchor| {
        vv_imm_point_anchor_is_plausible(anchor, caret_anchor.as_ref(), focus_anchor.as_ref())
    });
    let anchor = imm_anchor
        .or(caret_anchor)
        .or(focus_anchor)
        .or_else(|| vv_cursor_anchor(height, &wa));
    let Some(anchor) = anchor else {
        return false;
    };
    wa = platform_monitor::nearest_work_rect_for_point(POINT {
        x: anchor.left,
        y: anchor.edge_y,
    });
    let mut x = anchor.left;
    let mut y = if anchor.align_bottom {
        anchor.edge_y - height
    } else {
        anchor.edge_y
    };
    if x + layout.width > wa.right {
        x = wa.right - layout.width;
    }
    if x < wa.left {
        x = wa.left;
    }
    if y < wa.top {
        y = wa.top;
    }
    if y + height > wa.bottom {
        y = wa.bottom - height;
    }
    present_vv_popup_window(popup, UiRect::new(x, y, x + layout.width, y + height));
    true
}

pub(super) unsafe fn vv_popup_sync_hook_state(visible: bool, target: HWND) {
    if let Ok(mut guard) = vv_hook_state().lock() {
        guard.popup_active = visible;
        guard.popup_target = if visible { target as isize } else { 0 };
        if !visible {
            guard.popup_menu_active = false;
            guard.popup_menu_grace_until = None;
            guard.last_was_v = false;
            guard.last_v_target = 0;
            guard.last_v_at = None;
        }
    }
}

pub(super) unsafe fn vv_popup_hide(hwnd: HWND, state: &mut AppState) {
    let owns_session = vv_hook_state().lock().is_ok_and(|mut hook| {
        if hook.session.id != state.vv_popup_session_id {
            return false;
        }
        if hook.session.active() {
            hook.session.cancel();
        }
        true
    });
    timer::stop(hwnd, ID_TIMER_VV_WATCH);
    timer::stop(hwnd, ID_TIMER_VV_SHOW);
    super::vv_preview::hide_vv_preview();
    state.vv_popup_hover_index = None;
    state.vv_popup_preview_index = None;
    state.vv_popup_visible = false;
    state.vv_popup_pending_target = null_mut();
    state.vv_popup_pending_retries = 0;
    state.vv_popup_target = null_mut();
    state.vv_popup_replaces_ime = false;
    state.vv_popup_trigger_text_visible = false;
    state.vv_popup_protection_revision = None;
    state.vv_popup_group_id = 0;
    state.vv_popup_items.clear();
    state.vv_popup_paint_buffer.clear();
    if owns_session {
        vv_popup_sync_hook_state(false, null_mut());
    }
    let popup = current_vv_popup_hwnd();
    if platform_window::exists(popup) {
        timer::stop(popup, VV_PREVIEW_HOVER_TIMER);
        hide_vv_popup_window(popup);
    }
    schedule_hidden_reclaim_after_activity(hwnd, state);
}

unsafe fn vv_abort_popup(hwnd: HWND, state: &mut AppState) {
    if state.vv_paste_guard.is_some() {
        cancel_queued_paste_attempt(hwnd, state);
        vv_finish_paste(state);
    }
    vv_popup_hide(hwnd, state);
}

// Raw Win32 messages carry the session in LPARAM; old queued messages cannot act on a new popup.
pub(super) unsafe fn vv_handle_session_message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> bool {
    use crate::app_core::vv_session::VvPhase;
    if !matches!(msg, WM_VV_SHOW | WM_VV_HIDE | WM_VV_SELECT) {
        return false;
    }
    if lparam == 0 {
        if msg == WM_VV_SHOW {
            vv_request_show(hwnd, wparam as HWND, false);
        }
        // Untagged cancellation remains available to the application's explicit shutdown routes.
        else if msg == WM_VV_HIDE {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                vv_abort_popup(hwnd, &mut *ptr);
            }
        }
        return true;
    }
    let id = lparam as u64;
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return true;
    }
    let state = &mut *ptr;
    let Ok(mut hook) = vv_hook_state().lock() else {
        return true;
    };
    if hook.session.id != id {
        super::vv_trace::event("message.reject.session",format_args!("msg={msg} message_sid={id} current_sid={}",hook.session.id));
        return true;
    }
    if msg == WM_VV_HIDE {
        if hook.popup_menu_active {
            windows_sys::Win32::UI::WindowsAndMessaging::EndMenu();
        }
        drop(hook);
        vv_abort_popup(hwnd, state);
        return true;
    }
    if !vv_input_revision_is_current(&hook) {
        super::vv_trace::event("message.reject.input_revision", format_args!("msg={msg} sid={id}"));
        hook.session.cancel();
        drop(hook);
        vv_abort_popup(hwnd, state);
        return true;
    }
    let target = hook.session.target as HWND;
    let focus = hook.session.focus as HWND;
    if platform_window::foreground() != target || vv_current_focus(target) != focus {
        super::vv_trace::event("message.reject.focus",format_args!("msg={msg} sid={id} target={:x} focus={:x} current_fg={:x} current_focus={:x}",target as usize,focus as usize,platform_window::foreground() as usize,vv_current_focus(target) as usize));
        hook.session.cancel();
        drop(hook);
        vv_abort_popup(hwnd, state);
        return true;
    }
    if msg == WM_VV_SHOW {
        if hook.session.phase != VvPhase::Pending {
            return true;
        }
        if state.vv_popup_session_id != id {
            drop(hook);
            vv_popup_hide(hwnd, state);
            state.vv_popup_session_id = id;
            let Ok(current) = vv_hook_state().lock() else {
                return true;
            };
            hook = current;
            if hook.session.id != id || hook.session.phase != VvPhase::Pending
                || !vv_input_revision_is_current(&hook)
            {
                return true;
            }
        }
        state.vv_popup_session_id = id;
        state.vv_popup_focus = focus;
        state.vv_paste_guard = None;
        drop(hook);
        handle_main_application_event(
            hwnd,
            ApplicationEvent::VvShowRequested {
                target: NativeWindowToken(target as usize),
            },
        );
    } else {
        if state.vv_popup_session_id != id
            || !state.vv_popup_visible
        {
            super::vv_trace::event("message.reject.selection_state",format_args!("sid={id} phase={:?} state_sid={} visible={}",hook.session.phase,state.vv_popup_session_id,state.vv_popup_visible));
            return true;
        }
        drop(hook);
        handle_vv_select(hwnd, state, wparam);
    }
    true
}

pub(super) unsafe fn vv_session_target_current(state: &AppState, pending: bool) -> bool {
    use crate::app_core::vv_session::VvPhase;
    let target = if pending {
        state.vv_popup_pending_target
    } else {
        state.vv_popup_target
    };
    (pending
        || state.vv_popup_protection_revision.is_some()
            && state.vv_popup_protection_revision
                == crate::db_runtime::search_protection_revision().ok())
        && platform_window::foreground() == target
        && vv_current_focus(target) == state.vv_popup_focus
        && vv_hook_state().lock().is_ok_and(|hook| {
            vv_input_revision_is_current(&hook) && hook.session.matches(
                state.vv_popup_session_id,
                target as usize,
                state.vv_popup_focus as usize,
            ) && if pending {
                hook.session.phase == VvPhase::Pending
            } else {
                matches!(hook.session.phase, VvPhase::Visible | VvPhase::Selected)
            }
        })
}

pub(super) unsafe fn vv_commit_visible_selection(state: &AppState, index: usize) -> bool {
    if !state.vv_popup_visible || !vv_session_target_current(state, false) {
        return false;
    }
    vv_hook_state().lock().is_ok_and(|mut hook| {
        hook.session.accept_selection(state.vv_popup_session_id, index, state.vv_popup_items.len())
    })
}

pub(super) unsafe fn vv_prepare_selection(state: &AppState) -> Option<u8> {
    use crate::app_core::vv_session::VvPhase;
    if state.vv_popup_protection_revision.is_none()
        || state.vv_popup_protection_revision
            != crate::db_runtime::search_protection_revision().ok()
        || !state.vv_popup_visible
        || platform_window::foreground() != state.vv_popup_target
        || vv_current_focus(state.vv_popup_target) != state.vv_popup_focus
    {
        return None;
    }
    let hook = vv_hook_state().lock().ok()?;
    if !vv_input_revision_is_current(&hook) || !hook.session.matches(
        state.vv_popup_session_id,
        state.vv_popup_target as usize,
        state.vv_popup_focus as usize,
    ) || hook.session.phase != VvPhase::Selected
    {
        return None;
    }
    let triggered_by_text = hook.session.triggered_by_text;
    drop(hook);
    let literal_trigger_confirmed = state.vv_popup_trigger_text_visible
        && WindowsImeHost::new().input_mode(state.vv_popup_focus)
            == WindowsImeInputMode::Alphanumeric;
    if !vv_session_target_current(state, false) {
        return None;
    }
    let cleanup = crate::app_core::vv_session::vv_selection_cleanup(
        triggered_by_text,
        literal_trigger_confirmed,
        || WindowsImeHost::new().cancel_exact_vv_composition(state.vv_popup_focus),
    );
    super::vv_trace::event("selection.cleanup",format_args!("sid={} strategy={cleanup:?} literal_confirmed={literal_trigger_confirmed}",state.vv_popup_session_id));
    Some(cleanup.backspaces())
}

/// An aborted selection is terminal, unlike hiding the popup before a valid deferred paste.
pub(super) fn vv_cancel_failed_selection(state: &mut AppState) {
    let id = state.vv_popup_session_id;
    if let Ok(mut hook) = vv_hook_state().lock() {
        if hook.session.cancel_selection(id) {
            hook.popup_active = false;
            hook.popup_target = 0;
            hook.last_was_v = false;
            hook.last_v_at = None;
        }
    }
    if state
        .vv_paste_guard
        .is_some_and(|(guard_id, _, _)| guard_id == id)
    {
        state.vv_paste_guard = None;
    }
}

fn vv_trigger_needs_ime_exit(triggered_by_text: bool, mode: WindowsImeInputMode) -> bool {
    triggered_by_text && mode == WindowsImeInputMode::Native
}

pub(super) unsafe fn vv_popup_show(hwnd: HWND, state: &mut AppState, target: HWND) -> bool {
    if state.app_data_generation != crate::db_runtime::current_app_data_generation() {
        return false;
    }
    if !vv_session_target_current(state, true) {
        return false;
    }
    state.vv_popup_group_id = vv_popup_resolved_group_id(state, state.settings.vv_group_id);
    let protection = crate::db_runtime::search_protection_revision().ok();
    vv_popup_rebuild_items(state);
    state.vv_popup_protection_revision = protection.filter(|before| {
        Some(before)
            == crate::db_runtime::search_protection_revision()
                .ok()
                .as_ref()
    });
    if state.vv_popup_protection_revision.is_none() {
        vv_popup_hide(hwnd, state);
        return false;
    }
    state.vv_popup_target = target;
    state.vv_popup_pending_retries = 0;
    state.vv_popup_visible = true;
    timer::start(hwnd, ID_TIMER_VV_WATCH, 500);
    state.vv_popup_replaces_ime = false;
    state.vv_popup_trigger_text_visible = false;
    if !vv_hook_state().lock().is_ok_and(|mut hook| {
        hook.session
            .show(state.vv_popup_session_id, state.vv_popup_items.len())
    }) {
        vv_popup_hide(hwnd, state);
        return false;
    }
    vv_popup_sync_hook_state(true, target);
    super::vv_trace::snapshot("popup.visible",state);
    let popup = vv_popup_hwnd(hwnd);
    if !vv_popup_move_near_target(state, popup) {
        vv_popup_hide(hwnd, state);
        return false;
    }
    let input_mode = WindowsImeHost::new().input_mode(state.vv_popup_focus);
    if !vv_session_target_current(state, false) {
        vv_popup_hide(hwnd, state);
        return false;
    }
    let triggered_by_text = vv_hook_state().lock().is_ok_and(|hook| {
        hook.session.id == state.vv_popup_session_id && hook.session.triggered_by_text
    });
    super::vv_trace::event("popup.input_mode", format_args!(
        "sid={} mode={input_mode:?} text_triggered={triggered_by_text}", state.vv_popup_session_id,
    ));
    if vv_trigger_needs_ime_exit(triggered_by_text, input_mode) {
        // An observed native IME can keep consuming shortcuts during composition.
        // Never use an unknown mode to authorize Escape in the target editor.
        if !vv_session_target_current(state, false)
            || platform_input::paste_command_modifiers_down()
        {
            vv_popup_hide(hwnd, state);
            return false;
        }
        super::vv_trace::event("popup.ime_exit", format_args!(
            "sid={} mode={input_mode:?} target={:x} focus={:x}",
            state.vv_popup_session_id, target as usize, state.vv_popup_focus as usize,
        ));
        send_escape_key();
        if !vv_session_target_current(state, false) {
            vv_popup_hide(hwnd, state);
            return false;
        }
    }
    state.vv_popup_trigger_text_visible = input_mode == WindowsImeInputMode::Alphanumeric;
    platform_gdi::invalidate_rect(popup, null(), 0);
    let _ = vv_popup_move_near_target(state, popup);
    true
}

#[cfg(test)]
mod ime_presentation_tests {
    use super::*;

    #[test]
    fn text_trigger_exits_only_observed_native_ime_before_selection() {
        assert!(vv_trigger_needs_ime_exit(true, WindowsImeInputMode::Native));
        assert!(!vv_trigger_needs_ime_exit(true, WindowsImeInputMode::Unknown));
        assert!(!vv_trigger_needs_ime_exit(true, WindowsImeInputMode::Alphanumeric));
    }

    #[test]
    fn non_text_invocation_does_not_inject_escape() {
        for mode in [WindowsImeInputMode::Native, WindowsImeInputMode::Unknown,
            WindowsImeInputMode::Alphanumeric]
        {
            assert!(!vv_trigger_needs_ime_exit(false, mode));
        }
    }
}

unsafe extern "system" fn vv_popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam as *const CREATESTRUCTW);
            platform_window::set_user_data(hwnd, cs.lpCreateParams as isize);
            platform_appearance::set_rounded_corners(hwnd);
            1
        }
        // The complete frame is painted off-screen. Erasing the target first
        // exposes an empty popup on Win10 when the highlight changes rows.
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let main_hwnd = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main_hwnd);
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = platform_gdi::begin_paint(hwnd, &mut ps);
            if !hdc.is_null() && !ptr.is_null() {
                let state = &mut *ptr;
                if state.vv_popup_protection_revision.is_none()
                    || state.vv_popup_protection_revision
                        != crate::db_runtime::search_protection_revision().ok()
                {
                    vv_popup_hide(main_hwnd, &mut *ptr);
                    platform_gdi::end_paint(hwnd, &ps);
                    return 0;
                }
                let th = Theme::default();
                let rc = platform_window::client_rect(hwnd).unwrap_or_else(|| zeroed());
                let target = hdc;
                let hdc = state.vv_popup_paint_buffer
                    .ensure(target, rc.right - rc.left, rc.bottom - rc.top)
                    .unwrap_or(target);
                let _renderer = (hdc != target).then(|| {
                    state.vv_popup_paint_buffer.bind_renderer(platform_dpi::layout_dpi_for_window(hwnd))
                });
                let layout =
                    vv_popup_layout_for_window(hwnd).with_width((rc.right - rc.left).max(1));
                let bg = platform_gdi::create_solid_brush(th.surface);
                platform_gdi::fill_rect(hdc, &rc, bg);
                platform_gdi::delete_object(bg as _);
                let strings = MainVvPopupRenderStrings {
                    title: tr("VV 模式", "VV Mode").to_string(),
                    hint: tr(
                        "1–9 粘贴 · ↑↓ 预览 · Esc 取消",
                        "1–9 paste · ↑↓ preview · Esc cancel",
                    )
                    .to_string(),
                    empty: tr("当前分组暂无记录", "No records in this group").to_string(),
                };
                let render_items = state
                    .vv_popup_items
                    .iter()
                    .map(|entry| {
                        let label = if entry.item.kind == ClipKind::Image {
                            format_created_at_local(&entry.item.created_at, &entry.item.preview)
                        } else {
                            entry.item.display_title_with_preference(state.settings.phrase_titles_enabled).to_string()
                        };
                        MainVvPopupRenderItem {
                            index: entry.index,
                            label,
                        }
                    })
                    .collect::<Vec<_>>();
                let plan = layout.render_plan(
                    rc.into(),
                    &strings,
                    &vv_popup_group_name(state),
                    &render_items,
                );
                #[cfg(feature = "vv-paste")]
                {
                    let vv_select_specs = crate::app_core::native_host_vv_select_specs(
                        &plan,
                        rc.right - rc.left,
                        rc.bottom - rc.top,
                    );
                    debug_assert_eq!(vv_select_specs.len(), render_items.len());
                    for (index, spec) in vv_select_specs.iter().enumerate() {
                        debug_assert_eq!(spec.action.index, index);
                    }
                }
                for (position, command) in plan.paint_commands.into_iter().enumerate() {
                    draw_main_paint_command(hdc, command, th);
                    if position == 0 {
                        if let Some(index) =
                            state.vv_popup_preview_index.or(state.vv_popup_hover_index)
                        {
                            let rect: RECT = layout.row_rect(index).into();
                            draw_round_fill(hdc as _, &rect, th.item_hover, 6);
                        }
                    }
                }
                for command in &plan.text_commands {
                    draw_vv_popup_text_command(hdc, command, th);
                }
                if hdc != target {
                    platform_gdi::copy_bits(target, 0, 0, rc.right - rc.left,
                        rc.bottom - rc.top, hdc, 0, 0);
                }
            }
            platform_gdi::end_paint(hwnd, &ps);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_NCHITTEST => HTCLIENT as LRESULT,
        WM_MOUSEMOVE => {
            let main = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main);
            if !ptr.is_null() {
                let state = &mut *ptr;
                let layout = vv_popup_layout_for_window(hwnd);
                let index = match layout.hit_test(
                    get_x_lparam(lparam),
                    get_y_lparam(lparam),
                    state.vv_popup_items.len(),
                ) {
                    MainVvPopupHit::Row(i) => Some(i),
                    _ => None,
                };
                if index != state.vv_popup_hover_index {
                    state.vv_popup_hover_index = index;
                    timer::stop(hwnd, VV_PREVIEW_HOVER_TIMER);
                    if index.is_some() {
                        timer::start(hwnd, VV_PREVIEW_HOVER_TIMER, 200);
                    }
                    platform_gdi::invalidate_rect(hwnd, null(), 0);
                }
                platform_input::track_mouse_leave(hwnd);
            }
            0
        }
        windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => {
            timer::stop(hwnd, VV_PREVIEW_HOVER_TIMER);
            let ptr = get_state_ptr(platform_window::user_data(hwnd) as HWND);
            if !ptr.is_null() {
                (*ptr).vv_popup_hover_index = None;
            }
            platform_gdi::invalidate_rect(hwnd, null(), 0);
            0
        }
        WM_TIMER if wparam == VV_PREVIEW_HOVER_TIMER => {
            timer::stop(hwnd, VV_PREVIEW_HOVER_TIMER);
            let main = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main);
            if !ptr.is_null() && vv_session_target_current(&*ptr, false) {
                if let Some(index) = (*ptr).vv_popup_hover_index {
                    super::vv_preview::request_vv_preview(main, &mut *ptr, index);
                }
                platform_gdi::invalidate_rect(hwnd, null(), 0);
            }
            0
        }
        WM_VV_PREVIEW_NAV | WM_VV_PREVIEW_SCROLL => {
            let main = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main);
            if !ptr.is_null()
                && (*ptr).vv_popup_session_id == lparam as u64
                && vv_session_target_current(&*ptr, false)
            {
                if msg == WM_VV_PREVIEW_SCROLL {
                    super::vv_preview::scroll_vv_preview(wparam as i32);
                } else {
                    let state = &mut *ptr;
                    let count = state.vv_popup_items.len();
                    if count > 0 {
                        let index = state
                            .vv_popup_preview_index
                            .map(|i| (i as i32 + wparam as i32).rem_euclid(count as i32) as usize)
                            .unwrap_or(if (wparam as i32) < 0 { count - 1 } else { 0 });
                        super::vv_preview::request_vv_preview(main, state, index);
                        platform_gdi::invalidate_rect(hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let main_hwnd = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main_hwnd);
            if ptr.is_null() {
                return 0;
            }
            let state = &mut *ptr;
            super::vv_trace::snapshot("popup.mouse_up",state);
            let x = get_x_lparam(lparam);
            let y = get_y_lparam(lparam);
            let layout = platform_window::client_rect(hwnd)
                .map(|rc| vv_popup_layout_for_window(hwnd).with_width(rc.right - rc.left))
                .unwrap_or_else(|| vv_popup_layout_for_window(hwnd));
            match layout.hit_test(x, y, state.vv_popup_items.len()) {
                MainVvPopupHit::Group => {
                    if let Some(group_id) = vv_popup_show_group_menu(hwnd, state) {
                        state.vv_popup_group_id = vv_popup_resolved_group_id(state, group_id);
                        vv_popup_rebuild_items(state);
                        if let Ok(mut hook) = vv_hook_state().lock() {
                            hook.session.candidates = state.vv_popup_items.len().min(9);
                        }
                        let _ = WindowsPasteTargetHost::new()
                            .force_paste_target_foreground(state.vv_popup_target);
                        vv_popup_sync_hook_state(true, state.vv_popup_target);
                        vv_popup_move_near_target(state, hwnd);
                        platform_gdi::invalidate_rect(hwnd, null(), 1);
                        let _ = vv_popup_move_near_target(state, hwnd);
                    }
                }
                MainVvPopupHit::Row(row) => {
                    super::vv_trace::event("popup.mouse_select",format_args!("sid={} row={row} visible={}",state.vv_popup_session_id,state.vv_popup_visible));
                    if state.vv_popup_visible {
                        platform_window::post_hwnd_message(
                            main_hwnd,
                            WM_VV_SELECT,
                            row,
                            state.vv_popup_session_id as isize,
                        );
                    }
                }
                MainVvPopupHit::None => {}
            }
            0
        }
        WM_SIZE => {
            platform_gdi::invalidate_rect(hwnd, null(), 1);
            0
        }
        WM_DPICHANGED => {
            let main_hwnd = platform_window::user_data(hwnd) as HWND;
            let ptr = get_state_ptr(main_hwnd);
            if !ptr.is_null() && (*ptr).vv_popup_visible {
                let _ = vv_popup_move_near_target(&*ptr, hwnd);
            }
            platform_gdi::invalidate_rect(hwnd, null(), 1);
            0
        }
        _ => platform_window::default_window_proc(hwnd, msg, wparam, lparam),
    }
}
