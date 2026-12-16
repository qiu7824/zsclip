use super::prelude::*;
pub(super) use crate::settings_model::{
    hotkey_preview_text, image_ocr_provider_display, image_ocr_provider_key_from_display,
    mouse_side_button_action_display, mouse_side_button_action_key_from_display,
    normalize_hotkey_key, normalize_hotkey_mod, normalize_mouse_side_button_action,
    normalize_source_tab, paste_sound_display, paste_sound_file_button_text,
    paste_sound_key_from_display, search_engine_display, search_engine_key_from_display,
    search_engine_template, source_tab_all_label, source_tab_category, source_tab_label,
    text_translate_provider_display, text_translate_provider_key_from_display,
    text_translate_target_display, text_translate_target_key_from_display, HOTKEY_KEY_OPTIONS,
    HOTKEY_MOD_OPTIONS, IMAGE_OCR_PROVIDER_OPTIONS, MOUSE_SIDE_BUTTON_ACTION_OPTIONS,
    PASTE_SOUND_OPTIONS, SEARCH_ENGINE_PRESETS, TEXT_TRANSLATE_PROVIDER_OPTIONS,
    TEXT_TRANSLATE_TARGET_OPTIONS,
};

fn legacy_lan_sync_mode() -> String { "bidirectional".into() }
fn legacy_qq_cloud_menu_enabled() -> bool { true }

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AppSettings {
    pub(crate) hotkey_enabled: bool,
    pub(crate) hotkey_mod: String,
    pub(crate) hotkey_key: String,
    pub(crate) mouse_side_button_enabled: bool,
    pub(crate) mouse_side_button_1_action: String,
    pub(crate) mouse_side_button_2_action: String,
    pub(crate) silent_start: bool,
    pub(crate) tray_icon_enabled: bool,
    pub(crate) app_icon_visible: bool,
    pub(crate) dark_mode_enabled: bool,
    pub(crate) follow_system_theme: bool,
    pub(crate) click_hide: bool,
    pub(crate) auto_hide_on_blur: bool,
    pub(crate) edge_auto_hide: bool,
    pub(crate) clipboard_capture_enabled: bool,
    pub(crate) hover_preview: bool,
    pub(crate) auto_start: bool,
    pub(crate) close_without_exit: bool,
    pub(crate) max_items: usize,
    pub(crate) show_pos_mode: String,
    pub(crate) show_mouse_dx: i32,
    pub(crate) show_mouse_dy: i32,
    pub(crate) show_fixed_x: i32,
    pub(crate) show_fixed_y: i32,
    pub(crate) quick_search_enabled: bool,
    pub(crate) notes_plugin_enabled: bool,
    pub(crate) vv_mode_enabled: bool,
    pub(crate) vv_source_tab: usize,
    pub(crate) vv_group_id: i64,
    pub(crate) image_preview_enabled: bool,
    pub(crate) show_pin_button: bool,
    pub(crate) clipboard_window_width: i32,
    pub(crate) clipboard_window_height: i32,
    pub(crate) image_row_height: i32,
    pub(crate) text_row_height: i32,
    pub(crate) file_row_height: i32,
    pub(crate) content_font_size: i32,
    pub(crate) card_view_enabled: bool,
    pub(crate) card_border_enabled: bool,
    pub(crate) card_shadow_enabled: bool,
    pub(crate) rich_text_clipboard_enabled: bool,
    pub(crate) quick_delete_button: bool,
    pub(crate) quick_pin_button: bool,
    pub(crate) quick_edit_button: bool,
    pub(crate) quick_action_order: String,
    pub(crate) category_tabs: Vec<crate::app_core::customization::CategoryTab>,
    pub(crate) context_menu_copy_enabled: bool,
    pub(crate) move_pasted_item_to_top: bool,
    pub(crate) dedupe_filter_enabled: bool,
    pub(crate) persistent_search_box: bool,
    pub(crate) direct_search: bool,
    pub(crate) copy_success_sound_enabled: bool,
    pub(crate) paste_success_sound_enabled: bool,
    pub(crate) paste_success_sound_kind: String,
    pub(crate) paste_success_sound_path: String,
    pub(crate) paste_target_skip_enabled: bool,
    pub(crate) paste_target_skip_class_names: String,
    pub(crate) search_engine: String,
    pub(crate) search_template: String,
    pub(crate) plain_paste_hotkey_enabled: bool,
    pub(crate) plain_paste_hotkey_mod: String,
    pub(crate) plain_paste_hotkey_key: String,
    pub(crate) ai_clean_enabled: bool,
    pub(crate) super_mail_merge_enabled: bool,
    pub(crate) wps_taskpane_enabled: bool,
    pub(crate) grouping_enabled: bool,
    pub(crate) group_type_filter_enabled: bool,
    pub(crate) phrase_titles_enabled: bool,
    pub(crate) cloud_sync_enabled: bool,
    pub(crate) cloud_sync_interval: String,
    pub(crate) cloud_webdav_url: String,
    pub(crate) cloud_webdav_user: String,
    pub(crate) cloud_webdav_pass: String,
    pub(crate) cloud_remote_dir: String,
    pub(crate) cloud_last_sync_status: String,
    pub(crate) lan_sync_enabled: bool,
    #[serde(default = "legacy_lan_sync_mode")]
    pub(crate) lan_sync_mode: String,
    #[serde(default = "legacy_qq_cloud_menu_enabled")]
    pub(crate) qq_cloud_menu_enabled: bool,
    #[serde(default, skip_serializing)]
    pub(crate) q_input_sync_enabled: bool,
    pub(crate) lan_device_name: String,
    pub(crate) lan_device_id: String,
    pub(crate) lan_tcp_port: u16,
    pub(crate) lan_udp_port: u16,
    pub(crate) lan_manual_host: String,
    pub(crate) lan_last_status: String,
    pub(crate) lan_receive_mode: String,
    pub(crate) image_ocr_provider: String,
    pub(crate) image_ocr_cloud_url: String,
    pub(crate) image_ocr_cloud_token: String,
    pub(crate) image_ocr_wechat_dir: String,
    pub(crate) text_translate_provider: String,
    pub(crate) text_translate_app_id: String,
    pub(crate) text_translate_secret: String,
    pub(crate) text_translate_target_lang: String,
    pub(crate) qr_quick_enabled: bool,
    pub(crate) last_window_x: i32,
    pub(crate) last_window_y: i32,
    pub(crate) sticker_x: i32,
    pub(crate) sticker_y: i32,
    pub(crate) sticker_zoom_pct: i32,
    pub(crate) edit_dialog_w: i32,
    pub(crate) edit_dialog_h: i32,
}

