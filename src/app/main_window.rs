use super::prelude::*;

const HIDDEN_MEMORY_RECLAIM_DELAY_MS: u32 = 800;
const HIDDEN_MEMORY_RECLAIM_RETRY_MS: u32 = 1_000;
const IDLE_WORKING_SET_DELAY_MS: u32 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HiddenWorkingSetTrimResult {
    Trimmed,
    Failed,
    AppWindowVisible,
    TransientWindowVisible,
    PastePending,
}

unsafe fn reclaim_window_state_memory(hwnd: HWND, state: &mut AppState) {
    super::secret_vault_ui::close_main_view(hwnd);
    hide_hover_preview();
    release_hover_preview_memory();
    state.clear_payload_cache();
    crate::win_ui_render::release_idle_memory();
    #[cfg(feature = "lan-sync")]
    if !state.settings.lan_sync_enabled {
        lan_sync::release_idle_memory();
    }
}

unsafe fn reclaim_hidden_peer_window_memory(current_hwnd: HWND) {
    for hwnd in window_host_hwnds() {
        if !platform_window::exists(hwnd)
            || hwnd == current_hwnd
            || window_counts_as_visible_for_memory_reclaim(hwnd)
        {
            continue;
        }
        let ptr = get_state_ptr(hwnd);
        if !ptr.is_null() {
            reclaim_window_state_memory(hwnd, &mut *ptr);
        }
    }
}

pub(super) unsafe fn reclaim_hidden_window_memory(hwnd: HWND, state: &mut AppState) {
    // This entry point is also called directly on minimization, before the
    // deferred timer. Shared preview/cache resources belong to every host.
    if main_or_settings_window_blocks_hidden_reclaim() || transient_window_blocks_hidden_reclaim()
        || pending_paste_blocks_hidden_reclaim() {return;}
    reclaim_window_state_memory(hwnd, state);
    reclaim_hidden_peer_window_memory(hwnd);
}

pub(super) fn window_counts_as_visible_for_memory_reclaim(hwnd: HWND) -> bool {
    let visible=platform_window::exists(hwnd)
        && platform_window::is_visible(hwnd)
        && !platform_window::is_minimized(hwnd);
    if visible && window_host_hwnds().contains(&hwnd) {
        let ptr=unsafe{get_state_ptr(hwnd)};
        if !ptr.is_null() && unsafe{(*ptr).edge_hidden&&(*ptr).edge_anim_until.is_none()&&!(*ptr).window_interactive_move}{return false;}
    }
    visible
}

pub(super) unsafe fn main_or_settings_window_blocks_hidden_reclaim() -> bool {
    if super::notes_window::is_visible() { return true; }
    window_host_hwnds().into_iter().any(|hwnd| {
        if window_counts_as_visible_for_memory_reclaim(hwnd) {return true;}
        let state=get_state_ptr(hwnd);
        !state.is_null() && window_counts_as_visible_for_memory_reclaim((*state).settings_hwnd)
    })
}

pub(super) fn transient_window_blocks_hidden_reclaim() -> bool {
    window_counts_as_visible_for_memory_reclaim(current_vv_popup_hwnd())
        || platform_window::current_process_has_visible_window_excluding(&window_host_hwnds())
}

pub(super) unsafe fn pending_paste_blocks_hidden_reclaim() -> bool {
    window_host_hwnds().into_iter().any(|hwnd| {
        let ptr = get_state_ptr(hwnd);
        !ptr.is_null() && {
            let state = &*ptr;
            state.vv_paste_guard.is_some()
                || !state.paste_target_override.is_null()
                || state.pending_image_paste_generation.is_some()
                || state.pending_paste_completion.is_some()
                || !state.vv_popup_pending_target.is_null()
        }
    })
}

/// Rearm once after hidden background work or a settings window is closed.
/// Visible hosts resume reclamation through their own hide/close lifecycle.
pub(super) unsafe fn schedule_hidden_reclaim_after_activity(hwnd: HWND, state: &mut AppState) {
    if platform_window::exists(hwnd)
        && !window_counts_as_visible_for_memory_reclaim(hwnd)
        && !main_or_settings_window_blocks_hidden_reclaim()
        && !window_counts_as_visible_for_memory_reclaim(current_vv_popup_hwnd())
        && !pending_paste_blocks_hidden_reclaim()
    {
        schedule_hidden_memory_reclaim(hwnd,state);
    }
}

