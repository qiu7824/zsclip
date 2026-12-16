use super::prelude::*;

pub(super) const NEW_PHRASE: usize = 41022;

pub(super) fn active(state: &AppState) -> bool {
    state.tab_index == 1 && state.active_manual_tab_id().is_none()
}

pub(super) fn new_entry() -> NativePopupMenuEntry {
    NativePopupMenuEntry::Command {
        id: NEW_PHRASE,
        label: tr("新建短语", "New phrase").into(),
        enabled: true,
        checked: false,
    }
}

pub(super) unsafe fn create(hwnd: HWND, state: &mut AppState) {
    if !active(state) {
        return;
    }
    let generation = state.app_data_generation;
    let group = state.desired_query_for_tab(1).group_id;
    let mut saved = None;
    let mut save = |title: &str, body: &str| {
        if body.trim().is_empty() {
            return Err("请输入短语正文".into());
        }
        crate::db_runtime::with_shared_app_data_generation(generation, || {
            if let Some(id) = saved {
                db_save_phrase(id, title, body)
            } else {
                saved = Some(db_create_phrase(group, title, body)?);
                Ok(())
            }
        })
        .unwrap_or_else(|| Err("数据已更新，请重新打开编辑框".into()))
    };
    let request = NativeEditTextDialogRequest {
        title: tr("新建短语", "New phrase"),
        initial_text: "",
        initial_size: None,
    };
    let mut editor = WindowsEditTextDialogHost::new();
    let result = if state.settings.phrase_titles_enabled {
        editor.open_phrase_editor(hwnd, request, "", &mut save)
    } else {
        editor.open_edit_text(hwnd, request, &mut |body: &str| save("", body))
    };
    if result.saved {
        reload_state_from_db_persisting(state);
        sync_peer_windows_from_db(hwnd);
        repaint_main_window(hwnd, false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    New,
    Group(i64),
    More,
}

fn buttons(state: &AppState) -> Vec<(Action, UiRect, &str)> {
    if !active(state) {
        return Vec::new();
    }
    let l = state.layout();
    let gap = l.list_pad;
    let top = l.list_y - gap - l.seg_h;
    let mut x = l.list_x;
    let mut result = Vec::new();
    let right = l.list_x + l.list_w;
    let mut add = |action, width: i32, label| {
        let rect = UiRect::new(x, top, (x + width).min(right), top + l.seg_h);
        result.push((action, rect, label));
        x += width + gap;
    };
    let step = l.seg_h;
    add(Action::New, step * 3, tr("+ 新建短语", "+ New"));
    if state.settings.grouping_enabled && !state.phrase_groups.is_empty() {
        add(Action::Group(0), step * 2, tr("全部", "All"));
        let space = (l.list_w - step * 5 - gap * 2).max(0);
        let count = state.phrase_groups.len().min(5);
        let overflow = space < count as i32 * (step * 2 + gap) || count < state.phrase_groups.len();
        let usable = space - if overflow { step + gap } else { 0 };
        let visible = count.min((usable.max(0) / (step * 2 + gap)) as usize);
        for group in state.phrase_groups.iter().take(visible) {
            add(
                Action::Group(group.id),
                (usable / visible as i32 - gap).min(step * 4),
                &group.name,
            );
        }
        if overflow {
            add(Action::More, step, "…");
        }
    }
    result
}

pub(super) unsafe fn draw(dc: HDC, state: &AppState, theme: Theme) {
    let _dpi = crate::win_system_ui::PaintDpiGuard::new(state.ui_dpi);
    for (action, rect, label) in buttons(state) {
        let selected = action == Action::Group(state.current_group_filter);
        let rect: RECT = rect.into();
        draw_round_rect(
            dc as _,
            &rect,
            if selected {
                theme.nav_sel_fill
            } else {
                theme.surface
            },
            if selected { theme.accent } else { theme.stroke },
            5,
        );
        draw_text_ex(
            dc as _,
            label,
            &rect,
            if action == Action::New {
                theme.accent_foreground()
            } else {
                theme.text
            },
            13,
            false,
            true,
            ui_text_font_family(),
        );
    }
}

pub(super) unsafe fn click(hwnd: HWND, state: &mut AppState, x: i32, y: i32) -> bool {
    let Some((action, rect, _)) = buttons(state)
        .into_iter()
        .find(|(_, r, _)| r.contains(x, y))
    else {
        return false;
    };
    let group = match action {
        Action::New => {
            create(hwnd, state);
            return true;
        }
        Action::Group(id) => id,
        Action::More => {
            let groups = state.phrase_groups.clone();
            let entries = groups
                .iter()
                .enumerate()
                .map(|(i, g)| NativePopupMenuEntry::Command {
                    id: i + 1,
                    label: g.name.clone(),
                    enabled: true,
                    checked: g.id == state.current_group_filter,
                })
                .collect::<Vec<_>>();
            let mut point = POINT {
                x: rect.left,
                y: rect.bottom,
            };
            platform_window::client_to_screen(hwnd, &mut point);
            vv_set_popup_menu_active(true);
            let cmd = platform_menu::WindowsPopupMenuHost::new().present_popup_menu(
                hwnd,
                point.x,
                point.y,
                NativePopupMenuPlacement::TopLeft,
                &entries,
            );
            vv_set_popup_menu_active(false);
            let Some(group) = cmd.checked_sub(1).and_then(|index| groups.get(index)) else {
                return true;
            };
            group.id
        }
    };
    let plan = state.list.group_filter_plan(1, group);
    state.list.apply_group_filter_plan(plan);
    state.refilter();
    remember_shared_tab_view_state(state);
    repaint_main_window(hwnd, false);
    true
}

pub(super) unsafe fn finish_drag(hwnd: HWND, state: &mut AppState, x: i32, y: i32) -> bool {
    let Some((id, generation)) = state.phrase_drag.take() else {
        return false;
    };
    release_main_pointer(hwnd);
    state.down_row = -1;
    if !active(state) || generation != state.app_data_generation || state.search_results_pending() {
        return true;
    }
    let Some(from) = state.phrases.iter().position(|row| row.id == id) else {
        return true;
    };
    let Ok(to) = usize::try_from(hit_test_row(state, x, y)) else {
        return true;
    };
    if from == to {
        return true;
    }
    let group = state.phrases[from].group_id;
    let pinned = state.phrases[from].pinned;
    let ids: Vec<_> = state.phrases[from.min(to)..=from.max(to)]
        .iter()
        .filter(|item| item.group_id == group && item.pinned == pinned)
        .map(|item| item.id)
        .collect();
    if !ids.contains(&state.phrases[to].id) {
        return true;
    }
    let result = crate::db_runtime::with_shared_app_data_generation(generation, || {
        db_move_phrase(&ids, from < to, group, pinned)
    });
    if matches!(result, Some(Ok(()))) {
        state.clear_selection();
        state.invalidate_tab_query(1, false);
        state.refilter();
        sync_peer_windows_from_db(hwnd);
    } else {
        platform_dialog::WindowsDialogHost::new().show_message(
            hwnd,
            tr("常用短语", "Phrases"),
            tr(
                "短语已变更，请刷新后重试。",
                "Phrases changed. Refresh and try again.",
            ),
            NativeDialogLevel::Info,
        );
    }
    repaint_main_window(hwnd, false);
    true
}
