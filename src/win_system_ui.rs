use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

pub(crate) use crate::app_core::{
    settings_timer_task_for_id, SettingsComponentKind, SettingsTimerIds, SettingsTimerTask,
};
use crate::i18n::translate;
use crate::platform::gdi as platform_gdi;
use crate::platform::ui_renderer::{self, TextSize};
use crate::platform::string::to_wide;
use crate::platform::system_parameters as platform_system_parameters;
pub use crate::settings_model::SettingsPage;
pub use crate::settings_render::{
    draw_settings_chrome, draw_settings_content, draw_settings_nav_item, draw_settings_scrollbar,
    draw_settings_viewport_mask,
};
pub use crate::settings_ui_host::{
    create_settings_button, create_settings_component, create_settings_dropdown_button,
    create_settings_edit, create_settings_fonts, create_settings_label, create_settings_label_auto,
    create_settings_listbox, create_settings_password_edit, create_settings_small_button,
    create_settings_toggle_plain, draw_settings_button_component, draw_settings_list_item,
    draw_settings_toggle_component,
    draw_text_wide_centered, get_ctrl_text_wide, set_settings_font, settings_child_visible,
    settings_dropdown_index_for_max_items, settings_dropdown_index_for_pos_mode,
    settings_dropdown_label_for_max_items, settings_dropdown_label_for_pos_mode,
    settings_dropdown_max_items_from_label, settings_dropdown_max_items_from_label_opt,
    settings_dropdown_max_items_labels, settings_dropdown_pos_mode_from_label,
    settings_viewport_mask_rect, settings_viewport_rect, SettingsCtrlReg, SettingsUiRegistry,
};
pub(crate) use crate::settings_ui_host::{
    set_settings_viewport_child_visible, settings_action_for_control, settings_command_for_control,
    settings_dropdown_popup_bounds, settings_host_control_at_point, settings_host_exists,
    settings_host_request_repaint, settings_host_screen_bounds, settings_host_set_bounds,
    settings_host_set_enabled, settings_host_set_text, settings_host_set_visible,
    settings_host_set_visible_enabled, settings_host_text, settings_page_to_sync_after_toggle,
    settings_viewport_child_control_bounds, settings_window_bounds, settings_window_client_bounds,
    settings_window_client_to_screen, settings_window_host_event_from_message,
    settings_window_layout_dpi, settings_window_request_area_repaint,
    settings_window_track_pointer_leave, sync_settings_viewport_child_bounds,
};
use crate::win_ui_render::{
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{DEFAULT_GUI_FONT, LOGPIXELSY},
};

static SCALED_FONT_CACHE: OnceLock<Mutex<HashMap<(String, i32, i32, i32), isize>>> =
    OnceLock::new();
pub(crate) fn resolve_ui_font_family(family: &str) -> &str {
    match family {
        "" => system_ui_text_font_family(),
        "Segoe UI Variable Text" => system_ui_text_font_family(),
        "Segoe UI Variable Display" => system_ui_text_font_family(),
        "Segoe Fluent Icons" => "Segoe MDL2 Assets",
        other => other,
    }
}

const CLEARTYPE_QUALITY: u32 = 5;
const ANTIALIASED_QUALITY: u32 = 4;

/// Icon-font glyphs are thin outlines; ClearType gives them coloured fringes,
/// so they use grayscale anti-aliasing while text keeps ClearType.
fn font_quality_for(font_name: &str) -> u32 {
    if font_name == "Segoe MDL2 Assets" {
        ANTIALIASED_QUALITY
    } else {
        CLEARTYPE_QUALITY
    }
}

thread_local! {
    static PAINT_DPI_OVERRIDE: std::cell::Cell<u32> = std::cell::Cell::new(0);
}

pub(crate) fn set_paint_dpi_override(dpi: u32) {
    PAINT_DPI_OVERRIDE.with(|cell| cell.set(dpi));
}

pub(crate) fn clear_paint_dpi_override() {
    PAINT_DPI_OVERRIDE.with(|cell| cell.set(0));
}

fn paint_dpi_override() -> u32 {
    PAINT_DPI_OVERRIDE.with(|cell| cell.get())
}

