use super::prelude::*;

unsafe fn refresh_system_theme(hwnd: HWND) {
    let Some(app) = get_state_ptr(hwnd).as_mut() else { return };
    let dark = app.settings.effective_dark_mode();
    if platform_appearance::is_dark_mode() != dark {
        platform_appearance::set_dark_mode_enabled(dark);
        platform_appearance::init_dark_mode_for_process();
        super::notes_window::refresh_appearance();
    }
    app.theme = Theme::default();
    refresh_search_theme_resources(app);
    WindowsMainWindowHost::new(Some(wnd_proc)).apply_main_window_appearance(hwnd);
    if platform_window::exists(app.settings_hwnd) {
        handle_settings_theme_changed(app.settings_hwnd);
    }
    repaint_main_window(hwnd, true);
}

fn windows_main_action_from_native_specs(command: &Command) -> Option<NativeHostUiAction> {
    native_host_main_action_button_specs()
        .into_iter()
        .map(|spec| spec.action)
        .find(|action| action.command() == *command)
}

pub(super) unsafe fn execute_main_menu_command(hwnd: HWND, intent: MainMenuCommandIntent) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    match intent {
        MainMenuCommandIntent::Tray(action) => {
            let plan = main_tray_action_plan(MainTrayActionInput {
                action,
                clipboard_capture_enabled: state.settings.clipboard_capture_enabled,
                lan_sync_enabled: state.settings.lan_sync_enabled,
            });
            match plan {
                MainTrayActionPlan::ToggleWindow => {
                    toggle_window_visibility(hwnd);
                }
                MainTrayActionPlan::SetClipboardCapture { enabled } => {
                    state.settings.clipboard_capture_enabled = enabled;
                    save_state_settings(state);
                    if !enabled {
                        let sequence = platform_clipboard::WindowsClipboardHost::sequence_number();
                        if sequence != 0 {
                            state.last_clipboard_seq = sequence;
                            state.clipboard_terminal_sequence = sequence;
                        }
                    }
                }
                #[cfg(feature = "lan-sync")]
                MainTrayActionPlan::SetLanSync { enabled } => {
                    state.settings.lan_sync_enabled = enabled;
                    if lan_sync::ensure_device_identity(&mut state.settings) {
                        save_state_settings(state);
                    }
                    save_state_settings(state);
                    refresh_lan_latest_from_db(&state.settings);
                    lan_sync::refresh_service(hwnd, &state.settings);
                    request_settings_window_repaint(state.settings_hwnd);
                }
                #[cfg(not(feature = "lan-sync"))]
                MainTrayActionPlan::SetLanSync { .. } => {}
                MainTrayActionPlan::Exit => {
                    // DestroyWindow synchronously frees AppState in WM_NCDESTROY.
                    destroy_main_window(hwnd);
                    return;
                }
            }
        }
        row_intent => {
            execute_row_command(hwnd, state, row_intent);
        }
    }
    let Some(state) = get_state_ptr(hwnd).as_mut() else { return };
    let plan = state.list.context_menu_finish_plan();
    state.list.apply_context_menu_finish_plan(plan);
}

pub(super) unsafe fn execute_main_ui_command(hwnd: HWND, command: Command) {
    let routed_command = windows_main_action_from_native_specs(&command)
        .map(|native_action| native_action.command())
        .unwrap_or(command);
    let Some(action) = main_host_action_for_command(&routed_command) else {
        return;
    };
    match main_host_execution_plan(action) {
        MainHostExecutionPlan::Search(request) => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                let plan = search_visibility_plan_for_request(state, request);
                apply_search_visibility_plan(hwnd, state, plan);
            }
        }
        MainHostExecutionPlan::OpenSettings => open_settings_window(hwnd),
        MainHostExecutionPlan::HideWindow => {
            WindowsMainWindowHost::new(Some(wnd_proc)).hide_main_window(hwnd);
        }
        MainHostExecutionPlan::CloseWindow => {
            WindowsMainWindowHost::new(Some(wnd_proc)).request_main_window_close(hwnd);
        }
        MainHostExecutionPlan::InvokeMenuCommand(intent) => execute_main_menu_command(hwnd, intent),
    }
}

