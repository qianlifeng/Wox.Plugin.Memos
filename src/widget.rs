use crate::{
    extract_tags, format_memo_time, list_memos, normalize_host, remove_tags, translate_or,
    truncate_chars, Memo, MemosError,
};
use wox_plugin::{
    Context, GetWidgetSnapshotsOption, GetWidgetSnapshotsResult, NetworkPermissionRequestOption,
    OpenUrlOption, PluginResult, RunWidgetActionOption, RunWidgetActionResult, WidgetAction,
    WidgetEmptyState, WidgetItem, WidgetSnapshot, WoxApi,
};

pub const RECENT_MEMOS_WIDGET_ID: &str = "recent-memos";
const MAX_ITEMS: usize = 12;

fn normalize_tag_filter(raw: Option<&str>) -> String {
    raw.unwrap_or("")
        .trim()
        .trim_start_matches('#')
        .to_lowercase()
}

fn memo_matches_tag(memo: &Memo, tag_filter: &str) -> bool {
    if tag_filter.is_empty() {
        return true;
    }
    extract_tags(&memo.content)
        .iter()
        .any(|tag| tag.to_lowercase() == tag_filter)
}

fn build_unconfigured_card(instance_id: String) -> WidgetSnapshot {
    WidgetSnapshot {
        instance_id,
        empty_state: Some(WidgetEmptyState {
            title: "i18n:unconfigured_title".into(),
            subtitle: Some("i18n:unconfigured_subtitle".into()),
            ..Default::default()
        }),
        card_action_ids: Some(vec![]),
        ..Default::default()
    }
}

fn build_permission_card(
    instance_id: String,
    blocked_host: &str,
    title_template: &str,
) -> WidgetSnapshot {
    let host_label = if blocked_host.is_empty() {
        "Memos server"
    } else {
        blocked_host
    };
    let mut actions = Vec::new();
    let mut card_action_ids = Vec::new();
    if !blocked_host.is_empty() {
        let aid = format!("grant/{blocked_host}");
        actions.push(WidgetAction {
            id: aid.clone(),
            title: "i18n:action_grant_network".into(),
            toolbar_title: Some("i18n:action_grant_network".into()),
            search_aliases: Some(vec!["Allow Network Access".into()]),
        });
        card_action_ids.push(aid);
    }

    WidgetSnapshot {
        instance_id,
        empty_state: Some(WidgetEmptyState {
            title: title_template.replace("{host}", host_label),
            subtitle: Some("i18n:widget_grant_subtitle".into()),
            ..Default::default()
        }),
        actions: Some(actions),
        card_action_ids: Some(card_action_ids),
        ..Default::default()
    }
}