/// Keeps nested native painting tied to its window's layout DPI.
pub(crate) struct PaintDpiGuard {
    previous: u32,
    _thread_bound: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl PaintDpiGuard {
    pub(crate) fn new(dpi: u32) -> Self {
        let previous = PAINT_DPI_OVERRIDE.with(|cell| cell.replace(dpi.max(96)));
        Self { previous, _thread_bound: std::marker::PhantomData }
    }
}

impl Drop for PaintDpiGuard {
    fn drop(&mut self) { set_paint_dpi_override(self.previous); }
}

fn font_dpi(device_dpi: u32, window_dpi: u32) -> u32 {
    if window_dpi > 0 { window_dpi.max(96) } else { device_dpi.max(96) }
}

pub(crate) unsafe fn create_scaled_font_for_hdc(
    hdc: *mut c_void,
    family: &str,
    size: i32,
    weight: i32,
) -> *mut c_void {
    let font_name = resolve_ui_font_family(family);
    let hdc_dpi = platform_gdi::get_device_caps(hdc as _, LOGPIXELSY as i32).max(96) as u32;
    let override_dpi = paint_dpi_override();
    let dpi = font_dpi(hdc_dpi, override_dpi) as i32;
    let scaled_size = ((size.max(1) * dpi) + 48) / 96;
    let key = (font_name.to_string(), dpi, scaled_size, weight);
    let cache = SCALED_FONT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut fonts) = cache.lock() {
        if let Some(font) = fonts.get(&key) {
            return *font as _;
        }
        let font = platform_gdi::create_font_w(
            -scaled_size,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            font_quality_for(font_name),
            0,
            to_wide(font_name).as_ptr(),
        ) as isize;
        if font != 0 {
            fonts.insert(key, font);
        }
        font as _
    } else {
        platform_gdi::create_font_w(
            -scaled_size,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            font_quality_for(font_name),
            0,
            to_wide(font_name).as_ptr(),
        ) as _
    }
}

pub(crate) unsafe fn create_font_px(family: &str, pixel_size: i32, weight: i32) -> *mut c_void {
    platform_gdi::create_font_w(
        -pixel_size.max(1),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        font_quality_for(resolve_ui_font_family(family)),
        0,
        to_wide(resolve_ui_font_family(family)).as_ptr(),
    ) as _
}

pub(crate) unsafe fn draw_translated_text_line(
    hdc: *mut c_void,
    text: &str,
    rc: &mut RECT,
    color: u32,
    size: i32,
    weight: i32,
    center: bool,
    family: &str,
    transparent_mode: i32,
    flags_extra: u32,
) {
    let translated = translate(text);
    if flags_extra == 0 && ui_renderer::draw_text(
        hdc, translated.as_ref(), *rc, color, TextSize::Logical(size), weight,
        center, resolve_ui_font_family(family), false,
    ) { return; }
    platform_gdi::set_bk_mode(hdc as _, transparent_mode);
    platform_gdi::set_text_color(hdc as _, color);
    let font = create_scaled_font_for_hdc(hdc, family, size, weight);
    let font = if font.is_null() {
        platform_gdi::get_stock_object(DEFAULT_GUI_FONT) as *mut c_void
    } else {
        font
    };
    let old = platform_gdi::select_object(hdc as _, font as _);
    let flags = (if center { DT_CENTER } else { DT_LEFT })
        | DT_VCENTER
        | DT_SINGLELINE
        | DT_END_ELLIPSIS
        | DT_NOPREFIX
        | flags_extra;
    platform_gdi::draw_text(
        hdc as _,
        to_wide(translated.as_ref()).as_ptr(),
        -1,
        rc,
        flags,
    );
    platform_gdi::select_object(hdc as _, old);
}

