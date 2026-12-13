mod widget;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use wox_plugin::{
    export_wox_plugin, Context, CopyParams, GetWidgetSnapshotsOption, GetWidgetSnapshotsResult,
    HttpFetchErrorCode, HttpFetchOption, InitParams, LogLevel, NetworkPermissionRequestOption,
    OpenUrlOption, PluginResult, Query, QueryResponse, QueryResult, QueryResultRestore,
    QueryResultTail, RefreshQueryParam, RestoreQueryResultRequest, RunWidgetActionOption,
    RunWidgetActionResult, ShowToastMsgOption, WoxApi, WoxImage, WoxPlugin, WoxPreview,
};

const OPEN_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 5h5v5M19 5l-9 9"/><path d="M13 7H6a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2v-7"/></svg>"#;
const COPY_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#;
const EDIT_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/></svg>"#;
const DELETE_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6M14 11v6"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>"#;
const ADD_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>"#;
const EXECUTE_ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="var(--wox-theme-icon-color)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>"#;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Attachment {
    name: String,
    filename: String,
    #[serde(rename = "type")]
    mime_type: String,
    external_link: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Memo {
    name: String,
    content: String,
    create_time: String,
    created_ts: String,
    attachments: Vec<Attachment>,
}

enum MemosError {
    PermissionDenied(String),
    Other(String),
}

fn plugin_icon() -> WoxImage {
    WoxImage::relative_path("images/app.png")
}

fn translate_or(ctx: &Context, api: &WoxApi, key: &str, fallback: &str) -> String {
    let v = api.get_translation(ctx, key);
    if v.is_empty() || v == key {
        fallback.to_string()
    } else {
        v
    }
}

fn is_tag_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ('\u{4e00}'..='\u{9fa5}').contains(&ch)
}

/// Extracts unique `#tag` identifiers from memo content without the leading `#`.
fn extract_tags(content: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut seen = HashSet::new();
    let chars: Vec<char> = content.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && is_tag_char(chars[end]) {
                end += 1;
            }
            if end > start {
                let tag: String = chars[start..end].iter().collect();
                if seen.insert(tag.clone()) {
                    tags.push(tag);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    tags
}

/// Removes `#tag` tokens and collapses consecutive whitespace.
fn remove_tags(content: &str) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut stripped = String::with_capacity(content.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && is_tag_char(chars[end]) {
                end += 1;
            }
            if end > start {
                i = end;
                continue;
            }
        }
        stripped.push(chars[i]);
        i += 1;
    }
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let prefix: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{prefix}...")
}

fn format_memo_time(memo: &Memo) -> String {
    let raw = if !memo.create_time.is_empty() {
        memo.create_time.as_str()
    } else {
        memo.created_ts.as_str()
    };
    let s = raw.trim();
    if s.len() >= 16 && s.as_bytes().get(4) == Some(&b'-') {
        let year = &s[0..4];
        let month = &s[5..7];
        let day = &s[8..10];
        let hm = &s[11..16];
        return format!("{month}/{day}/{year} {hm}");
    }
    s.to_string()
}

fn url_encode_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('/').to_string()
}

fn auth_fetch(host: &str, token: &str, path: &str, method: &str, body: Option<String>) -> HttpFetchOption {
    let url = format!("{}{}", normalize_host(host), path);
    let mut opt = HttpFetchOption::new(url)
        .method(method)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .header("Cookie", format!("memos.access-token={token}"))
        .timeout_ms(10_000);
    if let Some(payload) = body {
        opt = opt.body(payload);
    }
    opt
}

fn parse_memos_list(body: &str) -> Result<Vec<Memo>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("Invalid JSON response: {e}"))?;
    if let Some(arr) = value.as_array() {
        return serde_json::from_value(serde_json::Value::Array(arr.clone()))
            .map_err(|e| format!("Invalid memos array: {e}"));
    }
    if let Some(obj) = value.as_object() {
        if let Some(memos) = obj.get("memos") {
            return serde_json::from_value(memos.clone())
                .map_err(|e| format!("Invalid memos field: {e}"));
        }
        if let Some(data) = obj.get("data") {
            return serde_json::from_value(data.clone())
                .map_err(|e| format!("Invalid data field: {e}"));
        }
        let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        return Err(format!("Invalid response format: {}", keys.join(", ")));
    }
    Err("Invalid response format".to_string())
}

