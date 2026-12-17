use super::prelude::*;

pub(super) unsafe fn draw_clipboard_row_card(
    hdc: HDC, row: RECT, selected: bool, hovered: bool,
    border: bool, shadow: bool, dpi: u32, theme: Theme,
) {
    let px = |value: i32| (value * dpi.max(96) as i32 + 48) / 96;
    let body = RECT { left: row.left + px(3), top: row.top + px(3),
        right: row.right - px(4), bottom: row.bottom - px(5) };
    if body.right <= body.left || body.bottom <= body.top { return; }
    if shadow {
        let dark = platform_appearance::is_dark_mode();
        let outer = RECT { left: body.left - px(1), top: body.top + px(1),
            right: body.right + px(1), bottom: body.bottom + px(3) };
        draw_round_fill(hdc as _, &outer,
            if dark { rgb(32, 32, 32) } else { rgb(237, 238, 240) }, px(8));
        let inner = RECT { left: body.left, top: body.top + px(1),
            right: body.right, bottom: body.bottom + px(2) };
        draw_round_fill(hdc as _, &inner,
            if dark { rgb(24, 24, 24) } else { rgb(217, 220, 224) }, px(7));
    }
    let fill = if selected { theme.item_selected } else if hovered { theme.item_hover } else { theme.surface };
    let stroke = if selected { theme.accent } else if border { theme.control_stroke } else { fill };
    draw_round_rect(hdc as _, &body, fill, stroke, px(7));
}

fn main_paint_fill_color(fill: MainPaintFill, th: Theme) -> u32 {
    match fill {
        MainPaintFill::Theme(role) => main_theme_role_color(role, th),
        MainPaintFill::ScrollbarThumb { alpha } => {
            // Fade towards the list surface; a fixed grey ramp darkened the
            // thumb on light themes right before it disappeared.
            let full: u32 = if th.bg == rgb(32, 32, 32) { 200 } else { 160 };
            let a = alpha as u32;
            let channel = |shift: u32| {
                let base = (th.surface >> shift) & 0xFF;
                (full * a + base * (255 - a) + 127) / 255
            };
            rgb(channel(0) as u8, channel(8) as u8, channel(16) as u8)
        }
    }
}

pub(super) unsafe fn draw_main_paint_command(hdc: HDC, command: MainPaintCommand, th: Theme) {
    match command {
        MainPaintCommand::FillRect { rect, fill } => {
            let rect: RECT = rect.into();
            let color = main_paint_fill_color(fill, th);
            if crate::platform::ui_renderer::fill(hdc, rect, color) { return; }
            let br = platform_gdi::create_solid_brush(color);
            platform_gdi::fill_rect(hdc, &rect, br);
            platform_gdi::delete_object(br as _);
        }
        MainPaintCommand::RoundRect {
            rect,
            fill,
            stroke,
            radius,
        } => {
            let rect: RECT = rect.into();
            let border = stroke
                .map(|role| main_theme_role_color(role, th))
                .unwrap_or(0);
            draw_round_rect(
                hdc as _,
                &rect,
                main_paint_fill_color(fill, th),
                border,
                radius,
            );
        }
        MainPaintCommand::RoundFill { rect, fill, radius } => {
            let rect: RECT = rect.into();
            draw_round_fill(hdc as _, &rect, main_paint_fill_color(fill, th), radius);
        }
    }
}

fn main_text_command_text(role: MainTextRole) -> &'static str {
    match role {
        MainTextRole::SegmentRecords => "复制记录",
        MainTextRole::SegmentPhrases => "常用短语",
        MainTextRole::EmptyLoading => tr("正在加载...", "Loading..."),
        MainTextRole::EmptyError => tr("加载失败，请按 Enter 重试", "Loading failed. Press Enter to retry."),
        MainTextRole::EmptySearch => tr("没有匹配的记录", "No matching records"),
        MainTextRole::EmptyGroup => tr("当前分组暂无记录", "No records in this group"),
        MainTextRole::EmptyRecords => tr("暂无剪贴板记录", "No clipboard records yet"),
        MainTextRole::EmptyPhrases => tr("暂无短语", "No phrases yet"),
        MainTextRole::LoadingFooter => "继续加载中...",
        MainTextRole::ScrollToTopArrow => "↑",
    }
}