impl AppSettings {
    pub(crate) fn content_font_size(&self) -> i32 {
        if self.content_font_size == 0 { 12 } else { self.content_font_size.clamp(12, 20) }
    }
}

#[cfg(test)]
mod appearance_settings_tests {
    use super::AppSettings;

    #[test]
    fn existing_profiles_keep_defaults_and_new_profiles_capture_formatting() {
        let new = AppSettings::default();
        assert!(new.rich_text_clipboard_enabled);
        let old: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(old.rich_text_clipboard_enabled);
        assert_eq!(old.content_font_size, 0);
        assert_eq!(old.content_font_size(), 12);
        assert!(!old.card_view_enabled);
        assert!(old.phrase_titles_enabled);
        let titles_off: AppSettings = serde_json::from_str(r#"{"phrase_titles_enabled":false}"#).unwrap();
        assert!(!titles_off.phrase_titles_enabled);
        let titles_reopened: AppSettings = serde_json::from_slice(&serde_json::to_vec(&titles_off).unwrap()).unwrap();
        assert!(!titles_reopened.phrase_titles_enabled);
        let chosen: AppSettings = serde_json::from_str(r#"{"content_font_size":20,"card_view_enabled":true,"card_border_enabled":false,"card_shadow_enabled":true,"rich_text_clipboard_enabled":false}"#).unwrap();
        let restored: AppSettings = serde_json::from_slice(&serde_json::to_vec(&chosen).unwrap()).unwrap();
        assert_eq!(restored.content_font_size(), 20);
        assert!(restored.card_view_enabled);
        assert!(!restored.card_border_enabled);
        assert!(restored.card_shadow_enabled);
        assert!(!restored.rich_text_clipboard_enabled);
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey_enabled: true,
            hotkey_mod: "Win".to_string(),
            hotkey_key: "V".to_string(),
            mouse_side_button_enabled: false,
            mouse_side_button_1_action: "quick_window".to_string(),
            mouse_side_button_2_action: "vv_mode".to_string(),
            silent_start: false,
            tray_icon_enabled: true,
            app_icon_visible: true,
            dark_mode_enabled: platform_appearance::system_is_dark_mode(),
            follow_system_theme: false,
            click_hide: false,
            auto_hide_on_blur: false,
            edge_auto_hide: false,
            clipboard_capture_enabled: true,
            hover_preview: false,
            auto_start: false,
            close_without_exit: true,
            max_items: 200,
            show_pos_mode: "mouse".to_string(),
            show_mouse_dx: 12,
            show_mouse_dy: 12,
            show_fixed_x: 120,
            show_fixed_y: 120,
            quick_search_enabled: false,
            notes_plugin_enabled: false,
            vv_mode_enabled: true,
            vv_source_tab: 0,
            vv_group_id: 0,
            image_preview_enabled: true,
            show_pin_button: false,
            clipboard_window_width: 300,
            clipboard_window_height: 615,
            image_row_height: 132,
            text_row_height: 44,
            file_row_height: 44,
            content_font_size: 0,
            card_view_enabled: false,
            card_border_enabled: true,
            card_shadow_enabled: true,
            rich_text_clipboard_enabled: true,
            quick_delete_button: true,
            quick_pin_button: false,
            quick_edit_button: false,
            quick_action_order: "delete,pin,edit".into(),
            category_tabs: crate::app_core::customization::default_category_tabs(),
            context_menu_copy_enabled: false,
            move_pasted_item_to_top: false,
            dedupe_filter_enabled: true,
            persistent_search_box: false,
            direct_search: false,
            copy_success_sound_enabled: false,
            paste_success_sound_enabled: false,
            paste_success_sound_kind: "default".to_string(),
            paste_success_sound_path: String::new(),
            paste_target_skip_enabled: false,
            paste_target_skip_class_names: String::new(),
            search_engine: "jzxx".to_string(),
            search_template: search_engine_template("jzxx").to_string(),
            plain_paste_hotkey_enabled: false,
            plain_paste_hotkey_mod: "Ctrl+Shift".to_string(),
            plain_paste_hotkey_key: "V".to_string(),
            ai_clean_enabled: false,
            super_mail_merge_enabled: false,
            wps_taskpane_enabled: false,
            grouping_enabled: true,
            group_type_filter_enabled: false,
            phrase_titles_enabled: true,
            cloud_sync_enabled: false,
            cloud_sync_interval: "1小时".to_string(),
            cloud_webdav_url: String::new(),
            cloud_webdav_user: String::new(),
            cloud_webdav_pass: String::new(),
            cloud_remote_dir: "ZSClip".to_string(),
            cloud_last_sync_status: "未同步".to_string(),
            lan_sync_enabled: false,
            lan_sync_mode: "manual".to_string(),
            qq_cloud_menu_enabled: false,
            q_input_sync_enabled: false,
            lan_device_name: String::new(),
            lan_device_id: String::new(),
            lan_tcp_port: 38473,
            lan_udp_port: 38472,
            lan_manual_host: String::new(),
            lan_last_status: "未启动".to_string(),
            lan_receive_mode: "records_only".to_string(),
            image_ocr_provider: "off".to_string(),
            image_ocr_cloud_url: String::new(),
            image_ocr_cloud_token: String::new(),
            image_ocr_wechat_dir: String::new(),
            text_translate_provider: "off".to_string(),
            text_translate_app_id: String::new(),
            text_translate_secret: String::new(),
            text_translate_target_lang: "zh".to_string(),
            qr_quick_enabled: false,
            last_window_x: -1,
            last_window_y: -1,
            sticker_x: -1,
            sticker_y: -1,
            sticker_zoom_pct: 100,
            edit_dialog_w: 0,
            edit_dialog_h: 0,
        }
    }
}

pub(super) fn group_name_for_display(
    groups: &[ClipGroup],
    group_id: i64,
    all_label: &str,
) -> String {
    crate::settings_model::group_name_for_display_entries(
        groups.iter().map(|group| (group.id, group.name.as_str())),
        group_id,
        all_label,
    )
}

pub(super) fn startup_can_hide(settings: &AppSettings) -> bool {
    settings.silent_start
        && (settings.tray_icon_enabled || settings.hotkey_enabled || startup_mouse_binding_available(settings))
}

pub(super) fn startup_mouse_binding_available(settings: &AppSettings) -> bool {
    let available = |action: &str| {
        let key = normalize_mouse_side_button_action(action);
        key != "none" && (key != "notes" || settings.notes_plugin_enabled)
    };
    settings.mouse_side_button_enabled
        && (available(&settings.mouse_side_button_1_action) || available(&settings.mouse_side_button_2_action))
}

pub(super) fn tray_mode_enabled(settings: &AppSettings) -> bool {
    settings.tray_icon_enabled
}

pub(super) fn close_to_tray_enabled(settings: &AppSettings) -> bool {
    settings.close_without_exit
}

pub(super) fn title_button_visible(_settings: &AppSettings, _key: &str) -> bool {
    true
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(isize)]
pub(crate) enum WindowRole {
    Main = 1,
    Quick = 2,
}

impl WindowRole {
    pub(super) fn from_create_param(value: isize) -> Self {
        match value {
            x if x == WindowRole::Quick as isize => WindowRole::Quick,
            _ => WindowRole::Main,
        }
    }