fn list_memos(
    ctx: &Context,
    api: &WoxApi,
    host: &str,
    token: &str,
    page: usize,
    page_size: usize,
) -> Result<Vec<Memo>, MemosError> {
    let resp = api.http_fetch(
        ctx,
        auth_fetch(
            host,
            token,
            &format!("/api/v1/memos?page={page}&pageSize={page_size}"),
            "GET",
            None,
        ),
    );
    if !resp.success {
        if resp.err_code == HttpFetchErrorCode::PermissionDenied {
            return Err(MemosError::PermissionDenied(resp.blocked_host));
        }
        return Err(MemosError::Other(if resp.err_msg.is_empty() {
            "Network error".to_string()
        } else {
            resp.err_msg
        }));
    }
    if !(200..300).contains(&resp.status_code) {
        let preview = truncate_chars(&resp.body, 200);
        return Err(MemosError::Other(format!(
            "HTTP error: {} - {preview}",
            resp.status_code
        )));
    }
    parse_memos_list(&resp.body).map_err(MemosError::Other)
}

fn create_memo(ctx: &Context, api: &WoxApi, host: &str, token: &str, content: &str) -> Result<(), String> {
    let payload = serde_json::json!({
        "content": content,
        "visibility": "PRIVATE",
    })
    .to_string();
    let resp = api.http_fetch(
        ctx,
        auth_fetch(host, token, "/api/v1/memos", "POST", Some(payload)),
    );
    if !resp.success {
        return Err(resp.err_msg);
    }
    if resp.status_code == 200 || resp.status_code == 201 {
        Ok(())
    } else {
        Err(format!(
            "Create failed (HTTP {}): {}",
            resp.status_code,
            truncate_chars(&resp.body, 200)
        ))
    }
}

fn update_memo(
    ctx: &Context,
    api: &WoxApi,
    host: &str,
    token: &str,
    memo_name: &str,
    content: &str,
) -> Result<(), String> {
    let payload = serde_json::json!({ "content": content }).to_string();
    let resp = api.http_fetch(
        ctx,
        auth_fetch(
            host,
            token,
            &format!("/api/v1/{memo_name}"),
            "PATCH",
            Some(payload),
        ),
    );
    if !resp.success {
        return Err(resp.err_msg);
    }
    if (200..300).contains(&resp.status_code) {
        Ok(())
    } else {
        Err(format!(
            "Update failed (HTTP {}): {}",
            resp.status_code,
            truncate_chars(&resp.body, 200)
        ))
    }
}

fn delete_memo(ctx: &Context, api: &WoxApi, host: &str, token: &str, memo_name: &str) -> Result<(), String> {
    let resp = api.http_fetch(
        ctx,
        auth_fetch(host, token, &format!("/api/v1/{memo_name}"), "DELETE", None),
    );
    if !resp.success {
        return Err(resp.err_msg);
    }
    if resp.status_code == 200 || resp.status_code == 204 {
        Ok(())
    } else {
        Err(format!("Delete failed (HTTP {})", resp.status_code))
    }
}

fn attachment_url(host: &str, att: &Attachment) -> String {
    if !att.external_link.is_empty() {
        return att.external_link.clone();
    }
    if att.name.is_empty() || att.filename.is_empty() {
        return String::new();
    }
    format!(
        "{}/file/{}/{}",
        normalize_host(host),
        att.name,
        url_encode_segment(&att.filename)
    )
}

fn cache_key_for_attachment(att: &Attachment) -> String {
    let raw = if !att.name.is_empty() {
        format!("{}_{}", att.name, att.filename)
    } else {
        att.external_link.clone()
    };
    let clean: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    format!("att_{}", truncate_chars(&clean, 80))
}