pub(super) unsafe fn drain_main_ui_commands(hwnd: HWND) {
    loop {
        let command = {
            let ptr = get_state_ptr(hwnd);
            if ptr.is_null() {
                return;
            }
            (*ptr).ui_commands.pop()
        };
        let Some(command) = command else {
            break;
        };
        execute_main_ui_command(hwnd, command);
    }
}

pub(super) unsafe fn handle_main_timer_task(hwnd: HWND, task: MainTimerTask) {
    match task {
        MainTimerTask::StartupRecovery => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                retry_startup_integrations(hwnd, &mut *ptr);
            }
        }
        MainTimerTask::VvWatch => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                let identity_host = WindowsWindowIdentityHost::new();
                if state.vv_popup_visible
                    && !vv_popup_menu_active()
                    && (!identity_host.is_foreground(state.vv_popup_target)
                        || !identity_host.exists(state.vv_popup_target)
                        || !vv_session_target_current(state, false))
                {
                    vv_popup_hide(hwnd, state);
                }
                if state.vv_popup_visible { super::vv_preview::validate_vv_preview(state); }
            }
        }
        MainTimerTask::VvShow => {
            timer::stop(hwnd, ID_TIMER_VV_SHOW);
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                let target = state.vv_popup_pending_target;
                let identity_host = WindowsWindowIdentityHost::new();
                if identity_host.exists(target) && identity_host.is_foreground(target)
                    && vv_session_target_current(state, true) {
                    if !vv_popup_show(hwnd, state, target) && state.vv_popup_pending_retries > 0 {
                        state.vv_popup_pending_target = target;
                        state.vv_popup_pending_retries -= 1;
                        timer::start(hwnd, ID_TIMER_VV_SHOW, VV_SHOW_RETRY_DELAY_MS);
                    } else {
                        state.vv_popup_pending_target = null_mut();
                        schedule_hidden_reclaim_after_activity(hwnd, state);
                    }
                } else {
                    vv_popup_hide(hwnd, state);
                }
            }
        }
        MainTimerTask::Paste => {
            timer::stop(hwnd, ID_TIMER_PASTE);
            let mut should_send_paste = false;
            let mut should_play_sound = false;
            let mut paste_target = null_mut();
            let mut paste_backspaces = 0;
            let mut retry_delay_ms = None;
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                if state.vv_paste_guard.is_some() {super::vv_trace::snapshot("paste.timer",state);}
                if !vv_paste_target_is_current(state) {
                    super::vv_trace::snapshot("paste.reject.target",state);
                    cancel_queued_paste_attempt(hwnd, state);
                    vv_finish_paste(state);
                    return;
                }
                let target = state.paste_target_override;
                paste_target = target;
                if platform_input::paste_command_modifiers_down()
                    && state.paste_focus_retry_attempts < 20
                {
                    state.paste_focus_retry_attempts += 1;
                    timer::start(hwnd, ID_TIMER_PASTE, 50);
                    return;
                }
                if platform_input::paste_command_modifiers_down() {
                    super::vv_trace::event("paste.reject.modifier",format_args!("retries={}",state.paste_focus_retry_attempts));
                    cancel_queued_paste_attempt(hwnd, state);
                    vv_finish_paste(state);
                    return;
                }
                if !target.is_null() {
                    if state.vv_paste_guard.is_none() {
                        WindowsPasteTargetHost::new().force_paste_target_foreground(target);
                        restore_hotkey_focus_target(state, target);
                    }
                    should_send_paste = can_send_ctrl_v_to_target(state, target);
                    if state.vv_paste_guard.is_some() {super::vv_trace::event("paste.target_readiness",format_args!("ready={should_send_paste} target={:x}",target as usize));}
                    if !should_send_paste {
                        let identity_host = WindowsWindowIdentityHost::new();
                        let foreground = identity_host.foreground_handle();
                        let elevated_target = platform_process::process_has_higher_elevation(
                            platform_window::window_process_id(target),
                        );
                        if !elevated_target {
                            retry_delay_ms = paste_focus_retry_delay_ms(
                                state.paste_focus_retry_attempts,
                                identity_host.exists(target),
                                foreground,
                                target,
                                identity_host.is_current_process_window(foreground),
                            );
                        }
                        if retry_delay_ms.is_some() {
                            state.paste_focus_retry_attempts =
                                state.paste_focus_retry_attempts.saturating_add(1);
                        }
                    }
                }
                if let Some(delay_ms) = retry_delay_ms {
                    timer::start(hwnd, ID_TIMER_PASTE, delay_ms);
                    return;
                }
                if should_send_paste {
                    paste_backspaces = state.paste_backspace_count;
                    should_play_sound = state.settings.paste_success_sound_enabled;
                } else {
                    clear_pending_paste_completion(state);
                }
                state.paste_backspace_count = 0;
                state.paste_focus_retry_attempts = 0;
                state.paste_target_override = null_mut();
                clear_hotkey_passthrough_state(state);
            }
            if should_send_paste {
                if !ptr.is_null() && !vv_paste_target_is_current(&*ptr) {
                    super::vv_trace::snapshot("paste.reject.final_guard",&*ptr);
                    cancel_queued_paste_attempt(hwnd, &mut *ptr);
                    vv_finish_paste(&mut *ptr);
                    return;
                }
                let input_sent = if paste_backspaces == 0 {
                    WindowsPasteTargetHost::new().send_paste_shortcut(paste_target)
                } else {
                    platform_input::send_backspaces_then_ctrl_v(paste_backspaces)
                };
                super::vv_trace::event("paste.input_sent",format_args!("sent={input_sent} backspaces={paste_backspaces} target={:x}",paste_target as usize));
                let ptr = get_state_ptr(hwnd);
                if !ptr.is_null() {
                    if input_sent {
                        execute_pending_paste_completion_after_focus(hwnd, &mut *ptr);
                        if should_play_sound {
                            play_paste_success_sound(
                                &(*ptr).settings.paste_success_sound_kind,
                                &(*ptr).settings.paste_success_sound_path,
                            );
                        }
                    } else {
                        clear_pending_paste_completion(&mut *ptr);
                        show_paste_failure_message(hwnd, &*ptr, paste_target);
                    }
                    vv_finish_paste(&mut *ptr);
                }
            } else if !ptr.is_null() {
                vv_finish_paste(&mut *ptr);
                show_paste_failure_message(hwnd, &*ptr, paste_target);
            }
        }
        MainTimerTask::SearchDebounce => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                if !state.search_debounce_timer || state.search_composing {
                    return;
                }
                stop_search_debounce_timer(hwnd, state);
                apply_search_filter(hwnd, state);
            }
        }
        MainTimerTask::HiddenReclaim => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                cancel_hidden_memory_reclaim(hwnd, state);
                if !window_counts_as_visible_for_memory_reclaim(hwnd) {
                    // Do not clear the shared hover preview while another host
                    // is visible. Its hide/close event will rearm reclamation.
                    if main_or_settings_window_blocks_hidden_reclaim() || pending_paste_blocks_hidden_reclaim() {return;}
                    if transient_window_blocks_hidden_reclaim() {
                        retry_hidden_memory_reclaim(hwnd,state);
                        return;
                    }
                    reclaim_hidden_window_memory(hwnd, state);
                    schedule_idle_working_set_trim();
                }
            }
        }
        MainTimerTask::ClipboardRetry => timer::stop(hwnd, ID_TIMER_CLIPBOARD_RETRY),
        MainTimerTask::DpiFit => {
            timer::stop(hwnd, ID_TIMER_DPI_FIT);
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                ensure_main_window_size_for_monitor(hwnd, &mut *ptr);
            }
        }
        MainTimerTask::ScrollFade => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                let previous = state.scroll_fade_alpha;
                if state.hover_scroll {
                    state.scroll_fade_alpha = 255;
                } else {
                    state.scroll_fade_alpha = state.scroll_fade_alpha.saturating_sub(30);
                    if state.scroll_fade_alpha == 0 && !scroll_time_hint_visible(state) {
                        stop_flagged_timer(
                            hwnd,
                            ID_TIMER_SCROLL_FADE,
                            &mut state.scroll_fade_timer,
                        );
                    }
                }
                // A stationary thumb needs no painting. Erase the time hint once
                // when its timer expires, even if the thumb has already faded.
                if !scroll_time_hint_visible(state) && state.scroll_date_hint_until.take().is_some() {
                    repaint_main_window(hwnd, false);
                } else if previous != state.scroll_fade_alpha {
                    if let Some(track) = state.layout().scrollbar_track_rect(state.visible_count()) {
                        super::main_window_host::repaint_main_window_area(hwnd, Some(track.inflate(2, 2)), false);
                    }
                }
            }
        }
        MainTimerTask::EdgeAutoHide => handle_edge_auto_hide_tick(hwnd),
        MainTimerTask::OutsideHide => handle_outside_hide_tick(hwnd),
        MainTimerTask::CloudSync => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                if !state.cloud_sync_in_progress
                    && state.role == WindowRole::Main
                    && state
                        .cloud_sync_next_due
                        .map(|due| due <= Instant::now())
                        .unwrap_or(false)
                {
                    queue_cloud_sync(hwnd, state, CloudSyncAction::SyncNow, true);
                }
            }
        }
    }
}