fn build_memos_card(
    instance_id: String,
    memos: &[Memo],
    tag_filter: &str,
    open_label: &str,
) -> WidgetSnapshot {
    let mut items = Vec::new();
    let mut actions = Vec::new();

    for (idx, memo) in memos
        .iter()
        .filter(|m| memo_matches_tag(m, tag_filter))
        .take(MAX_ITEMS)
        .enumerate()
    {
        let stripped = remove_tags(&memo.content);
        let raw_title = if !stripped.is_empty() {
            stripped
        } else {
            memo.content.trim().to_string()
        };
        let title = if raw_title.is_empty() {
            "Memo".to_string()
        } else {
            truncate_chars(&raw_title, 60)
        };
        let tags = extract_tags(&memo.content);
        let subtitle = if tags.is_empty() {
            None
        } else {
            Some(
                tags.into_iter()
                    .take(4)
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
        };
        let time = format_memo_time(memo);
        let (item_id, action_id) = if !memo.name.is_empty() {
            let aid = format!("open/{}", memo.name);
            actions.push(WidgetAction {
                id: aid.clone(),
                title: open_label.replace("{title}", &title),
                toolbar_title: Some("i18n:action_open".into()),
                search_aliases: Some(vec![format!("Open {title}")]),
            });
            (memo.name.clone(), Some(aid))
        } else {
            (format!("memo-{idx}"), None)
        };

        items.push(WidgetItem {
            id: item_id,
            title,
            subtitle,
            accessory: (!time.is_empty()).then_some(time),
            action_id,
            ..Default::default()
        });
    }

    actions.push(WidgetAction {
        id: "open-home".into(),
        title: "i18n:open_memos".into(),
        toolbar_title: Some("i18n:open_memos".into()),
        search_aliases: Some(vec!["Open Memos".into()]),
    });

    let empty_subtitle = if tag_filter.is_empty() {
        "i18n:no_memos_subtitle"
    } else {
        "i18n:widget_empty_filtered_subtitle"
    };

    WidgetSnapshot {
        instance_id,
        title: (!tag_filter.is_empty()).then(|| format!("Memos · #{tag_filter}")),
        items: Some(items),
        actions: Some(actions),
        card_action_ids: Some(vec!["open-home".into()]),
        empty_state: Some(WidgetEmptyState {
            title: "i18n:no_memos".into(),
            subtitle: Some(empty_subtitle.into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn resolve_memo_url(host: &str, action_id: &str) -> Option<String> {
    let base = normalize_host(host);
    if base.is_empty() {
        return None;
    }
    if action_id == "open-home" {
        return Some(base);
    }
    let memo_name = action_id
        .strip_prefix("open/")?
        .trim()
        .trim_start_matches('/');
    if memo_name.is_empty() || memo_name.contains("..") {
        return None;
    }
    Some(format!("{base}/{memo_name}"))
}

pub(crate) fn snapshots(
    ctx: &Context,
    api: &WoxApi,
    option: GetWidgetSnapshotsOption,
) -> PluginResult<GetWidgetSnapshotsResult> {
    let requests: Vec<_> = option
        .instances
        .into_iter()
        .filter(|req| req.widget_id == RECENT_MEMOS_WIDGET_ID)
        .collect();
    if requests.is_empty() {
        return Ok(GetWidgetSnapshotsResult::default());
    }

    let host = normalize_host(&api.get_setting(ctx, "host"));
    let token = api.get_setting(ctx, "token").trim().to_string();
    if host.is_empty() || token.is_empty() {
        return Ok(GetWidgetSnapshotsResult {
            snapshots: requests
                .into_iter()
                .map(|req| build_unconfigured_card(req.instance_id))
                .collect(),
        });
    }

    let needs_filter = requests
        .iter()
        .any(|req| !normalize_tag_filter(req.settings.get("tag").map(String::as_str)).is_empty());
    let page_size = if needs_filter { 50 } else { 20 };

    match list_memos(ctx, api, &host, &token, 1, page_size) {
        Ok(memos) => {
            let open_label = translate_or(ctx, api, "widget_open_memo", "Open {title}");
            let snapshots = requests
                .into_iter()
                .map(|req| {
                    let tag = normalize_tag_filter(req.settings.get("tag").map(String::as_str));
                    build_memos_card(req.instance_id, &memos, &tag, &open_label)
                })
                .collect();
            Ok(GetWidgetSnapshotsResult { snapshots })
        }
        Err(MemosError::PermissionDenied(blocked)) => {
            let title_template = translate_or(
                ctx,
                api,
                "permission_required_title",
                "Allow access to {host}",
            );
            Ok(GetWidgetSnapshotsResult {
                snapshots: requests
                    .into_iter()
                    .map(|req| build_permission_card(req.instance_id, &blocked, &title_template))
                    .collect(),
            })
        }
        Err(MemosError::Other(err)) => Ok(GetWidgetSnapshotsResult {
            snapshots: requests
                .into_iter()
                .map(|req| WidgetSnapshot {
                    instance_id: req.instance_id,
                    error: Some(err.clone()),
                    ..Default::default()
                })
                .collect(),
        }),
    }
}

pub(crate) fn widget_action(
    ctx: &Context,
    api: &WoxApi,
    option: RunWidgetActionOption,
) -> PluginResult<RunWidgetActionResult> {
    if option.widget_id != RECENT_MEMOS_WIDGET_ID {
        return Ok(RunWidgetActionResult { success: false });
    }

    if let Some(target_host) = option.action_id.strip_prefix("grant/") {
        let host = target_host.trim();
        if host.is_empty() {
            return Ok(RunWidgetActionResult { success: false });
        }
        let reason = translate_or(
            ctx,
            api,
            "permission_reason",
            "Connect to your configured Memos server",
        );
        let grant = api.request_network_permission(
            ctx,
            NetworkPermissionRequestOption::new(vec![host.to_string()]).with_reason(&reason),
        );
        return Ok(RunWidgetActionResult {
            success: grant.success && !grant.granted_hosts.is_empty(),
        });
    }

    let host = api.get_setting(ctx, "host");
    let Some(url) = resolve_memo_url(&host, &option.action_id) else {
        return Ok(RunWidgetActionResult { success: false });
    };
    let res = api.open_url(ctx, OpenUrlOption::new(url));
    Ok(RunWidgetActionResult {
        success: res.success,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_memo(name: &str, content: &str, time: &str) -> Memo {
        Memo {
            name: name.into(),
            content: content.into(),
            create_time: time.into(),
            created_ts: String::new(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn filters_memos_by_tag_and_builds_links() {
        let memos = vec![
            make_memo(
                "memos/1",
                "Release checklist #Work #wox",
                "2026-12-12T10:30:00Z",
            ),
            make_memo("memos/2", "Grocery list #life", "2026-12-11T09:00:00Z"),
            make_memo("memos/3", "灵感记录 #笔记", "2026-12-10T08:00:00Z"),
        ];

        let tag = normalize_tag_filter(Some(" #work "));
        let card = build_memos_card("m1".into(), &memos, &tag, "Open {title}");
        assert_eq!(card.title.as_deref(), Some("Memos · #work"));
        let items = card.items.unwrap();
        let actions = card.actions.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Release checklist");
        assert_eq!(items[0].subtitle.as_deref(), Some("#Work · #wox"));
        assert_eq!(items[0].action_id.as_deref(), Some("open/memos/1"));
        assert!(actions.iter().any(|a| a.id == "open/memos/1"));
        assert!(actions.iter().any(|a| a.id == "open-home"));

        assert_eq!(
            resolve_memo_url("https://demo.usememos.com/", "open/memos/1").as_deref(),
            Some("https://demo.usememos.com/memos/1")
        );
        assert_eq!(
            resolve_memo_url("https://demo.usememos.com/", "open-home").as_deref(),
            Some("https://demo.usememos.com")
        );
        assert_eq!(
            resolve_memo_url("https://demo.usememos.com", "open/../etc"),
            None
        );
    }

    #[test]
    fn builds_permission_and_unconfigured_cards() {
        let perm =
            build_permission_card("m2".into(), "memos.example.com", "Allow access to {host}");
        assert_eq!(
            perm.empty_state.unwrap().title,
            "Allow access to memos.example.com"
        );
        assert_eq!(
            perm.card_action_ids,
            Some(vec!["grant/memos.example.com".into()])
        );

        let uncfg = build_unconfigured_card("m3".into());
        assert_eq!(uncfg.empty_state.unwrap().title, "i18n:unconfigured_title");
    }
}