    pub(super) fn class_name(self) -> &'static str {
        match self {
            WindowRole::Main => CLASS_NAME,
            WindowRole::Quick => QUICK_CLASS_NAME,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowCreateParams {
    pub(crate) role: WindowRole,
    pub(crate) min_size: Option<UiSize>,
}

impl WindowCreateParams {
    pub(super) const fn new(role: WindowRole, min_size: Option<UiSize>) -> Self {
        Self { role, min_size }
    }

    pub(super) fn from_create_param(value: isize) -> Self {
        if value == WindowRole::Quick as isize || value == WindowRole::Main as isize {
            return Self::new(WindowRole::from_create_param(value), None);
        }
        let params = value as *const Self;
        if params.is_null() {
            Self::new(WindowRole::Main, None)
        } else {
            unsafe { *params }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Icons {
    pub(crate) app: isize,
    pub(crate) search: isize,
    pub(crate) setting: isize,
    pub(crate) min: isize,
    pub(crate) close: isize,
    pub(crate) text: isize,
    pub(crate) image: isize,
    pub(crate) file: isize,
    pub(crate) folder: isize,
    pub(crate) pin: isize,
    pub(crate) del: isize,
}

impl Icons {
    pub(super) fn destroy(&mut self) {
        unsafe {
            for icon in [
                &mut self.app,
                &mut self.search,
                &mut self.setting,
                &mut self.min,
                &mut self.close,
                &mut self.text,
                &mut self.image,
                &mut self.file,
                &mut self.folder,
                &mut self.pin,
                &mut self.del,
            ] {
                if *icon != 0 {
                    DestroyIcon(*icon as _);
                    *icon = 0;
                }
            }
        }
    }
}

pub(crate) struct AppState {
    pub(crate) role: WindowRole,
    pub(crate) ui_lifecycle: LifecycleState,
    pub(crate) ui_commands: CommandQueue,
    pub(crate) hwnd: HWND,
    pub(crate) native_min_size: Option<UiSize>,
    pub(crate) search_hwnd: HWND,
    pub(crate) ui_dpi: u32,
    pub(crate) window_interactive_move: bool,
    pub(crate) window_user_resized: bool,
    pub(crate) paint_buffer: platform_gdi::PaintBuffer,
    pub(crate) row_layout_cache: std::cell::RefCell<super::state_runtime::RowLayoutCache>,
    pub(crate) active_category_id: String,
    pub(crate) down_quick_action: Option<(i64, crate::app_core::customization::QuickRowAction)>,
    pub(crate) hover_quick_action: Option<(i64, crate::app_core::customization::QuickRowAction)>,
    pub(crate) hover_category: i32,
    pub(crate) dpi_comp: DpiCompensationState,
    pub(crate) search_font: *mut core::ffi::c_void,
    pub(crate) search_brush: *mut core::ffi::c_void,
    pub(crate) theme: Theme,
    pub(crate) icons: Icons,
    pub(crate) records: Vec<ClipItem>,
    pub(crate) phrases: Vec<ClipItem>,
    pub(crate) record_groups: Vec<ClipGroup>,
    pub(crate) phrase_groups: Vec<ClipGroup>,
    pub(crate) tab_kind_filters: [ClipKindFilter; 2],
    pub(crate) list: ClipListState,
    pub(crate) hover_btn: &'static str,
    pub(crate) down_btn: &'static str,
    pub(crate) down_row: i32,
    pub(super) phrase_drag: Option<(i64, u64)>,
    pub(crate) down_x: i32,
    pub(crate) down_y: i32,
    pub(crate) hover_tab: i32,
    pub(crate) hover_delete_idx: i32,
    pub(crate) last_capture_signature: String,
    pub(crate) last_capture_source_app: String,
    pub(crate) recent_capture_signatures: VecDeque<(String, String, Instant)>,
    pub(crate) recent_lan_message_keys: VecDeque<String>,
    pub(crate) last_capture_at: Option<Instant>,
    pub(crate) last_clipboard_seq: u32,
    pub(crate) clipboard_terminal_sequence: u32,
    pub(crate) settings: AppSettings,
    pub(crate) app_data_generation: u64,
    pub(crate) tray_icon_registered: bool,
    pub(crate) hotkey_registered: bool,
    pub(crate) plain_paste_hotkey_registered: bool,
    pub(crate) clipboard_listener_registered: bool,
    pub(crate) hotkey_conflict_notified: bool,
    pub(crate) startup_recovery_ticks: u8,
    pub(crate) settings_hwnd: HWND,
    pub(crate) hover_scroll: bool,
    pub(crate) scroll_fade_alpha: u8,
    pub(crate) scroll_fade_timer: bool,
    pub(crate) scroll_date_hint_until: Option<Instant>,
    pub(crate) search_debounce_timer: bool,
    pub(super) search_composing: bool,
    pub(crate) hidden_reclaim_timer: bool,
    pub(crate) scroll_dragging: bool,
    pub(crate) scroll_drag_start_y: i32,
    pub(crate) scroll_drag_start_scroll: i32,
    pub(crate) hover_to_top: bool,
    pub(crate) down_to_top: bool,
    pub(super) tab_loads: [TabLoadState; 2],
    pub(super) payload_cache: ItemPayloadCache,
    pub(super) image_thumb_cache: ImageThumbnailCache,
    pub(super) image_thumb_loading: HashSet<i64>,
    pub(super) image_thumb_failed: HashSet<i64>,
    pub(crate) image_paste_generation: u64,
    pub(crate) pending_image_paste_generation: Option<u64>,
    pub(crate) pending_paste_completion: Option<MainPasteCompletionPlan>,
    pub(crate) pending_paste_hide_main: bool,
    pub(crate) vv_popup_visible: bool,
    pub(crate) vv_popup_session_id: u64,
    pub(crate) vv_popup_protection_revision: Option<String>,
    pub(crate) vv_popup_focus: HWND,
    pub(crate) vv_popup_preview_index: Option<usize>,
    pub(crate) vv_popup_hover_index: Option<usize>,
    pub(crate) vv_popup_paint_buffer: platform_gdi::PaintBuffer,
    pub(crate) vv_paste_guard: Option<(u64, isize, isize)>,
    pub(crate) vv_popup_pending_target: HWND,
    pub(crate) vv_popup_pending_retries: u8,
    pub(crate) vv_popup_target: HWND,
    pub(crate) vv_popup_replaces_ime: bool,
    pub(crate) vv_popup_trigger_text_visible: bool,
    pub(crate) vv_popup_group_id: i64,
    pub(super) vv_popup_items: Vec<VvPopupEntry>,
    pub(crate) paste_target_override: HWND,
    pub(crate) paste_backspace_count: u8,
    pub(crate) paste_focus_retry_attempts: u8,
    pub(crate) hotkey_passthrough_active: bool,
    pub(crate) hotkey_passthrough_target: HWND,
    pub(crate) hotkey_passthrough_focus: HWND,
    pub(crate) hotkey_passthrough_edit: HWND,
    pub(crate) plain_text_paste_mode: bool,
    pub(crate) main_window_noactivate: bool,
    pub(crate) window_pinned: bool,
    pub(crate) edge_hidden: bool,
    pub(crate) edge_hidden_side: i32,
    pub(crate) edge_restore_x: i32,
    pub(crate) edge_restore_y: i32,
    pub(crate) edge_docked_left: i32,
    pub(crate) edge_docked_top: i32,
    pub(crate) edge_docked_right: i32,
    pub(crate) edge_docked_bottom: i32,
    pub(crate) edge_hide_armed: bool,
    pub(crate) edge_hide_pending_until: Option<Instant>,
    pub(crate) edge_hide_grace_until: Option<Instant>,
    pub(crate) edge_restore_wait_leave: bool,
    pub(crate) edge_anim_from_x: i32,
    pub(crate) edge_anim_from_y: i32,
    pub(crate) edge_anim_to_x: i32,
    pub(crate) edge_anim_to_y: i32,
    pub(crate) edge_anim_until: Option<Instant>,
    pub(crate) cloud_sync_in_progress: bool,
    pub(crate) cloud_sync_next_due: Option<Instant>,
}

impl Deref for AppState {
    type Target = ClipListState;

    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

impl DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.list
    }
}

pub(super) struct VvHookState {
    pub(super) session: crate::app_core::vv_session::VvInputSession,
    pub(super) session_input_revision: u64,
    pub(super) last_v_input_revision: u64,
    pub(super) last_v_focus: isize,
    pub(super) main_hwnd: isize,
    pub(super) enabled: bool,
    pub(super) trigger_vk: u32,
    pub(super) last_v_target: isize,
    pub(super) last_was_v: bool,
    pub(super) last_v_at: Option<Instant>,
    pub(super) popup_active: bool,
    pub(super) popup_target: isize,
    pub(super) popup_menu_active: bool,
    pub(super) popup_menu_grace_until: Option<Instant>,
}

impl Default for VvHookState {
    fn default() -> Self {
        Self {
            session: crate::app_core::vv_session::VvInputSession::default(),
            session_input_revision: 0,
            last_v_input_revision: 0,
            last_v_focus: 0,
            main_hwnd: 0,
            enabled: false,
            trigger_vk: b'V' as u32,
            last_v_target: 0,
            last_was_v: false,
            last_v_at: None,
            popup_active: false,
            popup_target: 0,
            popup_menu_active: false,
            popup_menu_grace_until: None,
        }
    }
}

const ITEM_PAYLOAD_CACHE_LIMIT: usize = 256;
const IMAGE_THUMB_CACHE_LIMIT: usize = 96;

#[cfg(test)]
mod payload_cache_tests {
    use super::*;

    fn item(id: i64) -> ClipItem {
        ClipItem {
            id,
            phrase_title: String::new(),
            kind: ClipKind::Text,
            preview: "sample".into(),
            text: None,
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
        }
    }

    #[test]
    fn payload_cache_bounds_large_text_by_bytes_not_just_record_count() {
        let mut cache = ItemPayloadCache::default();
        let mut text = item(1);
        text.text = Some("x".repeat(8 * 1024 * 1024));
        for id in 1..=12 {
            text.id = id;
            cache.put(&text);
        }
        assert!(cache.entries.values().map(item_payload_size).sum::<usize>() <= 32 * 1024 * 1024);
        assert!(cache.entries.len() < 5);
        assert!(cache.entries.contains_key(&12));
        assert!(!cache.entries.contains_key(&1));
    }

    #[test]
    fn file_backed_image_cache_keeps_path_instead_of_duplicate_pixels() {
        let mut cache = ItemPayloadCache::default();
        let mut image = item(7);
        image.kind = ClipKind::Image;
        image.image_path = Some("image.bmp".into());
        image.image_bytes = Some(vec![0; 32 * 1024 * 1024]);
        cache.put(&image);
        let cached = cache.get(7).unwrap();
        assert!(cached.image_bytes.is_none());
        assert_eq!(cached.image_path, image.image_path);
        assert!(image.image_bytes.is_some());
    }
}

#[derive(Default)]
pub(super) struct ItemPayloadCache {
    entries: HashMap<i64, ClipItem>,
    order: VecDeque<i64>,
}

impl ItemPayloadCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub(super) fn remove(&mut self, id: i64) {
        self.entries.remove(&id);
        self.order.retain(|cached| *cached != id);
    }

    pub(super) fn get(&mut self, id: i64) -> Option<ClipItem> {
        let item = self.entries.get(&id).cloned()?;
        self.touch(id);
        Some(item)
    }

    pub(super) fn put(&mut self, item: &ClipItem) {
        let id = item.id;
        if id <= 0 {
            return;
        }
        let discarded_image_bytes = if item.image_path.is_some() {
            item.image_bytes.as_ref().map(Vec::capacity).unwrap_or(0)
        } else {
            0
        };
        if item_payload_size(item).saturating_sub(discarded_image_bytes) > 32 * 1024 * 1024 {
            self.remove(id);
            return;
        }
        let cached = ClipItem {
            id,
            phrase_title: item.phrase_title.clone(),
            kind: item.kind,
            preview: item.preview.clone(),
            text: item.text.clone(),
            rich_text_html: item.rich_text_html.clone(),
            source_app: item.source_app.clone(),
            file_paths: item.file_paths.clone(),
            image_bytes: if item.image_path.is_some() {
                None
            } else {
                item.image_bytes.clone()
            },
            image_path: item.image_path.clone(),
            image_width: item.image_width,
            image_height: item.image_height,
            pinned: item.pinned,
            group_id: item.group_id,
            created_at: item.created_at.clone(),
        };
        self.entries.insert(id, cached);
        self.touch(id);
        while self.order.len() > ITEM_PAYLOAD_CACHE_LIMIT
            || self.entries.values().map(item_payload_size).sum::<usize>() > 32 * 1024 * 1024
        {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
    }

    fn touch(&mut self, id: i64) {
        self.order.retain(|cached| *cached != id);
        self.order.push_back(id);
    }
}

fn item_payload_size(item: &ClipItem) -> usize {
    item.text.as_ref().map(|s| s.capacity()).unwrap_or(0)
        + item
            .rich_text_html
            .as_ref()
            .map(|s| s.capacity())
            .unwrap_or(0)
        + item
            .image_bytes
            .as_ref()
            .map(|bytes| bytes.capacity())
            .unwrap_or(0)
        + item.preview.capacity()
        + item.source_app.capacity()
        + item.created_at.capacity()
        + item.image_path.as_ref().map(String::capacity).unwrap_or(0)
        + item
            .file_paths
            .as_ref()
            .map(|paths| {
                paths.capacity() * std::mem::size_of::<String>()
                    + paths.iter().map(String::capacity).sum::<usize>()
            })
            .unwrap_or(0)
}

#[derive(Default)]
pub(super) struct ImageThumbnailCache {
    entries: HashMap<i64, ImageThumbnail>,
    order: VecDeque<i64>,
}

impl ImageThumbnailCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub(super) fn remove(&mut self, id: i64) {
        self.entries.remove(&id);
        self.order.retain(|cached| *cached != id);
    }

    pub(super) fn get(&mut self, id: i64) -> Option<ImageThumbnail> {
        let image = self.entries.get(&id).cloned()?;
        self.touch(id);
        Some(image)
    }

    pub(super) fn put(&mut self, id: i64, image: ImageThumbnail) {
        if id <= 0 {
            return;
        }
        self.entries.insert(id, image);
        self.touch(id);
        while self.order.len() > IMAGE_THUMB_CACHE_LIMIT
            || self
                .entries
                .values()
                .map(|image| image.bytes.len())
                .sum::<usize>()
                > 24 * 1024 * 1024
        {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
    }

    fn touch(&mut self, id: i64) {
        self.order.retain(|cached| *cached != id);
        self.order.push_back(id);
    }
}

#[derive(Clone)]
pub(super) struct VvPopupEntry {
    pub(super) index: usize,
    pub(super) item: ClipItem,
}

#[derive(Clone)]
pub(super) struct PageLoadResult {
    pub(super) hwnd: isize,
    pub(super) tab: usize,
    pub(super) request_seq: u64,
    pub(super) app_data_generation: u64,
    pub(super) query: ItemsQuery,
    pub(super) reset: bool,
    pub(super) items: Vec<ClipItem>,
    pub(super) next_cursor: Option<ItemsCursor>,
    pub(super) has_more: bool,
    pub(super) error: Option<String>,
    pub(super) protection_revision: String,
}

pub(super) struct CloudSyncResult {
    pub(super) hwnd: isize,
    pub(super) action: CloudSyncAction,
    pub(super) auto_triggered: bool,
    pub(super) result: Result<CloudSyncOutcome, String>,
}

static VV_HOOK_STATE: OnceLock<Mutex<VvHookState>> = OnceLock::new();
static VV_KEYBOARD_HOOK: OnceLock<Mutex<isize>> = OnceLock::new();
static QUICK_ESCAPE_KEYBOARD_HOOK: OnceLock<Mutex<isize>> = OnceLock::new();
static OUTSIDE_CLICK_MOUSE_HOOK: OnceLock<Mutex<isize>> = OnceLock::new();
static LATEST_PAGE_REQUESTS: OnceLock<Mutex<LatestPageRequests>> = OnceLock::new();
pub(super) static VV_POPUP_HWND: OnceLock<isize> = OnceLock::new();
static PAGE_LOAD_RESULTS: OnceLock<Mutex<VecDeque<PageLoadResult>>> = OnceLock::new();
static CLOUD_SYNC_RESULTS: OnceLock<Mutex<VecDeque<CloudSyncResult>>> = OnceLock::new();
static SHARED_TAB_VIEW_STATE: OnceLock<Mutex<SharedTabViewState>> = OnceLock::new();

pub(super) fn vv_hook_state() -> &'static Mutex<VvHookState> {
    VV_HOOK_STATE.get_or_init(|| Mutex::new(VvHookState::default()))
}

pub(super) fn vv_hook_handle() -> &'static Mutex<isize> {
    VV_KEYBOARD_HOOK.get_or_init(|| Mutex::new(0))
}

pub(super) fn vv_hook_registered() -> bool {
    vv_hook_handle()
        .lock()
        .ok()
        .map(|handle| *handle != 0)
        .unwrap_or(false)
}

pub(super) fn quick_escape_keyboard_hook_handle() -> &'static Mutex<isize> {
    QUICK_ESCAPE_KEYBOARD_HOOK.get_or_init(|| Mutex::new(0))
}

pub(super) fn outside_click_mouse_hook_handle() -> &'static Mutex<isize> {
    OUTSIDE_CLICK_MOUSE_HOOK.get_or_init(|| Mutex::new(0))
}

#[derive(Default)]
struct LatestPageRequests {
    requests: HashMap<(isize, usize), u64>,
}

impl LatestPageRequests {
    fn mark(&mut self, hwnd: isize, tab: usize, request_seq: u64) {
        self.requests.insert((hwnd, tab), request_seq);
    }