/// Fetches authenticated attachment images into Wox's local plugin cache so Markdown preview
/// renders them without requiring a local proxy HTTP server.
fn format_preview(ctx: &Context, api: &WoxApi, host: &str, token: &str, memo: &Memo) -> String {
    let content = remove_tags(&memo.content);
    if memo.attachments.is_empty() {
        return content;
    }

    let mut lines = Vec::new();
    if !content.is_empty() {
        lines.push(content);
        lines.push(String::new());
    }

    for att in &memo.attachments {
        if !att.mime_type.starts_with("image/") {
            continue;
        }
        let url = attachment_url(host, att);
        if url.is_empty() {
            continue;
        }
        let filename = if att.filename.is_empty() {
            "Attachment"
        } else {
            att.filename.as_str()
        };
        let fetch_res = api.http_fetch(
            ctx,
            HttpFetchOption::new(&url)
                .header("Authorization", format!("Bearer {token}"))
                .header("Cookie", format!("memos.access-token={token}"))
                .save_to_cache(true)
                .cache_key(cache_key_for_attachment(att))
                .timeout_ms(8_000),
        );
        if fetch_res.success && !fetch_res.cached_file_path.is_empty() {
            lines.push(format!("![{filename}]({})", fetch_res.cached_file_path));
            lines.push(String::new());
        } else if !att.external_link.is_empty() {
            lines.push(format!("![{filename}]({})", att.external_link));
            lines.push(String::new());
        }
    }

    lines.join("\n")
}

fn build_create_result(
    ctx: &Context,
    api: &WoxApi,
    host: &str,
    token: &str,
    content: &str,
    with_subtitle: bool,
) -> QueryResult {
    let title = translate_or(ctx, api, "create_title", "Create memo: %s").replace("%s", content);
    let host_owned = host.to_string();
    let token_owned = token.to_string();
    let content_owned = content.to_string();
    let action = api
        .action(ctx, "i18n:action_create", move |act_ctx, act_api, _| {
            match create_memo(act_ctx, act_api, &host_owned, &token_owned, &content_owned) {
                Ok(()) => {
                    let msg = format!(
                        "{} ✓",
                        translate_or(act_ctx, act_api, "action_create", "Create")
                    );
                    let _ = act_api.show_toast_msg(act_ctx, ShowToastMsgOption::new(msg));
                    act_api.refresh_query(act_ctx, RefreshQueryParam::default().preserve_selected_index(false));
                }
                Err(err) => {
                    let _ = act_api.show_toast_msg(act_ctx, ShowToastMsgOption::new(err));
                }
            }
        })
        .with_icon(WoxImage::svg(ADD_ICON_SVG))
        .with_default(true);

    let mut res = QueryResult::new(title)
        .with_icon(plugin_icon())
        .with_score(100)
        .with_actions(vec![action]);
    if with_subtitle {
        res = res.with_subtitle("i18n:create_subtitle");
    }
    res
}

fn build_permission_result(ctx: &Context, api: &WoxApi, blocked_host: &str) -> QueryResult {
    let host_label = if blocked_host.is_empty() {
        "Memos server"
    } else {
        blocked_host
    };
    let title = translate_or(ctx, api, "permission_required_title", "Allow access to {host}")
        .replace("{host}", host_label);
    let reason = translate_or(
        ctx,
        api,
        "permission_reason",
        "Connect to your configured Memos server",
    );
    let target = blocked_host.to_string();
    let action = api
        .action(
            ctx,
            "i18n:action_grant_network",
            move |act_ctx, act_api, _| {
                if target.is_empty() {
                    return;
                }
                let grant = act_api.request_network_permission(
                    act_ctx,
                    NetworkPermissionRequestOption::new(vec![target.clone()]).with_reason(&reason),
                );
                if grant.success && !grant.granted_hosts.is_empty() {
                    act_api.refresh_query(act_ctx, RefreshQueryParam::default().preserve_selected_index(false));
                }
            },
        )
        .with_icon(WoxImage::svg(EXECUTE_ICON_SVG))
        .with_default(true)
        .with_prevent_hide(true);

    QueryResult::new(title)
        .with_subtitle("i18n:permission_required_subtitle")
        .with_icon(plugin_icon())
        .with_score(100)
        .with_actions(vec![action])
}