/// Crate-level preview windows can notify the owning UI after dropping a late
/// payload. One hidden host owns the deferred process-wide reclamation attempt.
pub(crate) unsafe fn schedule_hidden_memory_reclaim_after_activity() {
    if main_or_settings_window_blocks_hidden_reclaim() || pending_paste_blocks_hidden_reclaim()
        || window_counts_as_visible_for_memory_reclaim(current_vv_popup_hwnd()) {return;}
    for hwnd in window_host_hwnds() {
        if !platform_window::exists(hwnd) || window_counts_as_visible_for_memory_reclaim(hwnd) {continue;}
        let state=get_state_ptr(hwnd);
        if !state.is_null() {
            schedule_hidden_reclaim_after_activity(hwnd,&mut *state);
            break;
        }
    }
}

pub(super) unsafe fn trim_hidden_process_working_set() -> HiddenWorkingSetTrimResult {
    if pending_paste_blocks_hidden_reclaim() {
        return HiddenWorkingSetTrimResult::PastePending;
    }
    for hwnd in window_host_hwnds() {
        if window_counts_as_visible_for_memory_reclaim(hwnd) {
            return HiddenWorkingSetTrimResult::AppWindowVisible;
        }
        let ptr = get_state_ptr(hwnd);
        if !ptr.is_null() && window_counts_as_visible_for_memory_reclaim((*ptr).settings_hwnd) {
            return HiddenWorkingSetTrimResult::TransientWindowVisible;
        }
    }
    if transient_window_blocks_hidden_reclaim() {
        return HiddenWorkingSetTrimResult::TransientWindowVisible;
    }
    if platform_process::trim_current_working_set() {
        HiddenWorkingSetTrimResult::Trimmed
    } else {
        HiddenWorkingSetTrimResult::Failed
    }
}

pub(super) unsafe fn schedule_hidden_memory_reclaim(hwnd: HWND, state: &mut AppState) {
    cancel_idle_working_set_trim();
    start_flagged_timer(
        hwnd,
        ID_TIMER_HIDDEN_RECLAIM,
        HIDDEN_MEMORY_RECLAIM_DELAY_MS,
        &mut state.hidden_reclaim_timer,
    );
}

pub(super) unsafe fn retry_hidden_memory_reclaim(hwnd: HWND, state: &mut AppState) {
    start_flagged_timer(
        hwnd,
        ID_TIMER_HIDDEN_RECLAIM,
        HIDDEN_MEMORY_RECLAIM_RETRY_MS,
        &mut state.hidden_reclaim_timer,
    );
}

pub(super) unsafe fn cancel_hidden_memory_reclaim(hwnd: HWND, state: &mut AppState) {
    cancel_idle_working_set_trim();
    stop_flagged_timer(
        hwnd,
        ID_TIMER_HIDDEN_RECLAIM,
        &mut state.hidden_reclaim_timer,
    );
}

// Drop large image / paint caches promptly. EmptyWorkingSet also evicts the
// input hooks and UI code, so defer that process-wide step until a quiet minute.
pub(super) fn schedule_idle_working_set_trim() {
    let owner = main_window_hwnd();
    if !owner.is_null() {
        timer::start(owner, ID_TIMER_IDLE_WORKING_SET, IDLE_WORKING_SET_DELAY_MS);
    }
}

fn cancel_idle_working_set_trim() {
    let owner = main_window_hwnd();
    if !owner.is_null() {
        timer::stop(owner, ID_TIMER_IDLE_WORKING_SET);
    }
}

pub(super) unsafe fn show_main_scrollbar_feedback(hwnd: HWND, state: &mut AppState) {
    state.scroll_fade_alpha = 255;
    start_flagged_timer(hwnd, ID_TIMER_SCROLL_FADE, 50, &mut state.scroll_fade_timer);
    super::main_window_host::repaint_main_window_area(hwnd, Some(state.layout().list_rect()), false);
}