    fn is_latest(&self, hwnd: isize, tab: usize, request_seq: u64) -> bool {
        self.requests.get(&(hwnd, tab)).copied() == Some(request_seq)
    }

    fn clear_window(&mut self, hwnd: isize) {
        self.requests
            .retain(|(request_hwnd, _), _| *request_hwnd != hwnd);
    }
}

fn latest_page_requests() -> &'static Mutex<LatestPageRequests> {
    LATEST_PAGE_REQUESTS.get_or_init(|| Mutex::new(LatestPageRequests::default()))
}

pub(super) fn mark_latest_page_request(hwnd: isize, tab: usize, request_seq: u64) {
    if let Ok(mut requests) = latest_page_requests().lock() {
        requests.mark(hwnd, tab, request_seq);
    }
}

pub(super) fn page_request_is_latest(hwnd: isize, tab: usize, request_seq: u64) -> bool {
    latest_page_requests()
        .lock()
        .ok()
        .map(|requests| requests.is_latest(hwnd, tab, request_seq))
        .unwrap_or(false)
}

pub(super) fn page_load_results() -> &'static Mutex<VecDeque<PageLoadResult>> {
    PAGE_LOAD_RESULTS.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub(super) fn cloud_sync_results() -> &'static Mutex<VecDeque<CloudSyncResult>> {
    CLOUD_SYNC_RESULTS.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn shared_tab_view_state() -> &'static Mutex<SharedTabViewState> {
    SHARED_TAB_VIEW_STATE.get_or_init(|| Mutex::new(SharedTabViewState::default()))
}