fn build_memo_result(
    ctx: &Context,
    api: &WoxApi,
    memo: &Memo,
    index: usize,
    host: &str,
    token: &str,
) -> QueryResult {
    let time_str = format_memo_time(memo);
    let content_no_tags = remove_tags(&memo.content);
    let title = truncate_chars(&content_no_tags, 20);
    let tags = extract_tags(&memo.content);
    let attachment_count = memo.attachments.len();

    let mut properties = HashMap::new();
    if !tags.is_empty() {
        properties.insert("i18n:property_tags".to_string(), tags.join(", "));
    }
    if !time_str.is_empty() {
        properties.insert("i18n:property_created".to_string(), time_str.clone());
    }
    if attachment_count > 0 {
        properties.insert(
            "i18n:property_attachments".to_string(),
            attachment_count.to_string(),
        );
    }
    properties.insert(
        "i18n:property_length".to_string(),
        format!("{} chars", content_no_tags.chars().count()),
    );

    let mut preview = WoxPreview::markdown(format_preview(ctx, api, host, token, memo));
    preview.preview_properties = properties;

    let open_url = format!("{}/{}", normalize_host(host), memo.name);
    let open_url_clone = open_url.clone();
    let open_action = api
        .action(ctx, "i18n:action_open", move |act_ctx, act_api, _| {
            let res = act_api.open_url(act_ctx, OpenUrlOption::new(&open_url_clone));
            if !res.success {
                act_api.log(
                    act_ctx,
                    LogLevel::Error,
                    format!("Failed to open memo URL: {}", res.err_msg),
                );
            }
        })
        .with_icon(WoxImage::svg(OPEN_ICON_SVG))
        .with_default(true);

    let copy_content = memo.content.clone();
    let copy_action = api
        .action(ctx, "i18n:action_copy", move |act_ctx, act_api, _| {
            act_api.copy(act_ctx, CopyParams::text(&copy_content));
        })
        .with_icon(WoxImage::svg(COPY_ICON_SVG));

    let edit_host = host.to_string();
    let edit_token = token.to_string();
    let edit_name = memo.name.clone();
    let orig_content = memo.content.clone();
    let edit_form = vec![serde_json::json!({
        "Type": "textbox",
        "Value": {
            "Key": "content",
            "Label": "i18n:edit_content_label",
            "MaxLines": 5,
            "DefaultValue": memo.content,
            "Tooltip": "i18n:edit_content_tooltip"
        }
    })];
    let edit_action = api
        .form_action(ctx, "i18n:action_edit", move |act_ctx, act_api, form_ctx| {
            let new_content = form_ctx
                .values
                .get("content")
                .cloned()
                .unwrap_or_default();
            if new_content.is_empty() || new_content == orig_content {
                return;
            }
            match update_memo(act_ctx, act_api, &edit_host, &edit_token, &edit_name, &new_content) {
                Ok(()) => {
                    let msg = format!(
                        "{} ✓",
                        translate_or(act_ctx, act_api, "action_edit", "Edit")
                    );
                    let _ = act_api.show_toast_msg(act_ctx, ShowToastMsgOption::new(msg));
                    act_api.refresh_query(act_ctx, RefreshQueryParam::default().preserve_selected_index(true));
                }
                Err(err) => {
                    let _ = act_api.show_toast_msg(act_ctx, ShowToastMsgOption::new(err));
                }
            }
        })
        .with_icon(WoxImage::svg(EDIT_ICON_SVG))
        .with_form(edit_form);

    let del_host = host.to_string();
    let del_token = token.to_string();
    let del_name = memo.name.clone();
    let delete_action = api
        .action(ctx, "i18n:action_delete", move |act_ctx, act_api, _| {
            match delete_memo(act_ctx, act_api, &del_host, &del_token, &del_name) {
                Ok(()) => {
                    let msg = format!(
                        "{} ✓",
                        translate_or(act_ctx, act_api, "action_delete", "Delete")
                    );
                    let _ = act_api.show_toast_msg(act_ctx, ShowToastMsgOption::new(msg));
                    act_api.refresh_query(act_ctx, RefreshQueryParam::default().preserve_selected_index(true));
                }
                Err(err) => {
                    act_api.log(act_ctx, LogLevel::Error, err);
                }
            }
        })
        .with_icon(WoxImage::svg(DELETE_ICON_SVG))
        .with_prevent_hide(true);

    let mut tails = Vec::new();
    if !time_str.is_empty() {
        tails.push(QueryResultTail::text(time_str));
    }

    let restore_data = HashMap::from([
        ("name".to_string(), memo.name.clone()),
        ("url".to_string(), open_url),
        ("content".to_string(), memo.content.clone()),
    ]);

    let mut result = QueryResult::new(title)
        .with_icon(plugin_icon())
        .with_score(100 - index as i64)
        .with_tails(tails)
        .with_preview(preview)
        .with_actions(vec![open_action, copy_action, edit_action, delete_action]);

    if !memo.name.is_empty() {
        result = result
            .with_identity_key(format!("memos:{}", memo.name))
            .with_restore(QueryResultRestore::new().with_data(restore_data));
    }

    result
}