pub(super) unsafe fn dispatch_main_ui_event(hwnd: HWND, event: UiEvent) -> bool {
    match event {
        UiEvent::Application(event) => handle_main_application_event(hwnd, event),
        UiEvent::CloseRequested => {
            handle_main_close_requested(hwnd);
            return true;
        }
        UiEvent::Lifecycle(event) => {
            handle_main_lifecycle_event(hwnd, event);
            return matches!(event, LifecycleEvent::Unmount);
        }
        UiEvent::PointerMove { position } => handle_mouse_move(hwnd, position),
        UiEvent::PointerHover { position } => handle_mouse_hover_main(hwnd, position),
        UiEvent::PointerLeave => handle_mouse_leave_main(hwnd),
        UiEvent::PointerCancel => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                cancel_main_scroll_drag(hwnd, &mut *ptr);
            }
        }
        UiEvent::PointerButton {
            position,
            button: UiMouseButton::Left,
            pressed: true,
            click_count: 2,
        } => handle_lbutton_dblclk(hwnd, position),
        UiEvent::PointerButton {
            position,
            button: UiMouseButton::Left,
            pressed: true,
            ..
        } => handle_lbutton_down(hwnd, position),
        UiEvent::PointerButton {
            position,
            button: UiMouseButton::Left,
            pressed: false,
            ..
        } => handle_lbutton_up(hwnd, position),
        UiEvent::PointerButton {
            position,
            button: UiMouseButton::Right,
            pressed: false,
            ..
        } => handle_rbutton_up(hwnd, position),
        UiEvent::MouseWheel { delta, .. } => handle_mouse_wheel(hwnd, delta),
        UiEvent::Key {
            code,
            state: UiKeyState::Down,
            system: false,
        } => handle_keydown(hwnd, code),
        UiEvent::ControlCommand {
            control_id,
            notification,
        } => handle_control_command(hwnd, control_id as usize, notification),
        UiEvent::GlobalHotkey { id } => handle_global_hotkey(hwnd, id),
        UiEvent::Timer { id } if id as usize == ID_TIMER_IDLE_WORKING_SET => {
            timer::stop(hwnd, ID_TIMER_IDLE_WORKING_SET);
            if hwnd == main_window_hwnd() {
                let _ = trim_hidden_process_working_set();
            }
        }
        UiEvent::Timer { id } => {
            if let Some(task) = main_timer_task_for_id(id as usize, MAIN_TIMER_IDS) {
                handle_main_timer_task(hwnd, task);
            }
        }
        UiEvent::WindowSize { size, minimized } => handle_main_window_size(hwnd, size, minimized),
        UiEvent::AppActivationChanged { active } => {
            handle_main_app_activation_changed(hwnd, active)
        }
        UiEvent::SystemMetricsChanged => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() && (*ptr).settings.follow_system_theme {
                refresh_system_theme(hwnd);
            }
            handle_main_system_metrics_changed(hwnd);
        }
        UiEvent::ThemeChanged => refresh_system_theme(hwnd),
        UiEvent::WindowMoved => handle_main_window_moved(hwnd),
        UiEvent::WindowMoveCompleted => handle_main_window_move_completed(hwnd),
        UiEvent::DpiChanged { dpi } => handle_main_dpi_changed(hwnd, dpi),
        UiEvent::ClipboardChanged => capture_clipboard_guarded(hwnd),
        _ => return false,
    }
    drain_main_ui_commands(hwnd);
    true
}