pub(super) fn clear_page_load_results_for_hwnd(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    if let Ok(mut queue) = page_load_results().lock() {
        let target = hwnd as isize;
        queue.retain(|result| result.hwnd != target);
    }
    if let Ok(mut requests) = latest_page_requests().lock() {
        requests.clear_window(hwnd as isize);
    }
}

pub(super) fn clear_cloud_sync_results_for_hwnd(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    if let Ok(mut queue) = cloud_sync_results().lock() {
        let target = hwnd as isize;
        queue.retain(|result| result.hwnd != target);
    }
}

pub(super) fn vv_popup_menu_active() -> bool {
    vv_hook_state()
        .lock()
        .ok()
        .map(|guard| {
            guard.popup_menu_active
                || guard
                    .popup_menu_grace_until
                    .map(|until| until > Instant::now())
                    .unwrap_or(false)
        })
        .unwrap_or(false)
}

pub(super) fn vv_set_popup_menu_active(active: bool) {
    if let Ok(mut guard) = vv_hook_state().lock() {
        guard.popup_menu_active = active;
        guard.popup_menu_grace_until = if active {
            None
        } else {
            Some(Instant::now() + std::time::Duration::from_millis(VV_POPUP_MENU_GRACE_MS))
        };
    }
}

impl AppState {
    pub(super) fn new(
        role: WindowRole,
        hwnd: HWND,
        search_hwnd: HWND,
        icons: Icons,
        native_min_size: Option<UiSize>,
    ) -> Self {
        let (mut settings, app_data_generation) = load_settings_with_generation();
        settings.auto_start = is_autostart_enabled();
        let cloud_sync_next_due = if cloud_sync_should_schedule(&settings) {
            Some(Instant::now() + cloud_sync_interval(&settings.cloud_sync_interval))
        } else {
            None
        };
        platform_appearance::set_dark_mode_enabled(settings.effective_dark_mode());
        let theme = Theme::default();
        let mut state = Self {
            role,
            ui_lifecycle: LifecycleState::new(),
            ui_commands: CommandQueue::default(),
            hwnd,
            native_min_size,
            search_hwnd,
            ui_dpi: unsafe { crate::platform::dpi::layout_dpi_for_window(hwnd) },
            window_interactive_move: false,
            window_user_resized: false,
            paint_buffer: platform_gdi::PaintBuffer::default(),
            row_layout_cache: std::cell::RefCell::new(Default::default()),
            active_category_id: String::new(),
            down_quick_action: None,
            hover_quick_action: None,
            hover_category: -1,
            dpi_comp: DpiCompensationState::default(),
            search_font: null_mut(),
            search_brush: null_mut(),
            theme,
            icons,
            records: Vec::new(),
            phrases: Vec::new(),
            record_groups: Vec::new(),
            phrase_groups: Vec::new(),
            tab_kind_filters: [ClipKindFilter::All, ClipKindFilter::All],
            list: ClipListState {
                search_on: settings.persistent_search_box || settings.direct_search,
                ..ClipListState::default()
            },
            hover_btn: "",
            down_btn: "",
            down_row: -1,
            phrase_drag: None,
            down_x: 0,
            down_y: 0,
            hover_tab: -1,
            hover_delete_idx: -1,
            last_capture_signature: String::new(),
            last_capture_source_app: String::new(),
            recent_capture_signatures: VecDeque::new(),
            recent_lan_message_keys: VecDeque::new(),
            last_capture_at: None,
            last_clipboard_seq: 0,
            clipboard_terminal_sequence: 0,
            settings,
            app_data_generation,
            tray_icon_registered: false,
            hotkey_registered: false,
            plain_paste_hotkey_registered: false,
            clipboard_listener_registered: false,
            hotkey_conflict_notified: false,
            startup_recovery_ticks: 0,
            settings_hwnd: null_mut(),
            hover_scroll: false,
            scroll_fade_alpha: 0,
            scroll_fade_timer: false,
            scroll_date_hint_until: None,
            search_debounce_timer: false,
            search_composing: false,
            hidden_reclaim_timer: false,
            scroll_dragging: false,
            scroll_drag_start_y: 0,
            scroll_drag_start_scroll: 0,
            hover_to_top: false,
            down_to_top: false,
            tab_loads: [TabLoadState::default(), TabLoadState::default()],
            payload_cache: ItemPayloadCache::default(),
            image_thumb_cache: ImageThumbnailCache::default(),
            image_thumb_loading: HashSet::new(),
            image_thumb_failed: HashSet::new(),
            image_paste_generation: 0,
            pending_image_paste_generation: None,
            pending_paste_completion: None,
            pending_paste_hide_main: false,
            vv_popup_visible: false,
            vv_popup_session_id: 0,
            vv_popup_protection_revision: None,
            vv_popup_focus: null_mut(),
            vv_popup_preview_index: None,
            vv_popup_hover_index: None,
            vv_popup_paint_buffer: platform_gdi::PaintBuffer::default(),
            vv_paste_guard: None,
            vv_popup_pending_target: null_mut(),
            vv_popup_pending_retries: 0,
            vv_popup_target: null_mut(),
            vv_popup_replaces_ime: false,
            vv_popup_trigger_text_visible: false,
            vv_popup_group_id: 0,
            vv_popup_items: Vec::new(),
            paste_target_override: null_mut(),
            paste_backspace_count: 0,
            paste_focus_retry_attempts: 0,
            hotkey_passthrough_active: false,
            hotkey_passthrough_target: null_mut(),
            hotkey_passthrough_focus: null_mut(),
            hotkey_passthrough_edit: null_mut(),
            plain_text_paste_mode: false,
            main_window_noactivate: false,
            window_pinned: false,
            edge_hidden: false,
            edge_hidden_side: EDGE_AUTO_HIDE_NONE,
            edge_restore_x: 0,
            edge_restore_y: 0,
            edge_docked_left: 0,
            edge_docked_top: 0,
            edge_docked_right: 0,
            edge_docked_bottom: 0,
            edge_hide_armed: false,
            edge_hide_pending_until: None,
            edge_hide_grace_until: None,
            edge_restore_wait_leave: false,
            edge_anim_from_x: 0,
            edge_anim_from_y: 0,
            edge_anim_to_x: 0,
            edge_anim_to_y: 0,
            edge_anim_until: None,
            cloud_sync_in_progress: false,
            cloud_sync_next_due,
        };
        apply_shared_tab_view_state(&mut state);
        if state.settings.category_tabs != crate::app_core::customization::default_category_tabs() {
            state.reconcile_category();
        }
        state
    }