#[derive(Default)]
pub struct MemosPlugin;

impl WoxPlugin for MemosPlugin {
    fn init(&mut self, _ctx: &Context, _api: &WoxApi, _params: InitParams) -> PluginResult<()> {
        Ok(())
    }

    fn query(&mut self, ctx: &Context, api: &WoxApi, query: Query) -> PluginResult<QueryResponse> {
        let host = normalize_host(&api.get_setting(ctx, "host"));
        let token = api.get_setting(ctx, "token").trim().to_string();

        if host.is_empty() || token.is_empty() {
            return Ok(QueryResponse::from_results(vec![QueryResult::new(
                "i18n:unconfigured_title",
            )
            .with_subtitle("i18n:unconfigured_subtitle")
            .with_icon(plugin_icon())]));
        }

        if query.command == "create" {
            let content = query.search.trim();
            if content.is_empty() {
                return Ok(QueryResponse::default());
            }
            return Ok(QueryResponse::from_results(vec![build_create_result(
                ctx, api, &host, &token, content, true,
            )]));
        }

        if query.search.trim().is_empty() {
            match list_memos(ctx, api, &host, &token, 1, 20) {
                Ok(memos) if memos.is_empty() => {
                    return Ok(QueryResponse::from_results(vec![QueryResult::new(
                        "i18n:no_memos",
                    )
                    .with_subtitle("i18n:no_memos_subtitle")
                    .with_icon(plugin_icon())
                    .with_score(100)]));
                }
                Ok(memos) => {
                    let results = memos
                        .iter()
                        .enumerate()
                        .map(|(i, m)| build_memo_result(ctx, api, m, i, &host, &token))
                        .collect();
                    return Ok(QueryResponse::from_results(results));
                }
                Err(MemosError::PermissionDenied(blocked)) => {
                    return Ok(QueryResponse::from_results(vec![build_permission_result(
                        ctx, api, &blocked,
                    )]));
                }
                Err(MemosError::Other(err)) => {
                    return Ok(QueryResponse::from_results(vec![QueryResult::new(
                        "i18n:loading_failed",
                    )
                    .with_subtitle(err)
                    .with_icon(WoxImage::emoji("⚠️"))
                    .with_score(100)]));
                }
            }
        }

        let needle = query.search.trim();
        let needle_lower = needle.to_lowercase();
        match list_memos(ctx, api, &host, &token, 1, 100) {
            Ok(memos) => {
                let filtered: Vec<&Memo> = memos
                    .iter()
                    .filter(|m| m.content.to_lowercase().contains(&needle_lower))
                    .collect();
                if filtered.is_empty() {
                    return Ok(QueryResponse::from_results(vec![build_create_result(
                        ctx, api, &host, &token, needle, false,
                    )]));
                }
                let results = filtered
                    .iter()
                    .enumerate()
                    .map(|(i, m)| build_memo_result(ctx, api, m, i, &host, &token))
                    .collect();
                Ok(QueryResponse::from_results(results))
            }
            Err(MemosError::PermissionDenied(blocked)) => {
                Ok(QueryResponse::from_results(vec![build_permission_result(
                    ctx, api, &blocked,
                )]))
            }
            Err(MemosError::Other(err)) => Ok(QueryResponse::from_results(vec![QueryResult::new(
                "i18n:search_failed",
            )
            .with_subtitle(err)
            .with_icon(WoxImage::emoji("⚠️"))
            .with_score(100)])),
        }
    }