pub(super) unsafe fn handle_main_application_event(hwnd: HWND, event: ApplicationEvent) {
    let background_activity = matches!(&event,
        ApplicationEvent::CloudSyncReady | ApplicationEvent::LanSyncReady
        | ApplicationEvent::StartupDataReconciled { .. } | ApplicationEvent::UpdateCheckReady
        | ApplicationEvent::ShellIntegrationRestored);
    match event {
        #[cfg(feature = "lan-sync")]
        ApplicationEvent::LanSyncReady => handle_lan_sync_ready(hwnd),
        #[cfg(not(feature = "lan-sync"))]
        ApplicationEvent::LanSyncReady => {}
        ApplicationEvent::VvShowRequested { target } => {
            let ptr = get_state_ptr(hwnd);
            if ptr.is_null() {
                return;
            }
            let state = &mut *ptr;
            let target = target.0 as HWND;
            let identity_host = WindowsWindowIdentityHost::new();
            if identity_host.exists(target) {
                state.vv_popup_pending_target = target;
                state.vv_popup_pending_retries = VV_SHOW_RETRY_MAX;
                timer::stop(hwnd, ID_TIMER_VV_SHOW);
                timer::start(hwnd, ID_TIMER_VV_SHOW, VV_SHOW_RETRY_DELAY_MS);
            } else {
                state.vv_popup_pending_target = null_mut();
                state.vv_popup_pending_retries = 0;
                schedule_hidden_reclaim_after_activity(hwnd, state);
            }
        }
        ApplicationEvent::VvHideRequested => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                vv_popup_hide(hwnd, &mut *ptr);
            }
        }
        ApplicationEvent::VvSelectRequested { index } => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                handle_vv_select(hwnd, &mut *ptr, index);
            }
        }
        ApplicationEvent::ClipboardChanged { .. } => capture_clipboard_guarded(hwnd),
        ApplicationEvent::ItemsPageReady => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                apply_ready_page_loads(hwnd, &mut *ptr);
                schedule_hidden_reclaim_after_activity(hwnd, &mut *ptr);
            }
        }
        ApplicationEvent::StartupDataReconciled { deleted } => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() && deleted > 0 {
                let state = &mut *ptr;
                reload_state_from_db_persisting(state);
                refresh_lan_latest_from_db(&state.settings);
                sync_peer_windows_from_db(hwnd);
                repaint_main_window(hwnd, true);
            }
        }
        ApplicationEvent::CloudSyncReady => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                apply_ready_cloud_syncs(hwnd, &mut *ptr);
            }
        }
        ApplicationEvent::UpdateCheckReady => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                refresh_about_update_status((*ptr).settings_hwnd);
                request_settings_window_repaint((*ptr).settings_hwnd);
            }
        }
        ApplicationEvent::ShellIntegrationRestored => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() && (*ptr).role == WindowRole::Main {
                let state = &mut *ptr;
                sync_main_tray_icon(hwnd, state);
                arm_startup_recovery_if_needed(state);
                retry_startup_integrations(hwnd, state);
            }
        }
        ApplicationEvent::TrayCallback { code } => handle_tray(hwnd, code),
    }
    if background_activity { schedule_hidden_memory_reclaim_after_activity(); }
}