    pub(super) fn items_for_tab(&self, tab: usize) -> &Vec<ClipItem> {
        if tab == 0 {
            &self.records
        } else {
            &self.phrases
        }
    }

    pub(super) fn groups_for_tab(&self, tab: usize) -> &Vec<ClipGroup> {
        if normalize_source_tab(tab) == 0 {
            &self.record_groups
        } else {
            &self.phrase_groups
        }
    }

    pub(super) fn items_for_tab_mut(&mut self, tab: usize) -> &mut Vec<ClipItem> {
        self.row_layout_cache.get_mut().clear();
        if tab == 0 {
            &mut self.records
        } else {
            &mut self.phrases
        }
    }

    pub(super) fn active_items(&self) -> &Vec<ClipItem> {
        self.items_for_tab(self.tab_index)
    }

    pub(super) fn load_state_for_tab(&self, tab: usize) -> &TabLoadState {
        &self.tab_loads[tab.min(self.tab_loads.len() - 1)]
    }

    pub(super) fn load_state_for_tab_mut(&mut self, tab: usize) -> &mut TabLoadState {
        let idx = tab.min(self.tab_loads.len() - 1);
        &mut self.tab_loads[idx]
    }

    pub(super) fn active_load_state(&self) -> &TabLoadState {
        self.load_state_for_tab(self.tab_index)
    }

