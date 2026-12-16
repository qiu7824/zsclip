use super::prelude::*;

pub(crate) fn run() -> AppResult<()> {
    // ── 单实例保护：若已有实例运行则激活它并退出 ──
    let mutex_name = crate::platform::relaunch::instance_mutex_name();
    let (_single_instance_mutex, already_running) =
        platform_process::create_named_mutex(&mutex_name);
    if already_running {
        let boot_settings = load_settings();
        // 已有实例：找到主窗口并激活
        let hwnd = platform_window::find_window_by_class(WindowRole::Main.class_name());
        if !hwnd.is_null() {
            let mut main_window_host = WindowsMainWindowHost::new(Some(wnd_proc));
            if !boot_settings.tray_icon_enabled && !close_to_tray_enabled(&boot_settings) {
                main_window_host.close_main_window(hwnd);
            } else {
                main_window_host.restore_main_window(hwnd);
                main_window_host.foreground_main_window(hwnd);
            }
        }
        return Ok(());
    }
    match prepare_selected_data_directory() {
        Ok(Some(message)) => { platform_dialog::WindowsDialogHost::new().show_message(
            null_mut(), "数据目录", &message, NativeDialogLevel::Info); }
        Ok(None) => {}
        Err(message) => {
            platform_dialog::WindowsDialogHost::new().show_message(
                null_mut(), "数据目录", &message, NativeDialogLevel::Error);
            return Err(io::Error::other(message));
        }
    }
    let _ = crate::cloud_sync::cleanup_cloud_sync_temp_files();
    let boot_settings = load_settings();
    platform_appearance::set_dark_mode_enabled(boot_settings.effective_dark_mode());
    unsafe {
        platform_dpi::init_process_awareness();
        // 进程级深色模式初始化：让系统菜单、滚动条、控件跟随主题
        platform_appearance::init_dark_mode_for_process();

        let startup_layout = main_layout_for_window(null_mut());
        let startup_h = startup_layout.list_y + startup_layout.list_h + 7;
        let startup_window = crate::zsui::Window::new(app_title())
            .size(startup_layout.win_w.max(1) as u32, startup_h.max(1) as u32)
            .visible(!startup_can_hide(&boot_settings))
            .resizable(true)
            .decorations(false)
            .always_on_top(false);
        let mut main_window_host = WindowsMainWindowHost::new(Some(wnd_proc));
        if let NativeMainWindowPresentation::Failed = main_window_host.create_main_windows(
            NativeMainWindowRequest::from_zsui_window_for_host(
                &startup_window,
                &crate::zsui::HostCapabilities::windows_native_window_host(),
            ),
        ) {
            return Err(io::Error::last_os_error());
        }

        if std::env::args().any(|argument| argument == "--settings") {
            open_settings_window(main_window_hwnd());
        }

        let mut msg: MSG = zeroed();
        loop {
            let code = platform_window::get_message(&mut msg);
            if code == -1 {
                return Err(io::Error::last_os_error());
            }
            if code == 0 {
                break;
            }
            if super::notes_window::route_message(&msg) { continue; }
            if super::secret_vault_ui::route_main_view_message(&msg) {
                continue;
            }
            if super::main_search::route_search_input_message(&msg) { continue; }
            if msg.message == WM_KEYDOWN && hotkey::is_escape_vk(msg.wParam as u32) {
                let root = platform_window::root_ancestor(msg.hwnd);
                if root != msg.hwnd && window_host_hwnds().contains(&root) {
                    let ptr = get_state_ptr(root);
                    if !ptr.is_null() && (*ptr).search_composing && (*ptr).search_hwnd == msg.hwnd {
                        platform_window::translate_message(&msg);
                        platform_window::dispatch_message(&msg);
                        continue;
                    }
                    platform_window::send_message(root, WM_KEYDOWN, msg.wParam, msg.lParam);
                    continue;
                }
            }
            if dismiss_settings_dropdown_for_message(&msg) || route_settings_child_mouse_wheel(&msg)
            {
                continue;
            }
            platform_window::translate_message(&msg);
            platform_window::dispatch_message(&msg);
        }
    }

    crate::db_runtime::close_db();
    crate::db_runtime::spawn_db_checkpoint_after_current_process_exit();
    Ok(())
}