    fn restore_query_result(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        request: RestoreQueryResultRequest,
    ) -> PluginResult<Option<QueryResult>> {
        let url = request.data.get("url").cloned().unwrap_or_default();
        let content = request.data.get("content").cloned().unwrap_or_default();
        if url.is_empty() && content.is_empty() {
            return Ok(None);
        }

        let mut actions = Vec::new();
        if !url.is_empty() {
            let url_clone = url.clone();
            actions.push(
                api.action(ctx, "i18n:action_open", move |act_ctx, act_api, _| {
                    let _ = act_api.open_url(act_ctx, OpenUrlOption::new(&url_clone));
                })
                .with_icon(WoxImage::svg(OPEN_ICON_SVG))
                .with_default(true),
            );
        }
        if !content.is_empty() {
            let content_clone = content.clone();
            actions.push(
                api.action(ctx, "i18n:action_copy", move |act_ctx, act_api, _| {
                    act_api.copy(act_ctx, CopyParams::text(&content_clone));
                })
                .with_icon(WoxImage::svg(COPY_ICON_SVG)),
            );
        }

        Ok(Some(
            QueryResult::new(request.title)
                .with_subtitle(request.sub_title)
                .with_icon(plugin_icon())
                .with_identity_key(request.identity_key)
                .with_restore(QueryResultRestore::new().with_data(request.data))
                .with_actions(actions),
        ))
    }

    fn get_widget_snapshots(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        option: GetWidgetSnapshotsOption,
    ) -> PluginResult<GetWidgetSnapshotsResult> {
        widget::snapshots(ctx, api, option)
    }

    fn run_widget_action(
        &mut self,
        ctx: &Context,
        api: &WoxApi,
        option: RunWidgetActionOption,
    ) -> PluginResult<RunWidgetActionResult> {
        widget::widget_action(ctx, api, option)
    }
}

export_wox_plugin!(MemosPlugin);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_strips_english_and_chinese_tags() {
        let content = "Hello #work world #笔记_1 #work again";
        assert_eq!(extract_tags(content), vec!["work", "笔记_1"]);
        assert_eq!(remove_tags(content), "Hello world again");
    }

    #[test]
    fn parses_memos_list_variants() {
        let wrapped = r#"{"memos":[{"name":"memos/1","content":"test #a"}]}"#;
        let parsed = parse_memos_list(wrapped).expect("wrapped memos");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "memos/1");

        let bare = r#"[{"name":"memos/2","content":"hi"}]"#;
        let parsed2 = parse_memos_list(bare).expect("bare array");
        assert_eq!(parsed2.len(), 1);
        assert_eq!(parsed2[0].name, "memos/2");
    }

    #[test]
    fn builds_attachment_urls_and_truncates_utf8_safely() {
        let att = Attachment {
            name: "resources/42".to_string(),
            filename: "my pic.png".to_string(),
            mime_type: "image/png".to_string(),
            external_link: String::new(),
        };
        assert_eq!(
            attachment_url("https://demo.usememos.com/", &att),
            "https://demo.usememos.com/file/resources/42/my%20pic.png"
        );
        assert_eq!(truncate_chars("一二三四五六七八九十十一十二", 8), "一二三四五...");
    }
}
