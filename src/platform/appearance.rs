use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};

use windows_sys::Win32::{
    Foundation::{FreeLibrary, HWND, RECT},
    System::LibraryLoader::{GetProcAddress, LoadLibraryW},
};

const COLOR_MODE_SYSTEM: u8 = 0;
const COLOR_MODE_LIGHT: u8 = 1;
const COLOR_MODE_DARK: u8 = 2;

static COLOR_MODE: AtomicU8 = AtomicU8::new(COLOR_MODE_SYSTEM);

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: HWND,
        dwattribute: u32,
        pvattribute: *const c_void,
        cbattribute: u32,
    ) -> i32;
    fn DwmGetWindowAttribute(
        hwnd: HWND,
        dwattribute: u32,
        pvattribute: *mut c_void,
        cbattribute: u32,
    ) -> i32;
    fn DwmGetColorizationColor(pcr_colorization: *mut u32, pf_opaque_blend: *mut i32) -> i32;
}

#[link(name = "uxtheme")]
unsafe extern "system" {
    fn SetWindowTheme(hwnd: HWND, pszsubappid: *const u16, pszsubidlist: *const u16) -> i32;
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn system_ui_text_font_family() -> &'static str {
    crate::platform::system_parameters::system_ui_text_font_family()
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub(crate) fn system_accent() -> u32 {
    unsafe {
        let mut color = 0u32;
        let mut opaque = 0i32;
        if DwmGetColorizationColor(&mut color, &mut opaque) == 0 {
            let r = ((color >> 16) & 0xFF) as u8;
            let g = ((color >> 8) & 0xFF) as u8;
            let b = (color & 0xFF) as u8;
            return rgb(r, g, b);
        }
    }
    rgb(0, 120, 212)
}

pub(crate) fn system_is_dark_mode() -> bool {
    match zsui::windows_system_theme_mode() {
        zsui::ZsuiThemeMode::HighContrast => {
            let color = unsafe { windows_sys::Win32::Graphics::Gdi::GetSysColor(windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW) };
            let luminance = 299 * (color & 255) + 587 * ((color >> 8) & 255) + 114 * ((color >> 16) & 255);
            luminance < 128_000
        }
        zsui::ZsuiThemeMode::Dark => true,
        _ => false,
    }
}

pub(crate) fn set_dark_mode_enabled(enabled: bool) {
    COLOR_MODE.store(
        if enabled {
            COLOR_MODE_DARK
        } else {
            COLOR_MODE_LIGHT
        },
        Ordering::Relaxed,
    );
}

pub(crate) fn is_dark_mode() -> bool {
    match COLOR_MODE.load(Ordering::Relaxed) {
        COLOR_MODE_LIGHT => false,
        COLOR_MODE_DARK => true,
        _ => system_is_dark_mode(),
    }
}

pub(crate) fn set_window_theme(hwnd: HWND, theme: &str) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let theme = wide_null(theme);
    unsafe { SetWindowTheme(hwnd, theme.as_ptr(), core::ptr::null()) != 0 }
}

pub(crate) fn set_dwm_u32_attribute(hwnd: HWND, attribute: u32, value: u32) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            &value as *const u32 as *const c_void,
            core::mem::size_of::<u32>() as u32,
        ) == 0
    }
}

pub(crate) fn set_dark_frame(hwnd: HWND, enabled: bool) {
    let value = u32::from(enabled);
    let _ = set_dwm_u32_attribute(hwnd, 20, value);
    let _ = set_dwm_u32_attribute(hwnd, 19, value);
}

pub(crate) fn set_rounded_corners(hwnd: HWND) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;
    let _ = set_dwm_u32_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
}

pub(crate) unsafe fn init_dark_mode_for_process() {
    let lib = LoadLibraryW(wide_null("uxtheme.dll").as_ptr());
    if lib.is_null() {
        return;
    }

    type FnSetMode = unsafe extern "system" fn(i32) -> i32;
    if let Some(f) =
        core::mem::transmute::<_, Option<FnSetMode>>(GetProcAddress(lib, 135usize as _))
    {
        f(if is_dark_mode() { 2 } else { 0 });
    }

    flush_menu_themes_raw(lib);
    FreeLibrary(lib);
}

pub(crate) unsafe fn apply_dark_mode_to_window(hwnd: HWND) {
    set_dark_frame(hwnd, is_dark_mode());

    let lib = LoadLibraryW(wide_null("uxtheme.dll").as_ptr());
    if lib.is_null() {
        return;
    }

    type FnAllow = unsafe extern "system" fn(HWND, i32) -> i32;
    if let Some(f) = core::mem::transmute::<_, Option<FnAllow>>(GetProcAddress(lib, 133usize as _))
    {
        f(hwnd, if is_dark_mode() { 1 } else { 0 });
    }

    FreeLibrary(lib);
}

unsafe fn flush_menu_themes_raw(lib: *mut core::ffi::c_void) {
    type FnFlush = unsafe extern "system" fn();
    if let Some(f) = core::mem::transmute::<_, Option<FnFlush>>(GetProcAddress(lib, 136usize as _))
    {
        f();
    }
}

pub(crate) unsafe fn apply_theme_to_menu(menu: *mut core::ffi::c_void) {
    if menu.is_null() {
        return;
    }

    let lib = LoadLibraryW(wide_null("uxtheme.dll").as_ptr());
    if lib.is_null() {
        return;
    }

    flush_menu_themes_raw(lib);
    FreeLibrary(lib);
}

pub(crate) fn extended_frame_bounds(hwnd: HWND) -> Option<RECT> {
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
    if hwnd.is_null() {
        return None;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut c_void,
            core::mem::size_of::<RECT>() as u32,
        ) == 0
    };
    if ok && rect.right > rect.left && rect.bottom > rect.top {
        Some(rect)
    } else {
        None
    }
}
