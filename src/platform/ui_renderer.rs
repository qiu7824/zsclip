//! Bridge the product's Win32 paint callbacks to the ZSUI DirectWrite renderer.
//! Each reusable back buffer owns its renderer. Nested native paint callbacks
//! restore the previous binding, and never draw into another window's DC.
use std::{cell::RefCell, rc::Rc};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::HDC};
use zsui::{
    windows_gdi_renderer::{color_from_colorref, rect_from_win},
    Dpi, HorizontalAlign, Renderer, TextRole, TextRun, TextStyle, TextWeight, TextWrap,
    VerticalAlign, WindowsGdiRenderer,
};

type SharedRenderer = Rc<RefCell<WindowsGdiRenderer>>;

#[derive(Clone)]
pub(crate) struct PaintContext {
    renderer: SharedRenderer,
    dpi: u32,
}

thread_local! {
    static ACTIVE: RefCell<Option<PaintContext>> = const { RefCell::new(None) };
}

pub(crate) struct PaintScope(Option<PaintContext>);

impl Drop for PaintScope {
    fn drop(&mut self) {
        ACTIVE.set(self.0.take());
    }
}

impl PaintContext {
    pub(crate) fn new(dc: HDC, dpi: u32) -> Self {
        let renderer = WindowsGdiRenderer::with_dpi(dc, Dpi::new(dpi as f32));
        Self {
            renderer: Rc::new(RefCell::new(renderer)),
            dpi,
        }
    }

    pub(crate) fn bind(&self) -> PaintScope {
        PaintScope(ACTIVE.replace(Some(self.clone())))
    }

    pub(crate) fn dpi(&self) -> u32 {
        self.dpi
    }
}

fn with_renderer(dc: HDC, draw: impl FnOnce(&mut WindowsGdiRenderer, u32)) -> bool {
    let context = ACTIVE.with(|active| active.borrow().clone());
    let Some(context) = context else { return false };
    let Ok(mut renderer) = context.renderer.try_borrow_mut() else {
        return false;
    };
    if renderer.hdc() != dc || dc.is_null() {
        return false;
    }
    draw(&mut renderer, context.dpi);
    true
}

pub(crate) fn fill(dc: HDC, bounds: RECT, color: u32) -> bool {
    with_renderer(dc, |renderer, _| {
        renderer.fill_rect(rect_from_win(bounds), color_from_colorref(color));
    })
}

pub(crate) enum TextSize {
    Logical(i32),
    Pixels(i32),
}

pub(crate) fn draw_text(
    dc: HDC,
    text: &str,
    bounds: RECT,
    color: u32,
    size: TextSize,
    weight: i32,
    center: bool,
    family: &str,
    wrap: bool,
) -> bool {
    with_renderer(dc, |renderer, dpi| {
        let size = match size {
            TextSize::Logical(n) => n.max(1) as f32,
            TextSize::Pixels(n) => n.max(1) as f32 * 96.0 / dpi as f32,
        };
        let mut style = TextStyle::line(family, size, color_from_colorref(color));
        if matches!(family, "Segoe MDL2 Assets" | "Segoe Fluent Icons") {
            style.semantic_role = Some(TextRole::Icon);
        }
        style.weight = match weight {
            700.. => TextWeight::Bold,
            600.. => TextWeight::Semibold,
            500.. => TextWeight::Medium,
            _ => TextWeight::Regular,
        };
        if center {
            style.horizontal_align = HorizontalAlign::Center;
        }
        if wrap {
            style.wrap = TextWrap::Word;
            style.vertical_align = VerticalAlign::Start;
            style.ellipsis = false;
        }
        renderer.draw_text(
            &TextRun {
                text: text.into(),
                bounds: rect_from_win(bounds),
            },
            &style,
        );
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::gdi;

    #[test]
    fn nested_scopes_restore_the_dc_and_release_cached_resources() {
        let dc = gdi::create_compatible_dc(std::ptr::null_mut());
        assert!(!dc.is_null());
        let (bitmap, _) = gdi::create_top_down_32bpp_dib(dc, 128, 64);
        let old = gdi::select_object(dc, bitmap as _);
        let rect = RECT {
            left: 0,
            top: 0,
            right: 128,
            bottom: 64,
        };
        let context = PaintContext::new(dc, 120);
        let weak = Rc::downgrade(&context.renderer);
        {
            let _scope = context.bind();
            assert!(fill(dc, rect, 0xffffff));
            {
                let _nested = PaintContext::new(std::ptr::null_mut(), 96).bind();
                assert!(!fill(dc, rect, 0));
            }
            assert!(draw_text(
                dc,
                "剪贴板 ABC",
                rect,
                0,
                TextSize::Logical(14),
                400,
                false,
                "Microsoft YaHei UI",
                false
            ));
            let pixels = gdi::snapshot_dc_rgba(dc, 128, 64).unwrap();
            assert!(pixels.chunks_exact(4).any(|p| p[0] < 128));
        }
        assert!(!fill(dc, rect, 0));
        drop(context);
        assert!(weak.upgrade().is_none());
        gdi::select_object(dc, old);
        gdi::delete_object(bitmap as _);
        gdi::delete_dc(dc);
    }
}