pub(super) fn main_text_command_font(font: MainFontRole) -> &'static str {
    match font {
        MainFontRole::UiText => ui_text_font_family(),
        MainFontRole::Display => ui_display_font_family(),
    }
}

pub(super) fn main_text_command_centered(horizontal_align: HorizontalAlign) -> bool {
    matches!(horizontal_align, HorizontalAlign::Center)
}

unsafe fn draw_main_text_command(hdc: HDC, command: MainTextCommand, th: Theme) {
    let rect: RECT = command.rect.into();
    if command.wrap == TextWrap::Word {
        draw_text_block_ex(
            hdc as _,
            main_text_command_text(command.role),
            &rect,
            main_theme_role_color(command.color, th),
            command.size,
            command.bold,
            main_text_command_font(command.font),
        );
    } else {
        draw_text_ex(
            hdc as _,
            main_text_command_text(command.role),
            &rect,
            main_theme_role_color(command.color, th),
            command.size,
            command.bold,
            main_text_command_centered(command.horizontal_align),
            main_text_command_font(command.font),
        );
    }
}

unsafe fn draw_main_text_commands(
    hdc: HDC,
    commands: &[MainTextCommand],
    layer: MainTextLayer,
    th: Theme,
) {
    for command in commands.iter().filter(|command| command.layer == layer) {
        draw_main_text_command(hdc, *command, th);
    }
}

unsafe fn draw_main_row_text_command(hdc: HDC, command: MainRowTextCommand, text: &str, th: Theme) {
    let rect: RECT = command.rect.into();
    if command.wrap == TextWrap::Word {
        draw_text_block_ex(
            hdc as _,
            text,
            &rect,
            main_theme_role_color(command.color, th),
            command.size,
            command.bold,
            main_text_command_font(command.font),
        );
    } else {
        draw_text_ex(
            hdc as _,
            text,
            &rect,
            main_theme_role_color(command.color, th),
            command.size,
            command.bold,
            main_text_command_centered(command.horizontal_align),
            main_text_command_font(command.font),
        );
    }
}

fn main_icon_asset_kind(kind: MainIconKind) -> IconAssetKind {
    IconAssetKind::from_zsui(kind.zsui_icon())
        .expect("main window icon must have a Windows icon asset")
}

fn main_row_icon_kind_for_clip_presentation(
    kind_icon: crate::app_core::NativeHostClipKindIcon,
) -> MainIconKind {
    match kind_icon {
        crate::app_core::NativeHostClipKindIcon::Text => MainIconKind::Text,
        crate::app_core::NativeHostClipKindIcon::Image => MainIconKind::Image,
        crate::app_core::NativeHostClipKindIcon::Phrase => MainIconKind::Text,
        crate::app_core::NativeHostClipKindIcon::Files => MainIconKind::File,
        crate::app_core::NativeHostClipKindIcon::Folder => MainIconKind::Folder,
    }
}

pub(super) fn windows_native_clip_row_component_specs_for_items(
    items: &[ClipItem],
) -> Vec<crate::app_core::NativeClipRowSpec> {
    let projections = items
        .iter()
        .map(|item| {
            crate::app_core::NativeHostClipListItemProjection::with_metadata(
                item.id,
                item.source_app.clone(),
                item.preview.clone(),
                item.kind,
                item.pinned,
            )
        })
        .collect::<Vec<_>>();
    crate::app_core::native_host_clip_row_specs(
        &projections,
        projections
            .len()
            .min(crate::app_core::NATIVE_HOST_CLIP_ROW_CAPACITY),
    )
}

pub(super) unsafe fn draw_main_icon_command(hdc: HDC, command: MainIconCommand, theme: Theme, app_icon: isize) {
    let rect: RECT = command.rect.into();
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let icon = if matches!(command.kind, MainIconKind::App) && app_icon != 0 {
        app_icon
    } else {
        icon_handle_for(main_icon_asset_kind(command.kind), width.max(height))
    };
    if icon != 0 {
        let (tint_for_dark_mode, soften) = match command.color_mode {
            MainIconColorMode::ThemeAware => (theme.bg == rgb(32, 32, 32), 0),
            MainIconColorMode::Original => (false, 0),
        };
        draw_icon_tinted_soft(
            hdc as _,
            rect.left,
            rect.top,
            icon,
            width,
            height,
            tint_for_dark_mode,
            soften,
        );
    }
}

