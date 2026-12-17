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
    let editor = WindowsEditTextDialogHost::new();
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Group(i64),
    More,
}

pub(super) fn group_bar_visible(state: &AppState) -> bool {
    active(state) && state.settings.grouping_enabled && !state.phrase_groups.is_empty()
}

const FILTER: zsui::CommandId = zsui::CommandId("phrases.filter");
const MORE: zsui::CommandId = zsui::CommandId("phrases.more");

/// One retained ZSUI view per panel. The product owns the filter and menu,
/// while ZSUI owns column layout, hit testing and button dispatch.
pub(super) struct GroupBar {
    items: std::sync::Arc<[(Action, String)]>,
    selected: i64,
    gap: i32,
    width: i32,
    height: i32,
    runtime: zsui::SharedLiveViewRuntime,
    hits: zsui::ViewInteractionPlan,
}

impl GroupBar {
    fn new(items: Vec<(Action, String)>, selected: i64, bounds: zsui::Rect, gap: i32) -> Self {
        use zsui::{
            button, live_view_runtime, memoized_by, primary_button, responsive_grid, Dp, Dpi,
            WidgetId,
        };
        let items: std::sync::Arc<[_]> = items.into();
        let entries = items.clone();
        let height = bounds.height;
        // A long group name must elide inside its cell instead of wrapping the bar.
        let columns = items.len() as i32;
        let cell = ((bounds.width - gap * (columns - 1)) / columns).max(1);
        // The product layout has already scaled these bounds and gaps to pixels.
        let runtime = live_view_runtime(
            selected,
            move |current| {
                let buttons = entries.iter().enumerate().map(|(i, (action, label))| {
                    let selected = *action == Action::Group(*current);
                    let key = (i, *action, label.clone(), selected);
                    memoized_by(
                        WidgetId(100 + i as u64),
                        key,
                        move |(slot, action, label, selected)| {
                            let control = if *selected {
                                primary_button(label)
                            } else {
                                button(label)
                            };
                            control
                                .id(WidgetId(1 + *slot as u64))
                                .min_width(Dp::new(0.0))
                                .max_width(Dp::new(cell as f32))
                                .height(Dp::new(height as f32))
                                .max_height(Dp::new(height as f32))
                                .flex(1.0)
                                .on_click(*action)
                        },
                    )
                });
                responsive_grid(Dp::new(1.0), buttons)
                    .max_columns(entries.len())
                    .gap(Dp::new(gap as f32))
            },
            |current, action, cx| match action {
                Action::Group(id) => {
                    if *current == id {
                        cx.skip_rebuild();
                    }
                    *current = id;
                    cx.ui_command(zsui::UiCommand::window_with_payload(
                        FILTER,
                        zsui::CommandPayload::ItemId(id),
                    ));
                }
                Action::More => {
                    cx.skip_rebuild();
                    cx.ui_command(zsui::UiCommand::window(MORE));
                }
            },
            bounds,
            Dpi::standard(),
        );
        let hits = runtime.interaction_plan();
        Self {
            items,
            selected,
            gap,
            width: bounds.width,
            height,
            runtime,
            hits,
        }
    }

    fn button_rect(&self, index: usize) -> Option<UiRect> {
        let r = self
            .hits
            .hit_target_for_widget(zsui::WidgetId(1 + index as u64))?
            .bounds;
        Some(UiRect::new(r.x, r.y, r.x + r.width, r.y + r.height))
    }

    fn dispatch(&mut self, x: i32, y: i32) -> Option<(Action, UiRect)> {
        let point = zsui::Point { x, y };
        let target = self.hits.hit_target_at(point)?;
        let rect = self.button_rect(target.widget.0.checked_sub(1)? as usize)?;
        let event = self.hits.click_event_at(point)?;
        let update = self.runtime.dispatch_event(&event);
        let command = update.ui_commands.first()?;
        let action = match (&command.id, &command.payload) {
            (&FILTER, zsui::CommandPayload::ItemId(id)) => {
                self.selected = *id;
                self.hits = self.runtime.interaction_plan();
                Action::Group(*id)
            }
            (&MORE, _) => Action::More,
            _ => return None,
        };
        Some((action, rect))
    }
}