    pub(super) fn current_item(&self) -> Option<&ClipItem> {
        if self.sel_idx < 0 {
            return None;
        }
        let src_idx = self.visible_src_idx(self.sel_idx as usize)?;
        self.active_items().get(src_idx)
    }

    pub(super) fn visible_count(&self) -> usize {
        self.visible_len
    }

    pub(super) fn visible_src_idx(&self, visible_idx: usize) -> Option<usize> {
        if self.search_results_pending() {
            return None;
        }
        if visible_idx < self.visible_len {
            Some(visible_idx)
        } else {
            None
        }
    }

    pub(super) fn current_item_owned(&self) -> Option<ClipItem> {
        self.current_item().cloned()
    }

    pub(crate) fn refilter(&mut self) {
        self.row_layout_cache.get_mut().clear();
        self.ensure_tab_query_loaded(self.list.tab_index);
        let visible_len = self.active_items().len();
        self.list.apply_visible_len(visible_len);
        self.clamp_scroll();
        self.maybe_request_more_for_active_tab();
    }

    pub(super) fn search_results_pending(&self) -> bool {
        let load = self.active_load_state();
        self.search_composing || self.search_debounce_timer || (load.loading && load.next_cursor.is_none())
            || load.error.is_some()
    }

    pub(super) fn desired_query_for_tab(&self, tab: usize) -> ItemsQuery {
        let custom = !self.active_category_id.is_empty();
        let tab_kind_filters = if self.settings.group_type_filter_enabled || custom {
            self.tab_kind_filters
        } else {
            [ClipKindFilter::All, ClipKindFilter::All]
        };
        let mut query = ItemsQuery::for_tab(
            tab,
            self.settings.grouping_enabled || custom,
            self.tab_group_filters,
            tab_kind_filters,
            &self.search_text,
        );
        if tab == self.tab_index {
            if let Some(id) = self.active_manual_tab_id() {
                query.manual_tab_id = Some(id.to_string());
                query.category = -1;
                query.group_id = 0;
                query.kind_filter = ClipKindFilter::All;
            }
        }
        query
    }