fn search_progress_rect(layout: &MainUiLayout) -> RECT {
    let bounds = layout.search_host_plan(true).input_rect;
    RECT {
        left: bounds.left,
        top: bounds.bottom + 1,
        right: bounds.right,
        bottom: bounds.bottom + 3,
    }
}

pub(super) unsafe fn paint_main_window(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    let th = state.theme;

    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = platform_gdi::begin_paint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }
    if !platform_window::is_visible(hwnd) || platform_window::is_minimized(hwnd) {
        platform_gdi::end_paint(hwnd,&ps);return;
    }
    if state.edge_hidden&&state.edge_anim_until.is_none()&&!state.window_interactive_move {
        state.phrase_bar = None;
        state.paint_buffer.clear();
        state.row_layout_cache.get_mut().clear();
        let brush=platform_gdi::create_solid_brush(th.bg);platform_gdi::fill_rect(hdc,&ps.rcPaint,brush);
        platform_gdi::delete_object(brush as _);platform_gdi::end_paint(hwnd,&ps);return;
    }
    state.maybe_request_more_for_active_tab();

    let Some(client_bounds) = main_window_client_bounds(hwnd) else {
        platform_gdi::end_paint(hwnd, &ps);
        return;
    };
    let rc_client: RECT = client_bounds.into();
    let w = rc_client.right - rc_client.left;
    let h = rc_client.bottom - rc_client.top;

    let Some(memdc) = state.paint_buffer.ensure(hdc, w, h) else {
        platform_gdi::end_paint(hwnd, &ps);
        return;
    };
    let _renderer = state.paint_buffer.bind_renderer(state.ui_dpi.max(96));
    let frame_dc = platform_gdi::save_dc(memdc);
    let dirty = if ps.rcPaint.right > ps.rcPaint.left && ps.rcPaint.bottom > ps.rcPaint.top && frame_dc != 0 {
        ps.rcPaint
    } else {
        rc_client
    };
    if frame_dc != 0 {
        platform_gdi::intersect_clip_rect(memdc, dirty.left, dirty.top, dirty.right, dirty.bottom);
    }

    let layout = state.layout();
    let pending = state.search_results_pending();
    let failed = state.active_load_state().error.is_some();
    let visible_len = if failed { 0 } else { state.visible_count().min(state.active_items().len()) };
    let range = layout.visible_range(state.scroll_y, visible_len);
    let row_icon_kinds = state.active_items()[range.start..range.end].iter()
        .map(|item| main_row_icon_kind_for_clip_presentation(
            crate::app_core::native_host_clip_kind_icon_for_item(item, is_directory_item(item)),
        ))
        .collect();
    let render_plan = layout.render_plan(MainRenderInput {
        client_rect: client_bounds,
        visible_len,
        scroll_y: state.scroll_y,
        empty_state: main_empty_state_kind(state),
        hover_idx: if pending { -1 } else { state.hover_idx },
        sel_idx: if pending { -1 } else { state.sel_idx },
        selected_rows: if pending {
            Vec::new()
        } else {
            state.selected_rows.range(range.start as i32..range.end as i32).copied().collect()
        },
        row_icon_start: range.start,
        row_icon_kinds,
        tab_index: state.tab_index as i32,
        hover_tab: state.hover_tab,
        hover_title_button: state.hover_btn,
        down_title_button: state.down_btn,
        search_on: state.search_on,
        active_loading: state.active_load_state().loading && !pending && !state.search_on,
        scroll_fade_alpha: state.scroll_fade_alpha,
        hover_scroll: state.hover_scroll,
        scroll_to_top_visible: !failed && scroll_to_top_visible(state),
        hover_scroll_to_top: state.hover_to_top,
        down_scroll_to_top: state.down_to_top,
        title_buttons: main_title_button_visibility(&state.settings),
    });
    for command in &render_plan.chrome_commands {
        draw_main_paint_command(memdc, *command, th);
    }
    if state.search_on && pending && !failed {
        draw_round_fill(memdc as _, &search_progress_rect(&layout), th.accent, 1);
    }
    if dirty.top < layout.list_y {
        for command in &render_plan.icon_commands {
            if !state.settings.app_icon_visible && matches!(command.kind, MainIconKind::App) {
                continue;
            }
            draw_main_icon_command(memdc, *command, th, state.icons.app);
        }

        if window_pin_visible(state) {
            let pin_rect = window_pin_rect(state);
            let pin_pressed = state.down_btn == "window_pin";
            if state.window_pinned || pin_pressed || state.hover_btn == "window_pin" {
                // Same inset and radius as the other title buttons' hover state.
                let fill_rect = RECT {
                    left: pin_rect.left + 2,
                    top: pin_rect.top + 2,
                    right: pin_rect.right - 2,
                    bottom: pin_rect.bottom - 2,
                };
                draw_round_fill(
                    memdc as _,
                    &fill_rect,
                    if pin_pressed {
                        th.button_pressed
                    } else if state.window_pinned {
                        th.nav_sel_fill
                    } else {
                        th.button_hover
                    },
                    6,
                );
            }
            draw_text_ex(
                memdc as _,
                "\u{E718}",
                &pin_rect,
                if state.window_pinned {
                    th.accent
                } else {
                    th.text_muted
                },
                16,
                false,
                true,
                "Segoe MDL2 Assets",
            );
        }

        super::main_customization::draw_category_bar(memdc,state,th);
        super::phrase_tools::draw(memdc, state, th);
    }

    let saved_clip = platform_gdi::save_dc(memdc);
    let list_clip_rc: RECT = render_plan.list_clip_rect.into();
    platform_gdi::intersect_clip_rect(
        memdc,
        list_clip_rc.left,
        list_clip_rc.top,
        list_clip_rc.right,
        list_clip_rc.bottom,
    );
    if visible_len == 0 {
        if state.active_manual_tab_id().is_some() && !pending && state.search_text.trim().is_empty() {
            if let Some(rect) = render_plan.empty_state_rect {
                draw_text_ex(memdc, tr("标签暂无内容；右键记录可添加到标签", "Empty tag; right-click a record to add it"),
                    &rect.into(), th.text_muted, layout.row_text_size(), false, true, ui_text_font_family());
            }
        } else {
            draw_main_text_commands(
                memdc,
                &render_plan.text_commands,
                MainTextLayer::Content,
                th,
            );
        }
    } else {
        if !state.settings.card_view_enabled {
            for command in &render_plan.row_background_commands {
                draw_main_paint_command(memdc, *command, th);
            }
        }
        for row_plan in &render_plan.visible_rows {
            if row_plan.rect.bottom <= dirty.top || row_plan.rect.top >= dirty.bottom { continue; }
            if state.settings.card_view_enabled {
                draw_clipboard_row_card(memdc, row_plan.rect.into(), row_plan.selected, row_plan.hovered,
                    state.settings.card_border_enabled, state.settings.card_shadow_enabled,
                    state.ui_dpi, th);
            }
            let i = row_plan.index;
            let item = &state.active_items()[i as usize];
            if let Some(command) = row_plan.item_icon_command {
                draw_main_icon_command(memdc, command, th, state.icons.app);
            }

            let mut row_content = layout.row_content_plan(
                row_plan,
                MainRowContentInput {
                    pinned: item.pinned,
                    show_delete: false,
                    delete_hovered: state.hover_delete_idx == i,
                    show_preview: row_supports_image_preview(item, &state.settings),
                },
            );

            let actions=if state.hover_idx==i&&!state.search_results_pending(){state.row_actions(item)}else{Vec::new()};
            if !actions.is_empty() {
                if let Some(rect)=layout.quick_action_rect(i,state.visible_count(),state.scroll_y,(actions.len()-1) as i32) {
                    row_content.text_command.rect.right=row_content.text_command.rect.right.min(rect.left-6);
                }
            }

            for command in &row_content.paint_commands {
                draw_main_paint_command(memdc, *command, th);
            }
            for command in &row_content.icon_commands {
                draw_main_icon_command(memdc, *command, th, state.icons.app);
            }

            if let Some(preview_rc) = row_content.preview_rect {
                let preview_rc: RECT = preview_rc.into();
                let bounds = super::data::PreviewBounds::new(
                    (preview_rc.right - preview_rc.left + 8).clamp(64, 768),
                    (preview_rc.bottom - preview_rc.top + 8).clamp(64, 768),
                );
                if let Some(frame) = ensure_item_thumbnail_bytes(state, i as usize, bounds)
                {
                    let image_bg = if state.sel_idx == i || state.selected_rows.contains(&i) {
                        th.item_selected
                    } else if state.hover_idx == i {
                        th.item_hover
                    } else {
                        th.surface
                    };
                    draw_preview_frame(memdc, &frame, &preview_rc, image_bg);
                } else {
                    let label = if state.image_thumb_failed.contains(&state.active_items()[i as usize].id) {
                        tr("图片不可用", "Image unavailable")
                    } else {
                        tr("加载中…", "Loading…")
                    };
                    draw_text_ex(
                        memdc as _,
                        label,
                        &preview_rc,
                        th.text_muted,
                        layout.row_text_size(),
                        false,
                        true,
                        ui_text_font_family(),
                    );
                }
            }
            let item = &state.active_items()[i as usize];
            let display_preview: String;
            let preview_str =
                if item.kind == ClipKind::Image {
                    display_preview =
                        format_created_at_local(&item.created_at, &item.preview);
                    &display_preview
                } else {
                    item.display_title_with_preference(state.settings.phrase_titles_enabled)
                };
            draw_main_row_text_command(memdc, row_content.text_command, preview_str, th);
            if state.hover_idx == i && !state.search_results_pending() {
                for (index,action) in actions.iter().enumerate() {
                    if let Some(rect)=layout.quick_action_rect(i,state.visible_count(),state.scroll_y,(actions.len()-1-index) as i32) {
                        let rect:RECT=rect.into();
                        let hovered=state.hover_quick_action==Some((item.id,*action));
                        draw_round_fill(memdc as _,&rect,if hovered{th.button_hover}else{th.surface2},4);
                        use crate::app_core::customization::QuickRowAction;
                        let glyph=match action{QuickRowAction::Delete=>"\u{E74D}",QuickRowAction::Pin=>"\u{E718}",QuickRowAction::Edit=>"\u{E70F}"};
                        let _font_dpi = crate::win_system_ui::PaintDpiGuard::new(state.ui_dpi);
                        draw_text_ex(memdc as _,glyph,&rect,if *action==QuickRowAction::Pin&&item.pinned{th.accent}else{th.text_muted},
                            16,false,true,"Segoe MDL2 Assets");
                    }
                }
            }

        }

        draw_main_text_commands(
            memdc,
            &render_plan.text_commands,
            MainTextLayer::Content,
            th,
        );
    }

    for command in &render_plan.overlay_commands {
        draw_main_paint_command(memdc, *command, th);
    }

    draw_main_text_commands(
        memdc,
        &render_plan.text_commands,
        MainTextLayer::Overlay,
        th,
    );
    if let Some(rect) = scroll_time_hint_rect(state) {
        if let Some(label) = scroll_time_hint_label(state) {
            draw_round_rect(memdc as _, &rect, th.surface2, th.stroke, 6);
            draw_text_ex(
                memdc as _,
                &label,
                &rect,
                th.text,
                11,
                false,
                true,
                ui_text_font_family(),
            );
        }
    }
    platform_gdi::restore_dc(memdc, saved_clip);

    platform_gdi::copy_bits(hdc, dirty.left, dirty.top, dirty.right - dirty.left,
        dirty.bottom - dirty.top, memdc, dirty.left, dirty.top);
    platform_gdi::restore_dc(memdc, frame_dc);
    platform_gdi::end_paint(hwnd, &ps);
}