pub(super) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TOGGLE_NOTES {
        let ptr = get_state_ptr(hwnd);
        if !ptr.is_null() && (*ptr).settings.notes_plugin_enabled { super::notes_window::toggle(); }
        return 0;
    }
    if msg == super::main_hover_preview::WM_SEARCH_HOVER_READY {
        super::main_hover_preview::apply_hover_preview_result(hwnd, lparam);
        let ptr=get_state_ptr(hwnd);
        if !ptr.is_null() {schedule_hidden_reclaim_after_activity(hwnd,&mut *ptr);}
        return 0;
    }
    if vv_handle_session_message(hwnd, msg, wparam, lparam) { return 0; }
    if msg == WM_MAIN_COMMANDS_READY {
        drain_main_ui_commands(hwnd);
        return 0;
    }
    if msg == WM_PASTE_FAILURE_HELP {
        if lparam != 0 {
            let notice = Box::from_raw(lparam as *mut PasteFailureNotice);
            open_paste_failure_help(hwnd, *notice);
        }
        return 0;
    }
    if msg == WM_CLIPBOARD_CAPTURE_READ_READY {
        apply_clipboard_capture_read_ready(hwnd, lparam);
        return 0;
    }
    if msg == WM_DPICHANGED {
        apply_dpi_suggested_rect(hwnd, lparam);
    }
    if msg == WM_OUTSIDE_CLICK_REQUESTED {
        handle_outside_click_requested(hwnd);
        return 0;
    }
    if let Some(event) = main_window_host_event_from_message(msg, wparam, lparam) {
        match event {
            MainWindowHostEvent::Async(event) => {
                handle_main_async_event(hwnd, event);
                return 0;
            }
            MainWindowHostEvent::Ui(event) => {
                if dispatch_main_ui_event(hwnd, event) {
                    return 0;
                }
            }
        }
    }
    match msg {
        WM_NCCALCSIZE if platform_window::window_style(hwnd) & WS_CAPTION == 0 => 0,
        WM_ENTERSIZEMOVE => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() { (*ptr).window_interactive_move = true; (*ptr).window_user_resized = false; }
            0
        }
        WM_SIZING => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() { (*ptr).window_user_resized = true; }
            1
        }
        WM_CREATE => {
            let cs = &*(lparam as *const CREATESTRUCTW);
            let create_params = WindowCreateParams::from_create_param(cs.lpCreateParams as isize);
            match on_create(hwnd, create_params) {
                Ok(_) => 0,
                Err(_) => -1,
            }
        }
        WM_GETMINMAXINFO => {
            apply_main_window_min_track_size(hwnd, lparam);
            0
        }
        WM_PAINT => {
            paint_main_window(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => main_search_control_color(hwnd, wparam, lparam)
            .unwrap_or_else(|| platform_window::default_window_proc(hwnd, msg, wparam, lparam)),
        WM_MOUSEACTIVATE => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let mut cursor = platform_input::cursor_pos().unwrap_or(POINT { x: 0, y: 0 });
                platform_window::screen_to_client(hwnd, &mut cursor);
                if hit_test_row(&*ptr, cursor.x, cursor.y) >= 0
                    && capture_explorer_rename_target(hwnd, &mut *ptr)
                {
                    return MA_NOACTIVATE as LRESULT;
                }
                let mut keep_noactivate = false;
                let state = &*ptr;
                if state.main_window_noactivate {
                    let mut pt = platform_input::cursor_pos().unwrap_or(POINT { x: 0, y: 0 });
                    platform_window::screen_to_client(hwnd, &mut pt);
                    keep_noactivate = main_window_should_stay_noactivate(state, pt.x, pt.y);
                }
                if keep_noactivate {
                    return MA_NOACTIVATE as LRESULT;
                }
                if state.main_window_noactivate {
                    WindowsMainWindowHost::new(Some(wnd_proc))
                        .set_main_window_activation_policy(hwnd, true);
                    let ptr = get_state_ptr(hwnd);
                    if let Some(state) = ptr.as_mut() {
                        let layout = state.layout();
                        let entering_search = (state.search_on && layout.search_rect().contains(cursor.x, cursor.y))
                            || layout.title_button_rect("search").contains(cursor.x, cursor.y);
                        if !entering_search {
                            clear_hotkey_passthrough_state(state);
                        }
                    }
                }
            }
            platform_window::default_window_proc(hwnd, msg, wparam, lparam)
        }
        WM_NCHITTEST => handle_nchittest(hwnd, lparam),
        WM_NCDESTROY => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                clear_window_host((*ptr).role, hwnd);
                if !(*ptr).search_font.is_null() {
                    WindowsMainSearchControlHost::new()
                        .release_search_style_resource((*ptr).search_font);
                    (*ptr).search_font = null_mut();
                }
                if !(*ptr).search_brush.is_null() {
                    platform_gdi::delete_object((*ptr).search_brush as _);
                    (*ptr).search_brush = null_mut();
                }
                (*ptr).icons.destroy();
                drop(Box::from_raw(ptr));
                platform_window::set_user_data(hwnd, 0);
            }
            platform_window::default_window_proc(hwnd, msg, wparam, lparam)
        }
        _ => platform_window::default_window_proc(hwnd, msg, wparam, lparam),
    }
}