pub(super) fn main_layout_for_dpi(dpi: u32) -> MainUiLayout {
    MAIN_UI_LAYOUT.scaled(dpi.max(96))
}

fn main_window_size_for_dpi(dpi: u32, settings: &AppSettings, available: UiSize) -> (i32, i32) {
    let layout = main_layout_for_dpi(dpi).with_saved_size(settings.clipboard_window_width,
        settings.clipboard_window_height, dpi, available);
    (layout.win_w, layout.list_y + layout.list_h + 7)
}

pub(super) unsafe fn main_layout_for_window(hwnd: HWND) -> MainUiLayout {
    let layout = main_layout_for_dpi(main_window_layout_dpi(hwnd));
    match main_window_client_bounds(hwnd) {
        Some(rect) if rect.right > 0 && rect.bottom > 0 => layout.with_client_size(rect.right, rect.bottom),
        _ => layout,
    }
}

pub(super) unsafe fn handle_main_window_size(hwnd: HWND, _size: UiSize, minimized: bool) {
    if minimized && !window_host_hwnds().into_iter().any(window_counts_as_visible_for_memory_reclaim) {
        // A minimized owner can no longer host a row hover. Clear that stale
        // presentation before the all-window reclamation barrier is evaluated.
        clear_main_hover_state(hwnd);
    }
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        let state = &mut *ptr;
        if minimized || !window_counts_as_visible_for_memory_reclaim(hwnd) {
            state.phrase_bar = None;
            state.paint_buffer.clear();
            state.row_layout_cache.get_mut().clear();
        }
        if minimized {
            reclaim_hidden_window_memory(hwnd, state);
            schedule_hidden_memory_reclaim(hwnd, state);
        } else if !window_counts_as_visible_for_memory_reclaim(hwnd) {
            schedule_hidden_memory_reclaim(hwnd, state);
        } else {
            cancel_hidden_memory_reclaim(hwnd, state);
            state.clamp_scroll();
        }
    }
    if minimized { return; }
    layout_children(hwnd);
    super::secret_vault_ui::resize_main_view(hwnd);
    repaint_main_window(hwnd, false);
}

pub(super) unsafe fn handle_main_app_activation_changed(hwnd: HWND, active: bool) {
    if active {
        return;
    }
    super::secret_vault_ui::close_main_view(hwnd);
    clear_main_hover_state(hwnd);
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        let state = &mut *ptr;
        if window_auto_hide_on_blur(state)
            && !state.main_window_noactivate
            && state.role != WindowRole::Quick
            && !vv_popup_menu_active()
            && platform_input::cursor_pos()
                .map(|pt| !edge_window_scope_contains_point(hwnd, pt))
                .unwrap_or(true)
        {
            hide_hover_preview();
            WindowsMainWindowHost::new(Some(wnd_proc)).hide_main_window(hwnd);
            refresh_low_level_input_hooks();
        }
    }
}

pub(super) unsafe fn handle_main_system_metrics_changed(hwnd: HWND) {
    refresh_main_window_metrics(hwnd);
    timer::start(hwnd, ID_TIMER_DPI_FIT, 60);
}

pub(super) unsafe fn handle_main_window_moved(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        if (*ptr).window_interactive_move { return; }
        if (*ptr).role == WindowRole::Main && !edge_animation_active(&*ptr) {
            remember_window_pos(hwnd);
        }
        note_window_moved_for_edge_hide(hwnd, &mut *ptr);
        let dpi = main_window_layout_dpi(hwnd);
        if (*ptr).ui_dpi != dpi.max(96) {
            refresh_main_window_layout_for_monitor(hwnd, &mut *ptr, Some(dpi));
        }
        if !platform_dpi::is_per_monitor_aware() {
            timer::start(hwnd, ID_TIMER_DPI_FIT, 60);
        }
    }
}