unsafe fn draw_preview_frame(hdc: HDC, frame: &ImageThumbnail, dest: &RECT, bg: u32) {
    let Some(geometry) = zsui::zs_image_render_geometry(
        frame,
        zsui::windows_gdi_renderer::rect_from_win(*dest),
        zsui::ZsImageFit::Contain,
    ) else { return };
    let bounds = geometry.bounds;
    // Align the image with its timestamp while preserving the source aspect ratio.
    platform_gdi::stretch_top_down_32bpp(
        hdc, dest.left, bounds.y, bounds.width, bounds.height,
        geometry.source.width, geometry.source.height, &crate::ui::preview_pixels(frame, bg),
    );
}

#[cfg(test)]
mod visual_regression_tests {
    use super::*;

    #[test]
    fn search_progress_stays_below_edit_text_and_above_the_list() {
        for dpi in [96, 120, 144, 192] {
            for pinned in [false, true] {
                let layout = main_layout_for_dpi(dpi).with_pin_button(pinned);
                let search = layout.search_host_plan(true);
                let bar = search_progress_rect(&layout);
                assert!(bar.left < bar.right && bar.top < bar.bottom);
                assert!(bar.top >= search.input_rect.bottom);
                assert!(bar.bottom <= search.outer_rect.bottom && bar.bottom < layout.list_y);
            }
        }
    }