    pub(super) fn invalidate_tab_query(&mut self, tab: usize, clear_items: bool) {
        if tab >= self.tab_loads.len() {
            return;
        }
        let load = self.load_state_for_tab_mut(tab);
        load.invalidate();
        if clear_items {
            self.items_for_tab_mut(tab).clear();
        }
    }

    pub(super) fn invalidate_all_queries(&mut self) {
        self.invalidate_tab_query(0, true);
        self.invalidate_tab_query(1, true);
    }

    pub(super) fn ensure_tab_query_loaded(&mut self, tab: usize) {
        // A concurrent clipboard refresh must not bypass input coalescing.
        if self.search_composing || self.search_debounce_timer {
            return;
        }
        let desired = self.desired_query_for_tab(tab);
        let load = self.load_state_for_tab(tab);
        if load.query.as_ref() == Some(&desired) && load.error.is_none() {
            return;
        }
        self.request_tab_page(tab, desired, None, true);
    }

    pub(super) fn request_tab_page(
        &mut self,
        tab: usize,
        query: ItemsQuery,
        cursor: Option<ItemsCursor>,
        reset: bool,
    ) {
        if tab >= self.tab_loads.len() {
            return;
        }

        let request_seq = {
            let load = self.load_state_for_tab_mut(tab);
            load.begin_request(query.clone(), reset)
        };

        // Keep the last painted page while searching; interactions are gated by
        // search_results_pending until the new page is atomically applied.

        spawn_items_page_load(
            self.hwnd,
            tab,
            request_seq,
            self.app_data_generation,
            query,
            cursor,
            reset,
        );
    }

    pub(super) fn maybe_request_more_for_active_tab(&mut self) {
        if self.search_debounce_timer || self.search_composing {
            return;
        }
        let tab = self.tab_index;
        let (query, cursor, loading, has_more) = {
            let load = self.load_state_for_tab(tab);
            (
                load.query.clone(),
                load.next_cursor,
                load.loading,
                load.has_more,
            )
        };
        if loading || !has_more {
            return;
        }
        let Some(query) = query else {
            return;
        };
        let loaded = self.active_items().len();
        if loaded == 0 {
            return;
        }
        let last_visible = self
            .layout()
            .row_index_at_offset(self.scroll_y + self.list_view_height())
            .max(0) as usize
            + ITEMS_LOAD_AHEAD_ROWS as usize;
        if last_visible >= loaded {
            self.request_tab_page(tab, query, cursor, false);
        }
    }

    pub(super) fn apply_page_load_result(&mut self, result: PageLoadResult) -> bool {
        if result.tab >= self.tab_loads.len() {
            return false;
        }

        let should_apply = {
            let load = self.load_state_for_tab(result.tab);
            load.accepts_result(result.request_seq, &result.query)
        };
        if !should_apply {
            return false;
        }

        {
            let load = self.load_state_for_tab_mut(result.tab);
            load.finish_request(result.error.clone(), result.next_cursor, result.has_more);
        }

        if result.error.is_none() {
            let target = self.items_for_tab_mut(result.tab);
            if result.reset {
                *target = result.items;
            } else {
                for item in result.items {
                    if !target.iter().any(|loaded| loaded.id == item.id) {
                        target.push(item);
                    }
                }
            }
        }

        if result.tab == self.tab_index {
            self.list.apply_visible_len(self.active_items().len());
            if result.reset && self.search_on {
                // A queued hover from the old page must not open a preview
                // for an unrelated row under the stationary pointer.
                self.hover_idx = -1;
                self.hover_quick_action = None;
                self.scroll_date_hint_until = None;
            }
            self.clamp_scroll();
            self.maybe_request_more_for_active_tab();
        }

        true
    }

    pub(super) fn clear_selection(&mut self) {
        self.list.clear_selection();
        self.down_row = -1;
        self.down_x = 0;
        self.down_y = 0;
    }

    pub(super) fn selected_source_indices(&self) -> Vec<usize> {
        if self.search_results_pending() {
            return Vec::new();
        }
        self.list.selected_source_indices()
    }
}

pub(crate) fn remember_shared_tab_view_state(state: &AppState) {
    if let Ok(mut shared) = shared_tab_view_state().lock() {
        shared.tab_index = normalize_source_tab(state.tab_index);
        shared.tab_group_filters = state.tab_group_filters;
    }
}

pub(crate) fn apply_shared_tab_view_state(state: &mut AppState) -> bool {
    let Ok(shared) = shared_tab_view_state().lock() else {
        return false;
    };
    let next_tab = normalize_source_tab(shared.tab_index);
    let next_filters = shared.tab_group_filters;
    let changed = state.tab_index != next_tab || state.tab_group_filters != next_filters;
    state.tab_index = next_tab;
    state.tab_group_filters = next_filters;
    state.current_group_filter = next_filters[next_tab];
    changed
}

#[cfg(test)]
mod tests {
    use super::LatestPageRequests;

    #[test]
    fn latest_page_requests_reject_stale_work_and_clear_destroyed_window() {
        let mut requests = LatestPageRequests::default();
        requests.mark(10, 0, 1);
        requests.mark(10, 0, 2);
        requests.mark(20, 0, 1);

        assert!(!requests.is_latest(10, 0, 1));
        assert!(requests.is_latest(10, 0, 2));
        assert!(requests.is_latest(20, 0, 1));

        requests.clear_window(10);
        assert!(!requests.is_latest(10, 0, 2));
        assert!(requests.is_latest(20, 0, 1));
    }
}