fn apply_main_window_min_track_size(hwnd: HWND, lparam: LPARAM) {
    let ptr = unsafe { get_state_ptr(hwnd) };
    if ptr.is_null() || lparam == 0 {
        return;
    }
    let dpi = unsafe { (*ptr).ui_dpi.max(96) };
    let minimum_width = main_layout_for_dpi(dpi).win_w;
    let work = platform_monitor::nearest_work_rect_for_window(hwnd);
    let min_size = unsafe { (*ptr).native_min_size }.unwrap_or(UiSize { width: minimum_width, height: 1 });
    let info = lparam as *mut MINMAXINFO;
    if info.is_null() {
        return;
    }
    unsafe {
        apply_min_track_size(&mut *info, min_size);
        (*info).ptMinTrackSize.x = minimum_width.max(min_size.width).min(work.right - work.left).max(1);
        (*info).ptMaxTrackSize.x = (work.right - work.left).max(1);
        (*info).ptMinTrackSize.y = (240 * dpi as i32 / 96).max(min_size.height).min(work.bottom - work.top).max(1);
        (*info).ptMaxTrackSize.y = (work.bottom - work.top).max(1);
    }
}

fn apply_min_track_size(info: &mut MINMAXINFO, min_size: UiSize) {
    info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(min_size.width);
    info.ptMinTrackSize.y = info.ptMinTrackSize.y.max(min_size.height);
}