    #[test]
    fn image_rows_have_no_frame_and_heights_use_dropdown_rendering() {
        let layout = MainUiLayout::zsclip().with_image_rows([false, true].into_iter());
        let row = crate::app_core::main_window::MainRowRender {
            index: 1,
            rect: layout.row_rect(1, 2, 0).unwrap(),
            icon_rect: layout.row_icon_rect(1, 2, 0),
            item_icon_command: None,
            pin_rect: None,
            selected: false,
            hovered: false,
            background: None,
        };
        let content = layout.row_content_plan(
            &row,
            MainRowContentInput {
                pinned: false,
                show_delete: false,
                delete_hovered: false,
                show_preview: true,
            },
        );
        assert!(content.paint_commands.is_empty());
        for id in [
            IDC_SET_IMAGE_ROW_HEIGHT,
            IDC_SET_TEXT_ROW_HEIGHT,
            IDC_SET_FILE_ROW_HEIGHT,
        ] {
            assert_eq!(
                crate::settings_ui_host::settings_control_role_for_control(id),
                Some(crate::app_core::SettingsControlRole::Dropdown)
            );
        }
        let Some(path) = std::env::var_os("ZSCLIP_QA_IMAGE") else {
            return;
        };
        unsafe {
            let (width, height) = (320, 430);
            let dc = platform_gdi::create_compatible_dc(null_mut());
            let (bitmap, pixels) = platform_gdi::create_top_down_32bpp_dib(dc, width, height);
            assert!(!dc.is_null() && !bitmap.is_null() && !pixels.is_null());
            let old = platform_gdi::select_object(dc, bitmap);
            let theme = Theme::default();
            let brush = platform_gdi::create_solid_brush(theme.surface);
            platform_gdi::fill_rect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                brush,
            );
            platform_gdi::delete_object(brush as _);
            let title = RECT {
                left: 22,
                top: 18,
                right: 294,
                bottom: 48,
            };
            draw_text_ex(
                dc,
                "图片记录",
                &title,
                theme.text,
                16,
                false,
                false,
                ui_text_font_family(),
            );
            let icon = row.icon_rect.unwrap();
            draw_main_icon_command(
                dc,
                MainIconCommand {
                    kind: MainIconKind::Image,
                    rect: icon,
                    color_mode: MainIconColorMode::ThemeAware,
                },
                theme,
                0,
            );
            let rgba = [45u8, 145, 210, 255].repeat(160 * 90);
            let frame = ImageThumbnail::from_rgba8(zsui::ZsImageFrameId(1), 160, 90, rgba).unwrap();
            draw_preview_frame(
                dc,
                &frame,
                &content.preview_rect.unwrap().into(),
                theme.surface,
            );
            draw_main_row_text_command(dc, content.text_command, "09-12 19:16", theme);
            for (index, (label, value)) in [
                ("图片行高：", "132 px"),
                ("文本行高：", "44 px"),
                ("文件行高：", "44 px"),
            ]
            .into_iter()
            .enumerate()
            {
                let top = 280 + index as i32 * 44;
                draw_text_ex(
                    dc,
                    label,
                    &RECT {
                        left: 22,
                        top,
                        right: 124,
                        bottom: top + 32,
                    },
                    theme.text,
                    14,
                    false,
                    false,
                    ui_text_font_family(),
                );
                crate::settings_ui_host::draw_settings_dropdown_button(
                    dc,
                    &RECT {
                        left: 126,
                        top,
                        right: 296,
                        bottom: top + 32,
                    },
                    value,
                    false,
                    false,
                    false,
                    theme,
                );
            }
            let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
            for pixel in std::slice::from_raw_parts(
                pixels as *const u8,
                width as usize * height as usize * 4,
            )
            .chunks_exact(4)
            {
                rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
            let file = std::fs::File::create(path).unwrap();
            let mut encoder = png::Encoder::new(file, width as u32, height as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgb)
                .unwrap();
            platform_gdi::select_object(dc, old);
            platform_gdi::delete_object(bitmap);
            platform_gdi::delete_dc(dc);
        }
    }
}