pub(super) unsafe fn handle_main_window_move_completed(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        (*ptr).window_interactive_move = false;
        if (*ptr).window_user_resized {
            (*ptr).window_user_resized = false;
            if let Some(client) = main_window_client_bounds(hwnd) {
                let dpi = (*ptr).ui_dpi.max(96) as i64;
                let logical = ((client.right as i64 * 96 + dpi / 2) / dpi).clamp(300, 4096) as i32;
                let logical_height = ((client.bottom as i64 * 96 + dpi / 2) / dpi).clamp(240, 4096) as i32;
                (*ptr).settings.clipboard_window_width = logical;
                (*ptr).settings.clipboard_window_height = logical_height;
                for peer in window_host_hwnds() {
                    if peer == hwnd { continue; }
                    let other = get_state_ptr(peer);
                    if !other.is_null() {
                        (*other).settings.clipboard_window_width = logical;
                        (*other).settings.clipboard_window_height = logical_height;
                    }
                }
                save_state_settings(&mut *ptr);
                reset_main_dpi_compensation(&mut *ptr);
            }
        }
        ensure_main_window_size_for_monitor(hwnd, &mut *ptr);
        refresh_low_level_input_hooks();
        if (*ptr).role == WindowRole::Main && !edge_animation_active(&*ptr) {
            remember_window_pos(hwnd);
        }
    }
}

pub(super) unsafe fn handle_main_close_requested(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null()
        && ((*ptr).role == WindowRole::Quick || close_to_tray_enabled(&(*ptr).settings))
    {
        cancel_queued_paste_attempt(hwnd, &mut *ptr);
        hide_hover_preview();
        hide_main_window(hwnd);
        return;
    }
    destroy_main_window(hwnd);
}

pub(super) unsafe fn handle_main_lifecycle_event(hwnd: HWND, event: LifecycleEvent) {
    if matches!(event,LifecycleEvent::Suspend) {
        clear_main_hover_state(hwnd);
        let ptr=get_state_ptr(hwnd);
        if !ptr.is_null() && (*ptr).phrase_drag.take().is_some() {
            release_main_pointer(hwnd);
        }
        if let Some(state) = ptr.as_mut() {
            state.phrase_bar = None;
            state.paint_buffer.clear();
            state.row_layout_cache.get_mut().clear();
        }
    }
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        let state = &mut *ptr;
        state.ui_lifecycle.apply(event);
        match event {
            LifecycleEvent::Suspend => {
                schedule_hidden_memory_reclaim(hwnd, state);
            }
            LifecycleEvent::Resume => {
                cancel_hidden_memory_reclaim(hwnd, state);
                timer::start(hwnd, ID_TIMER_DPI_FIT, 60);
            }
            LifecycleEvent::Unmount => {
                handle_main_destroy(hwnd, state);
            }
            LifecycleEvent::Mount => {}
        }
    }
    if matches!(event, LifecycleEvent::Suspend | LifecycleEvent::Resume) {
        refresh_low_level_input_hooks();
    }
}