pub(super) unsafe fn handle_main_async_event(hwnd: HWND, event: MainAsyncEvent) {
    match event {
        MainAsyncEvent::CapturedItemDb(payload) => {
            apply_captured_item_db_ready(hwnd, payload);
            let ptr=get_state_ptr(hwnd);
            if !ptr.is_null() {schedule_hidden_reclaim_after_activity(hwnd,&mut *ptr);}
        }
        MainAsyncEvent::ImagePaste(payload) => {
            // The closure owns the payload, so all early-return paths drop its
            // image bytes before rearming the quiet-period reclaim below.
            (move || {
            let ptr = get_state_ptr(hwnd);
            if ptr.is_null() {
                return;
            }
            let state = &mut *ptr;
            if !consume_image_paste_generation(
                &mut state.pending_image_paste_generation,
                payload.generation,
            ) {
                return;
            }
            if payload.context == ImagePasteRequestContext::VvPopup && !vv_paste_target_is_current(state) {
                cancel_queued_paste_attempt(hwnd,state);
                vv_finish_paste(state);
                return;
            }
            if payload.app_data_generation != state.app_data_generation
                || state.app_data_generation != crate::db_runtime::current_app_data_generation()
            {
                vv_finish_paste(state);
                clear_hotkey_passthrough_state(state);
                return;
            }
            let identity_host = WindowsWindowIdentityHost::new();
            let target = payload.target.0 as HWND;
            let host_visible =
                platform_window::is_visible(hwnd) && !platform_window::is_minimized(hwnd);
            let foreground = identity_host.foreground_handle();
            let foreground_root = identity_host.root_handle(foreground);
            let host_root = identity_host.root_handle(hwnd);
            let target_root = identity_host.root_handle(target);
            let host_matches_foreground_root =
                !host_root.is_null() && !foreground_root.is_null() && foreground_root == host_root;
            let target_matches_foreground_root = !target_root.is_null()
                && !foreground_root.is_null()
                && foreground_root == target_root;
            let activation_mode = if payload.context == ImagePasteRequestContext::VvPopup
                || state.role == WindowRole::Quick
                || state.main_window_noactivate
            {
                ImagePasteHostActivationMode::NoActivate
            } else {
                ImagePasteHostActivationMode::Activating
            };
            let foreground_context_is_current = image_paste_foreground_context_is_current(
                activation_mode,
                host_matches_foreground_root,
                target_matches_foreground_root,
            );
            let current_item_id = state.current_item().map(|item| item.id);
            if !image_paste_request_context_is_current(
                payload.context,
                payload.item_id,
                host_visible,
                foreground_context_is_current,
                current_item_id,
            ) {
                vv_finish_paste(state);
                clear_hotkey_passthrough_state(state);
                return;
            }

            let image_available = payload.image.is_some();
            if payload.context == ImagePasteRequestContext::VvPopup {
                super::vv_trace::event("image.ready", format_args!(
                    "generation={} item_id={} available={image_available}",
                    payload.generation, payload.item_id,
                ));
            }
            let clipboard_written = payload
                .image
                .as_ref()
                .map(|(bytes, width, height)| {
                    platform_clipboard::WindowsClipboardHost::write_image_rgba(
                        bytes, *width, *height,
                    )
                })
                .unwrap_or(false);
            if clipboard_written {
                let (bytes, width, height) = payload.image.as_ref().unwrap();
                note_programmatic_clipboard_write(image_content_signature(bytes, *width, *height));
            }
            let target_available = clipboard_written && identity_host.exists(target);
            if payload.context == ImagePasteRequestContext::VvPopup {
                super::vv_trace::event("image.clipboard", format_args!(
                    "written={clipboard_written} target_available={target_available} sequence={}",
                    platform_clipboard::sequence_number(),
                ));
            }
            let disposition = image_paste_result_disposition(
                image_available,
                clipboard_written,
                target_available,
            );
            if !disposition.executes_completion() {
                vv_finish_paste(state);
            }
            match disposition {
                ImagePasteResultDisposition::ImageUnavailable => {
                    clear_hotkey_passthrough_state(state);
                    show_native_dialog_message(
                        hwnd,
                        tr("图片粘贴", "Image Paste"),
                        tr(
                            "图片数据已丢失或无法读取，请重新复制该图片。",
                            "The image data is missing or unreadable. Copy the image again.",
                        ),
                        NativeDialogLevel::Error,
                    );
                }
                ImagePasteResultDisposition::ClipboardWriteFailed => {
                    clear_hotkey_passthrough_state(state);
                    show_clipboard_write_failure_message(hwnd);
                }
                ImagePasteResultDisposition::TargetUnavailable => {
                    clear_hotkey_passthrough_state(state);
                    show_paste_failure_message(hwnd, state, target);
                }
                ImagePasteResultDisposition::Complete => {
                    debug_assert!(disposition.executes_completion());
                    paste_after_async_image_ready_to_target(
                        hwnd,
                        state,
                        target,
                        payload.hide_main,
                        payload.backspaces,
                        payload.completion,
                    );
                }
            }
            })();
            schedule_hidden_memory_reclaim_after_activity();
        }
        MainAsyncEvent::ImageOcr(payload) => {
            if payload.app_data_generation != crate::db_runtime::current_app_data_generation() {
                return;
            }
            handle_text_processing_result(
                hwnd,
                payload.text,
                payload.error,
                tr("图片转文字失败", "Image OCR failed"),
                tr("图片转文字", "Image OCR"),
            );
        }
        MainAsyncEvent::TextTranslate(payload) => {
            if payload.app_data_generation != crate::db_runtime::current_app_data_generation() {
                return;
            }
            handle_text_processing_result(
                hwnd,
                payload.text,
                payload.error,
                tr("文本翻译失败", "Text translation failed"),
                tr("文本翻译", "Text Translate"),
            );
        }
        MainAsyncEvent::ImageThumbnail(payload) => {
            let ptr = get_state_ptr(hwnd);
            if !ptr.is_null() {
                let state = &mut *ptr;
                if payload.app_data_generation != state.app_data_generation
                    || state.app_data_generation != crate::db_runtime::current_app_data_generation()
                {
                    return;
                }
                state.image_thumb_loading.remove(&payload.item_id);
                if !window_counts_as_visible_for_memory_reclaim(hwnd) {
                    // A late thumbnail must not repopulate a cache already
                    // released when this window was hidden.
                    schedule_hidden_reclaim_after_activity(hwnd,state);
                    return;
                }
                if let Some(image) = payload.image {
                    state.image_thumb_cache.put(payload.item_id, image);
                } else {
                    state.image_thumb_failed.insert(payload.item_id);
                }
                repaint_main_window(hwnd, false);
            }
        }
    }
}

pub(super) unsafe fn handle_text_processing_result(
    hwnd: HWND,
    text: Option<String>,
    error: Option<String>,
    error_prefix: &str,
    title: &str,
) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if let Some(text) = text {
        let normalized = text.replace("\r\n", "\n");
        let preview = build_preview(&normalized);
        let signature = text_content_signature(&normalized);
        let clipboard_written = platform_clipboard::WindowsClipboardHost::write_text(&normalized);
        if clipboard_written {
            note_programmatic_clipboard_write(signature.clone());
        } else {
            show_clipboard_write_failure_message(hwnd);
        }
        state.add_clip_item(
            ClipItem {
                phrase_title: String::new(),
                id: 0,
                kind: ClipKind::Text,
                preview,
                text: Some(normalized),
                rich_text_html: None,
                source_app: String::new(),
                file_paths: None,
                image_bytes: None,
                image_path: None,
                image_width: 0,
                image_height: 0,
                pinned: false,
                group_id: 0,
                created_at: String::new(),
            },
            signature,
        );
        repaint_main_window(hwnd, true);
    } else if let Some(error) = error {
        let message = format!("{error_prefix}: {error}");
        show_native_dialog_message(hwnd, title, &message, NativeDialogLevel::Error);
    }
}