pub(super) unsafe fn on_create(hwnd: HWND, create_params: WindowCreateParams) -> AppResult<()> {
    let role = create_params.role;
    let layout = main_layout_for_window(hwnd);
    let mut search_host = WindowsMainSearchControlHost::new();
    let search_request = WindowsMainSearchControlHost::search_control_request_from_native_spec(
        hwnd,
        IDC_SEARCH as i64,
        UiRect::new(
            layout.search_left + 10,
            layout.search_top + 3,
            layout.search_left + layout.search_w - 10,
            layout.search_top + layout.search_h - 3,
        ),
        true,
    );
    let search_hwnd = match search_host.create_search_control(search_request) {
        NativeMainSearchControlPresentation::Created(search_hwnd) => search_hwnd,
        NativeMainSearchControlPresentation::Failed => return Err(io::Error::last_os_error()),
    };

    let icons = load_icons();
    let tray_icon = icons.app;
    if icons.app != 0 {
        WindowsMainWindowHost::new(Some(wnd_proc)).set_main_window_app_icon(
            hwnd,
            NativeAppIconResource {
                small: icons.app,
                big: icons.app,
            },
        );
    }

    let state = Box::new(AppState::new(
        role,
        hwnd,
        search_hwnd,
        icons,
        create_params.min_size,
    ));
    platform_window::set_user_data(hwnd, Box::into_raw(state) as isize);
    set_window_host(role, hwnd);
    let _ = dispatch_main_ui_event(hwnd, UiEvent::Lifecycle(LifecycleEvent::Mount));
    if let Some(state) = unsafe { get_state_mut(hwnd) } {
        refresh_search_theme_resources(state);
        refresh_search_font(state);
        ensure_db();
        if role == WindowRole::Main {
            #[cfg(feature = "lan-sync")]
            if lan_sync::ensure_device_identity(&mut state.settings) {
                save_state_settings(state);
            }
            #[cfg(not(feature = "lan-sync"))]
            {
                state.settings.lan_sync_enabled = false;
            }
            reload_state_from_db_persisting(state);
            spawn_startup_data_reconcile(hwnd, !state.settings.dedupe_filter_enabled);
            let _ = try_register_hotkey_for(hwnd, state);
            register_plain_paste_hotkey_for(hwnd, state);
            let _ = update_vv_mode_hook(hwnd, state.settings.vv_mode_enabled);
            position_main_window(hwnd, &state.settings, false);
            refresh_low_level_input_hooks();
            #[cfg(feature = "lan-sync")]
            refresh_lan_latest_from_db(&state.settings);
            #[cfg(feature = "lan-sync")]
            lan_sync::refresh_service(hwnd, &state.settings);
        }
    }

    if role == WindowRole::Main {
        if let Some(state) = unsafe { get_state_mut(hwnd) } {
            register_clipboard_listener_for(hwnd, state);
        }
    }
    WindowsMainWindowHost::new(Some(wnd_proc)).apply_main_window_appearance(hwnd);
    if role == WindowRole::Main {
        if let Some(state) = unsafe { get_state_mut(hwnd) } {
            sync_main_tray_icon(hwnd, state);
        } else if tray_icon != 0 {
            add_tray_icon_localized(hwnd, tray_icon);
        }
    } else {
        WindowsMainWindowHost::new(Some(wnd_proc)).set_main_window_activation_policy(hwnd, false);
        refresh_low_level_input_hooks();
    }
    refresh_low_level_input_hooks();
    layout_children(hwnd);
    repaint_main_window(hwnd, true);
    if role == WindowRole::Main {
        if let Some(state) = get_state_mut(hwnd) {
            arm_startup_recovery_if_needed(state);
            schedule_cloud_sync(state, false);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_min_track_size_uses_declared_window_min_size() {
        let mut info: MINMAXINFO = unsafe { zeroed() };
        info.ptMinTrackSize.x = 320;
        info.ptMinTrackSize.y = 240;

        apply_min_track_size(
            &mut info,
            UiSize {
                width: 640,
                height: 420,
            },
        );

        assert_eq!(info.ptMinTrackSize.x, 640);
        assert_eq!(info.ptMinTrackSize.y, 420);

        apply_min_track_size(
            &mut info,
            UiSize {
                width: 500,
                height: 360,
            },
        );

        assert_eq!(info.ptMinTrackSize.x, 640);
        assert_eq!(info.ptMinTrackSize.y, 420);
    }
}

pub(super) unsafe fn handle_control_command(hwnd: HWND, id: usize, notification: u16) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;

    if handle_search_control_command(hwnd, state, id, notification) {
        return;
    }

    if let Some(command) = main_menu_command_for_id(id) {
        state.ui_commands.push(command);
        drain_main_ui_commands(hwnd);
    }
}

pub(super) fn normalize_plain_text_for_paste(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(super) unsafe fn stop_search_debounce_timer(hwnd: HWND, state: &mut AppState) {
    stop_flagged_timer(
        hwnd,
        ID_TIMER_SEARCH_DEBOUNCE,
        &mut state.search_debounce_timer,
    );
}

pub(super) unsafe fn apply_search_filter(hwnd: HWND, state: &mut AppState) {
    let plan = state.list.search_filter_apply_plan();
    state.list.apply_search_filter_plan(plan);
    // A new first page will rebuild layout and repaint when it arrives.
    // Rebuilding the previous list here would only flash obsolete results.
    state.ensure_tab_query_loaded(state.tab_index);
    if !state.active_load_state().loading {
        state.list.apply_visible_len(state.active_items().len());
        repaint_main_window(hwnd, false);
    }
}

pub(super) unsafe fn cancel_main_scroll_drag(hwnd: HWND, state: &mut AppState) {
    if state.phrase_drag.take().is_some() {
        state.down_row = -1;
        repaint_main_window(hwnd, false);
    }
    if state.scroll_dragging {
        state.scroll_dragging = false;
        release_main_pointer(hwnd);
        repaint_main_window(hwnd, false);
    }
}

pub(super) unsafe fn settings_set_hotkey_recording(st: &mut SettingsWndState, recording: bool) {
    st.hotkey_recording = recording;
    if !st.btn_hk_record.is_null() {
        settings_set_text(
            st.btn_hk_record,
            if recording {
                tr("按下快捷键...", "Press shortcut...")
            } else {
                tr("录制热键", "Record Hotkey")
            },
        );
        repaint_settings_control(st.btn_hk_record);
    }
    if !st.lb_hk_preview.is_null() {
        if recording {
            settings_set_text(
                st.lb_hk_preview,
                tr("请按修饰键 + 按键", "Press modifier + key"),
            );
        } else {
            settings_set_text(
                st.lb_hk_preview,
                &hotkey_preview_text(
                    &settings_host_text(st.cb_hk_mod),
                    &settings_host_text(st.cb_hk_key),
                ),
            );
        }
        repaint_settings_control(st.lb_hk_preview);
    }
}

pub(super) unsafe fn handle_vv_select(hwnd: HWND, state: &mut AppState, index: usize) {
    let expected_generation = state.app_data_generation;
    if crate::db_runtime::with_shared_app_data_generation(expected_generation, || {
        handle_vv_select_locked(hwnd, state, index);
    })
    .is_none()
    {
        vv_cancel_failed_selection(state);
        vv_popup_hide(hwnd, state);
        apply_loaded_settings(hwnd, state);
    }
}

unsafe fn handle_vv_select_locked(hwnd: HWND, state: &mut AppState, index: usize) {
    super::vv_trace::snapshot("selection.enter", state);
    if !vv_commit_visible_selection(state, index) {
        super::vv_trace::snapshot("selection.reject.commit", state);
        vv_cancel_failed_selection(state);
        vv_popup_hide(hwnd, state);
        return;
    }
    let popup_visible = state.vv_popup_visible;
    let target = state.vv_popup_target;
    let focus = state.vv_popup_focus;
    let session_id = state.vv_popup_session_id;
    let Some(backspaces) = vv_prepare_selection(state) else {
        super::vv_trace::snapshot("selection.reject.prepare", state);
        vv_cancel_failed_selection(state);
        vv_popup_hide(hwnd, state);
        return;
    };
    super::vv_trace::event("selection.prepared", format_args!("index={index} backspaces={backspaces}"));
    cancel_queued_paste_attempt(hwnd,state);
    let items = if popup_visible {
        state
            .vv_popup_items
            .iter()
            .map(|entry| entry.item.clone())
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let Some(plan) = main_vv_select_plan(popup_visible, index, &items, backspaces) else {
        super::vv_trace::event("selection.reject.plan", format_args!("index={index} count={}",items.len()));
        vv_cancel_failed_selection(state);
        vv_popup_hide(hwnd, state);
        return;
    };
    let (item, backspaces) = match plan {
        MainVvSelectPlan::HidePopup => {
            vv_cancel_failed_selection(state);
            vv_popup_hide(hwnd, state);
            return;
        }
        MainVvSelectPlan::Paste { item, backspaces } => {
            vv_popup_hide(hwnd, state);
            state.pending_image_paste_generation = None;
            state.vv_paste_guard = Some((session_id,target as isize,focus as isize));
            (item, backspaces)
        }
    };
    let async_completion = main_paste_completion_plan(
        MainPasteCompletionKind::VvAsyncImage,
        paste_completion_input(state, item.id),
    );
    super::vv_trace::event("selection.item", format_args!(
        "sid={session_id} item_id={} kind={:?}", item.id, item.kind,
    ));
    if queue_async_image_paste_if_needed(
        hwnd,
        state,
        &item,
        ImagePasteRequestContext::VvPopup,
        target,
        state.settings.click_hide,
        backspaces,
        async_completion,
    ) {
        return;
    }
    if !vv_paste_target_is_current(state) {
        super::vv_trace::snapshot("selection.reject.target_after_hide",state);
        vv_finish_paste(state);
        return;
    }
    if !apply_item_to_clipboard(state, &item) {
        super::vv_trace::event("selection.reject.clipboard",format_args!("item_id={}",item.id));
        vv_finish_paste(state);
        show_clipboard_write_failure_message(hwnd);
        return;
    }
    super::vv_trace::event("selection.clipboard_written",format_args!("item_id={}",item.id));
    let plan = main_paste_completion_plan_with_backspaces(
        MainPasteCompletionKind::VvClipboard,
        paste_completion_input(state, item.id),
        backspaces,
    );
    execute_paste_completion_plan_to_target(hwnd, state, plan, Some(target));
    super::vv_trace::snapshot("selection.queued",state);
}
