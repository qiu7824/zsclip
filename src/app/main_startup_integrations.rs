use super::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

static TASKBAR_CREATED_MESSAGE: OnceLock<u32> = OnceLock::new();

pub(super) fn taskbar_created_message() -> u32 {
    *TASKBAR_CREATED_MESSAGE
        .get_or_init(|| platform_window::register_window_message("TaskbarCreated"))
}

// Explorer can block a notification-area call for seconds. Keep those calls
// off the window / low-level input hook thread and serialize them per owner.
// Each enable request gets a fresh receipt, so a late reply cannot confirm a
// later request after an Explorer restart or a rapid off/on toggle.
type TrayRequest = Option<Arc<AtomicBool>>;

pub(super) struct TrayWorker {
    sender: Option<mpsc::Sender<TrayRequest>>,
    thread: Option<std::thread::JoinHandle<()>>,
    current: TrayRequest,
}

impl TrayWorker {
    pub(super) fn start(hwnd: HWND, check_interval: Duration) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<TrayRequest>();
        let owner = hwnd as isize;
        let thread = std::thread::Builder::new().name("zsclip-tray".into()).spawn(move || {
            let hwnd = owner as HWND;
            // The worker owns a separate icon until its last shell call returns.
            let mut icons = load_icons();
            let mut active: TrayRequest = None;
            let mut delay = check_interval;
            loop {
                let request = if active.is_some() {
                    receiver.recv_timeout(delay)
                } else {
                    receiver.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                match request {
                    Ok(next) => {
                        active = receiver.try_iter().last().unwrap_or(next);
                        delay = Duration::from_millis(500);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if active.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                            && crate::platform::tray_icon::is_registered(hwnd, TRAY_UID)
                        {
                            continue;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if let Some(confirmed) = &active {
                    let installed = unsafe { add_tray_icon_localized(hwnd, icons.app) };
                    confirmed.store(installed, Ordering::Relaxed);
                    delay = if installed {
                        check_interval
                    } else {
                        (delay * 2).min(Duration::from_secs(15))
                    };
                } else {
                    unsafe { remove_tray_icon(hwnd) };
                }
            }
            if active.is_some() {
                unsafe { remove_tray_icon(hwnd) };
            }
            icons.destroy();
        })?;
        Ok(Self { sender: Some(sender), thread: Some(thread), current: None })
    }

    fn request(&mut self, enabled: bool) -> bool {
        self.current = enabled.then(|| Arc::new(AtomicBool::new(false)));
        self.sender.as_ref().is_some_and(|tx| tx.send(self.current.clone()).is_ok())
    }

    pub(super) fn registered(&self) -> bool {
        self.current.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

impl Drop for TrayWorker {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn tray_registered(state: &AppState) -> bool {
    state.tray_worker.as_ref().is_some_and(TrayWorker::registered)
}

pub(super) unsafe fn sync_main_tray_icon(hwnd: HWND, state: &mut AppState) {
    if state.role != WindowRole::Main || hwnd.is_null() {
        return;
    }
    let enabled = tray_mode_enabled(&state.settings);
    if enabled && state.tray_worker.is_none() {
        state.tray_worker = TrayWorker::start(hwnd, Duration::from_secs(30)).ok();
    }
    if let Some(worker) = &mut state.tray_worker {
        if !worker.request(enabled) {
            state.tray_worker = None;
        }
    }
}

pub(super) unsafe fn retry_startup_integrations(hwnd: HWND, state: &mut AppState) {
    if state.role != WindowRole::Main || state.startup_recovery_ticks == 0 {
        return;
    }

    if tray_mode_enabled(&state.settings) && state.tray_worker.is_none() {
        sync_main_tray_icon(hwnd, state);
    }

    let hotkey_conflict = state.settings.hotkey_enabled
        && !state.hotkey_registered
        && try_register_hotkey_for(hwnd, state) == Err(hotkey::ERROR_HOTKEY_ALREADY_REGISTERED);

    if state.settings.plain_paste_hotkey_enabled && !state.plain_paste_hotkey_registered {
        register_plain_paste_hotkey_for(hwnd, state);
    }

    if state.settings.vv_mode_enabled && !vv_hook_registered() {
        let _ = update_vv_mode_hook(hwnd, true);
    }

    if !state.clipboard_listener_registered {
        register_clipboard_listener_for(hwnd, state);
    }

    if startup_integrations_need_retry(state) {
        state.startup_recovery_ticks -= 1;
    } else {
        state.startup_recovery_ticks = 0;
    }
    if state.startup_recovery_ticks != 0 {
        return;
    }

    timer::stop(hwnd, ID_TIMER_STARTUP_RECOVERY);
    if hotkey_conflict && tray_registered(state) && !state.hotkey_conflict_notified {
        state.hotkey_conflict_notified = true;
        crate::platform::tray_icon::notify(
            hwnd, TRAY_UID, translate("快捷键冲突").as_ref(), &hotkey_conflict_message(state),
        );
    }
    if startup_can_hide(&state.settings)
        && !tray_registered(state)
        && !state.hotkey_registered
        && !startup_mouse_binding_available(&state.settings)
        && !platform_window::is_visible(hwnd)
    {
        platform_window::show_no_activate(hwnd);
    }
    // Tray repair continues independently even after the startup timer ends.
    if (state.settings.hotkey_enabled && !state.hotkey_registered)
        || (tray_mode_enabled(&state.settings) && state.tray_worker.is_none())
    {
        state.startup_recovery_ticks = 1;
        timer::start(hwnd, ID_TIMER_STARTUP_RECOVERY, 15_000);
    }
}

fn startup_integrations_need_retry(state: &AppState) -> bool {
    state.role == WindowRole::Main
        && ((tray_mode_enabled(&state.settings) && !tray_registered(state))
            || (state.settings.hotkey_enabled && !state.hotkey_registered)
            || (state.settings.plain_paste_hotkey_enabled && !state.plain_paste_hotkey_registered)
            || (state.settings.vv_mode_enabled && !vv_hook_registered())
            || !state.clipboard_listener_registered)
}

pub(super) fn arm_startup_recovery_if_needed(state: &mut AppState) {
    if startup_integrations_need_retry(state) {
        state.startup_recovery_ticks = STARTUP_RECOVERY_TICKS;
        timer::start(state.hwnd, ID_TIMER_STARTUP_RECOVERY, 500);
    }
}

pub(super) unsafe fn notify_update_state_changed() {
    for hwnd in window_host_hwnds() {
        if hwnd.is_null() {
            continue;
        }
        platform_window::post_hwnd_message(hwnd, WM_UPDATE_CHECK_READY, 0, 0);
    }
}