fn group_bar(state: &mut AppState) -> Option<&mut GroupBar> {
    if !group_bar_visible(state) {
        state.phrase_bar = None;
        return None;
    }
    let l = state.layout();
    let gap = l.list_pad;
    let slots = ((l.list_w + gap) / (2 * l.seg_h + gap)).clamp(2, 7) as usize;
    let more = state.phrase_groups.len() > (slots - 1).min(5);
    let count = state
        .phrase_groups
        .len()
        .min((slots - 1 - usize::from(more)).min(5));
    let entries = std::iter::once((Action::Group(0), tr("全部", "All")))
        .chain(
            state
                .phrase_groups
                .iter()
                .take(count)
                .map(|g| (Action::Group(g.id), g.name.as_str())),
        )
        .chain(more.then_some((Action::More, "…")));
    let bounds = zsui::Rect {
        x: l.list_x,
        y: l.list_y - gap - l.seg_h,
        width: l
            .list_w
            .min((count + 1 + usize::from(more)) as i32 * (4 * l.seg_h + gap) - gap),
        height: l.seg_h,
    };
    let selected = state.current_group_filter;
    let reusable = state.phrase_bar.as_ref().is_some_and(|bar| {
        bar.selected == selected
            && bar.gap == gap
            && bar.height == bounds.height
            && bar.width == bounds.width
            && bar
                .items
                .iter()
                .map(|(action, label)| (*action, label.as_str()))
                .eq(entries.clone())
    });
    if !reusable {
        let items = entries
            .map(|(action, label)| (action, label.to_string()))
            .collect();
        state.phrase_bar = Some(GroupBar::new(items, selected, bounds, gap));
    }
    let bar = state.phrase_bar.as_mut()?;
    if bar.runtime.set_surface(bounds, zsui::Dpi::standard()) {
        bar.hits = bar.runtime.interaction_plan();
    }
    Some(bar)
}

pub(super) unsafe fn draw(dc: HDC, state: &mut AppState, theme: Theme) {
    let _dpi = crate::win_system_ui::PaintDpiGuard::new(state.ui_dpi);
    let Some(bar) = group_bar(state) else { return };
    for (index, (action, label)) in bar.items.iter().enumerate() {
        let Some(rect) = bar.button_rect(index) else {
            continue;
        };
        let selected = *action == Action::Group(bar.selected);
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
            theme.text,
            13,
            false,
            true,
            ui_text_font_family(),
        );
    }
}

pub(super) unsafe fn click(hwnd: HWND, state: &mut AppState, x: i32, y: i32) -> bool {
    let Some((action, rect)) = group_bar(state).and_then(|bar| bar.dispatch(x, y)) else {
        return false;
    };
    let group = match action {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_grid_maps_visible_buttons_and_overflow_to_distinct_commands() {
        for dpi in [96, 120, 144, 192] {
            let scale = |v| (v * dpi + 48) / 96;
            let rect = zsui::Rect {
                x: scale(6),
                y: scale(70),
                width: scale(288),
                height: scale(30),
            };
            let mut bar = GroupBar::new(
                vec![
                    (Action::Group(0), "All".into()),
                    (Action::Group(27), "工作".into()),
                    (
                        Action::Group(35),
                        "Personal notes with a very long name".into(),
                    ),
                    (Action::More, "…".into()),
                ],
                0,
                rect,
                scale(4),
            );
            let mut right = rect.x;
            for i in 0..bar.items.len() {
                let button = bar.button_rect(i).unwrap();
                assert!(
                    button.left >= right && button.right <= rect.x + rect.width,
                    "dpi={dpi}, slot={i}, right={right}, button={button:?}"
                );
                assert_eq!((button.top, button.bottom), (rect.y, rect.y + rect.height));
                let (action, anchor) = bar.dispatch(button.left + 1, button.top + 1).unwrap();
                assert_eq!(action, bar.items[i].0);
                assert_eq!(anchor, button);
                right = button.right;
            }
            assert!(bar.dispatch(rect.x, rect.y - 1).is_none());
            assert_eq!(bar.selected, 35);
        }
    }
}