pub(crate) unsafe fn draw_translated_text_line_px(
    hdc: *mut c_void,
    text: &str,
    rc: &mut RECT,
    color: u32,
    pixel_size: i32,
    weight: i32,
    center: bool,
    family: &str,
    transparent_mode: i32,
    flags_extra: u32,
) {
    let translated = translate(text);
    if flags_extra == 0 && ui_renderer::draw_text(
        hdc, translated.as_ref(), *rc, color, TextSize::Pixels(pixel_size), weight,
        center, resolve_ui_font_family(family), false,
    ) { return; }
    platform_gdi::set_bk_mode(hdc as _, transparent_mode);
    platform_gdi::set_text_color(hdc as _, color);
    let created_font = create_font_px(family, pixel_size, weight);
    let font = if created_font.is_null() {
        platform_gdi::get_stock_object(DEFAULT_GUI_FONT) as *mut c_void
    } else {
        created_font
    };
    let old = platform_gdi::select_object(hdc as _, font as _);
    let flags = (if center { DT_CENTER } else { DT_LEFT })
        | DT_VCENTER
        | DT_SINGLELINE
        | DT_END_ELLIPSIS
        | DT_NOPREFIX
        | flags_extra;
    platform_gdi::draw_text(
        hdc as _,
        to_wide(translated.as_ref()).as_ptr(),
        -1,
        rc,
        flags,
    );
    platform_gdi::select_object(hdc as _, old);
    if !created_font.is_null() {
        platform_gdi::delete_object(created_font as _);
    }
}

pub(crate) unsafe fn draw_translated_text_block(
    hdc: *mut c_void,
    text: &str,
    rc: &mut RECT,
    color: u32,
    size: i32,
    weight: i32,
    family: &str,
    transparent_mode: i32,
    flags_extra: u32,
) {
    let translated = translate(text);
    if flags_extra == 0 && ui_renderer::draw_text(
        hdc, translated.as_ref(), *rc, color, TextSize::Logical(size), weight,
        false, resolve_ui_font_family(family), true,
    ) { return; }
    platform_gdi::set_bk_mode(hdc as _, transparent_mode);
    platform_gdi::set_text_color(hdc as _, color);
    let font = create_scaled_font_for_hdc(hdc, family, size, weight);
    let font = if font.is_null() {
        platform_gdi::get_stock_object(DEFAULT_GUI_FONT) as *mut c_void
    } else {
        font
    };
    let old = platform_gdi::select_object(hdc as _, font as _);
    let flags = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | flags_extra;
    platform_gdi::draw_text(
        hdc as _,
        to_wide(translated.as_ref()).as_ptr(),
        -1,
        rc,
        flags,
    );
    platform_gdi::select_object(hdc as _, old);
}

pub(crate) fn system_ui_text_font_family() -> &'static str {
    platform_system_parameters::system_ui_text_font_family()
}

pub(crate) fn get_x_lparam(lp: isize) -> i32 {
    (lp as i16) as i32
}

pub(crate) fn get_y_lparam(lp: isize) -> i32 {
    ((lp >> 16) as i16) as i32
}

#[cfg(test)]
mod dpi_tests {
    use super::*;
    #[test]
    fn window_font_dpi_overrides_device_dpi_in_both_directions() {
        assert_eq!(font_dpi(192,96),96);
        assert_eq!(font_dpi(96,192),192);
        assert_eq!(font_dpi(144,0),144);
    }
    #[test]
    fn nested_paint_scopes_restore_dpi_and_reuse_fonts_at_exact_pixel_heights() {
        use windows_sys::Win32::Graphics::Gdi::{GetObjectW,LOGFONTW};
        unsafe {
            let dc=platform_gdi::create_compatible_dc(std::ptr::null_mut());
            assert!(!dc.is_null());
            let initial=paint_dpi_override();
            let mut fonts=Vec::new();
            {
                let _outer=PaintDpiGuard::new(192);
                for dpi in [96,120,144,192,96] {
                    let _inner=PaintDpiGuard::new(dpi);
                    let font=create_scaled_font_for_hdc(dc,"Segoe UI",13,400);
                    assert!(!font.is_null());
                    let mut description:LOGFONTW=std::mem::zeroed();
                    assert_ne!(GetObjectW(font,std::mem::size_of::<LOGFONTW>() as i32,
                        &mut description as *mut _ as *mut _),0);
                    assert_eq!(description.lfHeight,-((13*dpi as i32+48)/96));
                    fonts.push(font);
                }
                assert_eq!(paint_dpi_override(),192);
            }
            assert_eq!(paint_dpi_override(),initial);
            assert_eq!(fonts[0],fonts[4]);
            platform_gdi::delete_dc(dc);
        }
    }
}
