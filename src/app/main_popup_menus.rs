use super::prelude::*;

fn localize_group_filter_entry(entry: NativePopupMenuEntry) -> NativePopupMenuEntry {
    match entry {
        NativePopupMenuEntry::Command {
            id,
            label,
            enabled,
            checked,
        } => NativePopupMenuEntry::Command {
            id,
            label: match label.as_str() {
                "All" => translate("全部").into_owned(),
                "全部类型" | "文本" | "图片" | "文件" | "短语" => {
                    translate(&label).into_owned()
                }
                _ => label,
            },
            enabled,
            checked,
        },
        NativePopupMenuEntry::Submenu {
            label,
            enabled,
            entries,
        } => NativePopupMenuEntry::Submenu {
            label,
            enabled,
            entries: entries
                .into_iter()
                .map(localize_group_filter_entry)
                .collect(),
        },
        NativePopupMenuEntry::Separator => NativePopupMenuEntry::Separator,
    }
}

fn native_row_action_menu_ids_from_specs() -> Vec<usize> {
    native_host_row_action_button_specs()
        .into_iter()
        .map(|spec| spec.action.menu_id())
        .collect()
}

pub(super) unsafe fn show_row_menu(
    hwnd: HWND,
    x: i32,
    y: i32,
    tab_index: usize,
    state: &AppState,
    selected_count: usize,
    has_unpinned: bool,
    current_kind: ClipKind,
    current_is_dir: bool,
    current_is_excel: bool,
    current_can_ocr: bool,
    current_can_translate: bool,
) -> usize {
    let groups = state.groups_for_tab(tab_index);
    let grouping_enabled = state.settings.grouping_enabled && state.active_manual_tab_id().is_none();
    let native_row_action_ids = native_row_action_menu_ids_from_specs();
    debug_assert!(native_row_action_ids.contains(&menu_ids::ROW_PASTE));
    debug_assert!(native_row_action_ids.contains(&menu_ids::ROW_EDIT));
    let entries = native_host_full_row_popup_menu_entries_for_groups(
        groups,
        NativeHostRowPopupMenuInput {
            menu: MainRowMenuInput {
                selected_count,
                has_unpinned,
                context_menu_copy_enabled: state.settings.context_menu_copy_enabled,
                current_kind,
                grouping_enabled,
                current_can_ocr,
                current_can_translate,
                current_is_excel,
                quick_search_enabled: state.settings.quick_search_enabled,
                qr_quick_enabled: state.settings.qr_quick_enabled,
                super_mail_merge_enabled: state.settings.super_mail_merge_enabled,
                lan_push_available: {
                    #[cfg(feature = "lan-sync")]
                    {
                        state.settings.lan_sync_enabled && !lan_sync::trusted_devices().is_empty()
                    }
                    #[cfg(not(feature = "lan-sync"))]
                    {
                        false
                    }
                },
            },
            labels: MainRowMenuLabelInput {
                selected_count,
                has_unpinned,
                current_is_dir,
            },
            empty_group_label: translate("（暂无分组）").into_owned(),
            create_group_label: Some(translate("新建分组").into_owned()),
        },
        |label| translate(label).into_owned(),
    );

    #[cfg(feature = "lan-sync")]
    let entries = super::main_qq_cloud::extend_menu(entries, current_kind, selected_count, state.settings.qq_cloud_menu_enabled);
    let mut entries = super::main_secret_vault::append_row_menu(entries, current_kind, selected_count);
    if state.active_manual_tab_id().is_some() {
        entries.retain(|entry| !matches!(entry, NativePopupMenuEntry::Command { id, .. }
            if *id == menu_ids::ROW_DELETE_UNPINNED || *id == menu_ids::ROW_GROUP_REMOVE));
        for entry in &mut entries {
            if let NativePopupMenuEntry::Command { id, label, .. } = entry {
                if *id == menu_ids::ROW_DELETE {
                    *label = tr("删除原记录（所有标签）", "Delete Original Record (All Tags)").into();
                }
            }
        }
    }
    entries.extend(super::main_customization::tag_row_menu_entries(state));
    if super::phrase_tools::active(state) {
        entries.insert(0, super::phrase_tools::new_entry());
    }
    if state.settings.phrase_titles_enabled && current_kind == ClipKind::Phrase && selected_count <= 1 {
        entries.insert(0, NativePopupMenuEntry::Command {
            id: super::main_row_commands::RENAME_PHRASE_COMMAND,
            label: tr("重命名短语", "Rename Phrase").into(), enabled: true, checked: false,
        });
    }
    let rc = window_rect_or_empty(hwnd);
    let pt = POINT {
        x: rc.left + x,
        y: rc.top + y,
    };
    let cmd = platform_menu::WindowsPopupMenuHost::new().present_popup_menu(
        hwnd,
        pt.x,
        pt.y,
        NativePopupMenuPlacement::TopLeft,
        &entries,
    );
    vv_set_popup_menu_active(false);
    cmd
}

pub(super) unsafe fn show_group_filter_menu(
    hwnd: HWND,
    x: i32,
    y: i32,
    tab_index: usize,
    state: &AppState,
) -> usize {
    if !state.settings.grouping_enabled {
        return 0;
    }
    let groups = state.groups_for_tab(tab_index);
    let current_group_id = if tab_index < state.tab_group_filters.len() {
        state.tab_group_filters[tab_index]
    } else {
        state.current_group_filter
    };
    let current_kind_filter = state
        .tab_kind_filters
        .get(tab_index)
        .copied()
        .unwrap_or(ClipKindFilter::All);
    let plan = main_group_filter_menu_plan(
        current_group_id,
        groups,
        state.settings.group_type_filter_enabled,
        current_kind_filter,
        clip_kind_filter_options_for_tab(tab_index),
    );
    let all_label = if tab_index == 1 {
        source_tab_all_label(1)
    } else {
        source_tab_all_label(0)
    };
    let entries = main_group_filter_popup_entries(&plan, translate(all_label).into_owned())
        .into_iter()
        .map(localize_group_filter_entry)
        .collect::<Vec<_>>();
    let entries = super::main_secret_vault::append_groups(entries);
    vv_set_popup_menu_active(true);
    let cmd = platform_menu::WindowsPopupMenuHost::new().present_popup_menu(
        hwnd,
        x,
        y,
        NativePopupMenuPlacement::BottomLeft,
        &entries,
    );
    vv_set_popup_menu_active(false);
    cmd
}