unsafe fn handle_main_destroy(hwnd: HWND, state: &mut AppState) {
    cancel_hover_request(hwnd);
    cancel_main_scroll_drag(hwnd, state);
    clear_page_load_results_for_hwnd(hwnd);
    clear_cloud_sync_results_for_hwnd(hwnd);
    match state.role {
        WindowRole::Main => {
            save_state_settings(state);
            timer::stop(hwnd, ID_TIMER_STARTUP_RECOVERY);
            timer::stop(hwnd, ID_TIMER_IDLE_WORKING_SET);
            timer::stop(hwnd, ID_TIMER_VV_WATCH);
            timer::stop(hwnd, ID_TIMER_VV_SHOW);
            timer::stop(hwnd, ID_TIMER_PASTE);
            timer::stop(hwnd, ID_TIMER_SEARCH_DEBOUNCE);
            timer::stop(hwnd, ID_TIMER_HIDDEN_RECLAIM);
            timer::stop(hwnd, ID_TIMER_CLIPBOARD_RETRY);
            timer::stop(hwnd, ID_TIMER_DPI_FIT);
            timer::stop(hwnd, ID_TIMER_SCROLL_FADE);
            timer::stop(hwnd, ID_TIMER_EDGE_AUTO_HIDE);
            timer::stop(hwnd, ID_TIMER_OUTSIDE_HIDE);
            timer::stop(hwnd, ID_TIMER_CLOUD_SYNC);
            let popup = current_vv_popup_hwnd();
            if platform_window::exists(popup) {
                destroy_vv_popup_window(popup);
            }
            let _ = update_vv_mode_hook(hwnd, false);
            #[cfg(feature = "lan-sync")]
            lan_sync::stop_service();
            shutdown_low_level_input_hooks();
            unregister_clipboard_listener_for(hwnd, state);
            unregister_hotkey_for(hwnd, state);
            unregister_plain_paste_hotkey_for(hwnd, state);
            // Disconnect and remove the icon while its owner HWND is valid.
            state.tray_worker.take();
            let quick = quick_window_hwnd();
            if quick != hwnd && platform_window::exists(quick) {
                destroy_main_window(quick);
            }
            platform_window::post_quit_message(0);
        }
        WindowRole::Quick => {
            timer::stop(hwnd, ID_TIMER_PASTE);
            timer::stop(hwnd, ID_TIMER_SEARCH_DEBOUNCE);
            timer::stop(hwnd, ID_TIMER_HIDDEN_RECLAIM);
            timer::stop(hwnd, ID_TIMER_CLIPBOARD_RETRY);
            timer::stop(hwnd, ID_TIMER_DPI_FIT);
            timer::stop(hwnd, ID_TIMER_SCROLL_FADE);
            timer::stop(hwnd, ID_TIMER_EDGE_AUTO_HIDE);
            timer::stop(hwnd, ID_TIMER_OUTSIDE_HIDE);
            refresh_low_level_input_hooks();
        }
    }
}

pub(super) unsafe fn handle_main_dpi_changed(hwnd: HWND, dpi: u32) {
    let ptr = get_state_ptr(hwnd);
    if !ptr.is_null() {
        reset_main_dpi_compensation(&mut *ptr);
        refresh_main_window_layout_for_monitor(hwnd, &mut *ptr, Some(dpi));
    }
}

unsafe fn refresh_main_window_metrics(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if let Some(rc) = main_window_bounds(hwnd) {
        let layout = main_layout_for_window(hwnd);
        let win_h = layout.list_y + layout.list_h + 7;
        set_main_window_bounds(
            hwnd,
            UiRect::new(rc.left, rc.top, rc.left + layout.win_w, rc.top + win_h),
        );
    }
    refresh_main_window_layout_only(hwnd, state);
}

pub(super) unsafe fn ensure_main_window_size_for_monitor(hwnd: HWND, state: &mut AppState) {
    if edge_animation_active(state) || state.edge_hidden || state.window_interactive_move {
        return;
    }
    if !platform_dpi::is_per_monitor_aware() {
        if apply_main_system_dpi_compensation(hwnd, state) {
            return;
        }
        refresh_main_window_layout_for_monitor(hwnd, state, Some(main_window_layout_dpi(hwnd)));
        return;
    }
    let dpi = main_window_layout_dpi(hwnd).max(96);
    let work = platform_monitor::nearest_work_rect_for_window(hwnd);
    let (win_w, win_h) = main_window_size_for_dpi(dpi, &state.settings,
        UiSize { width: work.right - work.left, height: work.bottom - work.top });
    let Some(rc) = main_window_bounds(hwnd) else {
        refresh_main_window_layout_for_monitor(hwnd, state, Some(dpi));
        return;
    };
    if rc.right <= rc.left || rc.bottom <= rc.top {
        refresh_main_window_layout_for_monitor(hwnd, state, Some(dpi));
        return;
    }
    let cur_w = rc.right - rc.left;
    let cur_h = rc.bottom - rc.top;
    if state.ui_dpi != dpi || (cur_w - win_w).abs() > 2 || (cur_h - win_h).abs() > 2 {
        let work = platform_monitor::nearest_work_rect_for_window(hwnd);
        let (x, y) = clamp_window_pos_to_rect(rc.left, rc.top, (&work).into(), win_w, win_h);
        set_main_window_bounds(hwnd, UiRect::new(x, y, x + win_w, y + win_h));
        refresh_main_window_layout_for_monitor(hwnd, state, Some(dpi));
    }
}

unsafe fn reset_main_dpi_compensation(state: &mut AppState) {
    state.dpi_comp.reset();
}

unsafe fn apply_main_system_dpi_compensation(hwnd: HWND, state: &mut AppState) -> bool {
    if platform_dpi::is_per_monitor_aware() {
        reset_main_dpi_compensation(state);
        return false;
    }
    let Some(rc) = main_window_bounds(hwnd) else {
        return false;
    };
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return false;
    }
    let monitor_dpi = platform_dpi::monitor_dpi_for_window(hwnd).max(96);
    let work = platform_monitor::nearest_work_rect_for_window(hwnd);
    let Some(plan) = state
        .dpi_comp
        .resize_plan(rc, (&work).into(), monitor_dpi, 2)
    else {
        return false;
    };
    state.dpi_comp.set_applying(true);
    set_main_window_bounds(
        hwnd,
        UiRect::new(plan.x, plan.y, plan.x + plan.width, plan.y + plan.height),
    );
    state.dpi_comp.finish_resize(plan.monitor_dpi);
    refresh_main_window_layout_for_monitor(hwnd, state, Some(main_window_layout_dpi(hwnd)));
    true
}

unsafe fn sync_main_window_dpi(state: &mut AppState, dpi: u32) -> bool {
    let next = dpi.max(96);
    if state.ui_dpi == next {
        return false;
    }
    state.ui_dpi = next;
    true
}

pub(crate) unsafe fn refresh_main_window_layout_for_monitor(
    hwnd: HWND,
    state: &mut AppState,
    forced_dpi: Option<u32>,
) {
    let dpi = forced_dpi.unwrap_or_else(|| main_window_layout_dpi(hwnd));
    if sync_main_window_dpi(state, dpi) || state.search_font.is_null() {
        refresh_search_font(state);
    }
    layout_children(hwnd);
    repaint_main_window(hwnd, true);
}

unsafe fn refresh_main_window_layout_only(hwnd: HWND, state: &mut AppState) {
    refresh_main_window_layout_for_monitor(hwnd, state, None);
}

pub(crate) fn set_main_window_activation_policy(hwnd: HWND, allow_activation: bool) {
    WindowsMainWindowHost::new(Some(wnd_proc))
        .set_main_window_activation_policy(hwnd, allow_activation);
}

pub(crate) fn present_main_window(hwnd: HWND, mode: NativeMainWindowPresentMode) {
    WindowsMainWindowHost::new(Some(wnd_proc)).present_main_window(hwnd, mode);
}

pub(crate) fn hide_main_window(hwnd: HWND) {
    WindowsMainWindowHost::new(Some(wnd_proc)).hide_main_window(hwnd);
}

pub(super) fn destroy_main_window(hwnd: HWND) {
    if let Err(error) = unsafe { super::notes_window::try_close() } {
        platform_dialog::WindowsDialogHost::new().show_message(hwnd, tr("便签", "Notes"), &error, NativeDialogLevel::Error);
        return;
    }
    WindowsMainWindowHost::new(Some(wnd_proc)).destroy_main_window(hwnd);
}

pub(crate) fn set_main_window_bounds(hwnd: HWND, bounds: UiRect) {
    WindowsMainWindowHost::new(Some(wnd_proc)).set_main_window_bounds(hwnd, bounds);
}

pub(super) fn capture_main_pointer(hwnd: HWND) {
    WindowsMainWindowHost::new(Some(wnd_proc)).capture_main_pointer(hwnd);
}

pub(super) fn release_main_pointer(hwnd: HWND) {
    WindowsMainWindowHost::new(Some(wnd_proc)).release_main_pointer(hwnd);
}

pub(super) fn begin_main_window_drag(hwnd: HWND) {
    WindowsMainWindowHost::new(Some(wnd_proc)).begin_main_window_drag(hwnd);
}
