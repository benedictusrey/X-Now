// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

const DEFAULT_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub fn system_curl_bin() -> String {
    #[cfg(windows)]
    {
        let root = env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        return format!("{root}\\System32\\curl.exe");
    }
    #[cfg(not(windows))]
    {
        let sys_curl = Path::new("/usr/bin/curl");
        if sys_curl.is_file() {
            return sys_curl.to_string_lossy().into_owned();
        }
        "curl".to_string()
    }
}

pub fn is_windows_reserved_stem(raw: &str) -> bool {
    let base = raw.split('.').next().unwrap_or(raw).trim();
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VideoFormat {
    pub id: String,
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub ext: String,
    /// Expected file size, from X's bitrate and duration.
    #[serde(default)]
    pub approx_bytes: Option<u64>,
    pub video_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaItemSpec {
    pub index: usize,
    pub kind: String,
    pub thumbnail_url: Option<String>,
    pub formats: Vec<VideoFormat>,
    /// Why `formats` is empty, in words for the user.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedPost {
    pub tweet_id: String,
    pub username: String,
    pub display_name: String,
    pub post_url: String,
    pub created_at: String,
    pub text: String,
    pub ffmpeg_available: bool,
    pub items: Vec<MediaItemSpec>,
    /// The item the user pointed at: `/photo/2` in the link, or a right-clicked picture.
    #[serde(default)]
    pub selected_item: usize,
    /// Base name of every file saved from this post.
    #[serde(default)]
    pub file_stem: String,
    /// Something the user should know, such as "no media in this post".
    #[serde(default)]
    pub notice: Option<String>,
}

/// What X's answer says about one post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(InspectedPost),
    NoMedia(InspectedPost),
    /// X refuses to show the post; the text says why.
    Unavailable(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadOutcome {
    pub saved_paths: Vec<String>,
    pub text_path: Option<String>,
    pub metadata_path: Option<String>,
    pub subfolder: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDownloadOpen {
    pub url: String,
    pub payload_json: Option<String>,
    #[serde(default)]
    pub item_hint: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
}

pub fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && !trimmed.contains(['\r', '\n', '\0'])
}

pub fn is_x_media_url(url: &str) -> bool {
    let Some(rest) = url.trim().strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "x.com"
        || host == "twitter.com"
        || host.ends_with(".twimg.com")
        || host.ends_with(".x.com")
        || host.ends_with(".twitter.com")
}

fn sanitize_media_url(raw: &str) -> Option<String> {
    let cleaned = raw.trim().replace("&amp;", "&");
    if !is_safe_http_url(&cleaned) || !is_x_media_url(&cleaned) {
        return None;
    }
    if cleaned.contains("twimg.com/static/") || cleaned.contains("abs.twimg.com/") {
        return None;
    }
    Some(cleaned)
}

/// A pasted X link, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostLink {
    pub id: String,
    pub username: Option<String>,
    /// Zero-based item from `/photo/2` or `/video/1`.
    pub item: Option<usize>,
}

/// X itself, and the sites that mirror its links under the same paths.
fn is_post_host(host: &str) -> bool {
    [
        "x.com",
        "twitter.com",
        "fxtwitter.com",
        "vxtwitter.com",
        "fixupx.com",
        "fixvx.com",
        "nitter.net",
        "xcancel.com",
    ]
    .iter()
    .any(|known| host == *known || host.ends_with(&format!(".{known}")))
}

/// Finds an X post in whatever was pasted: a full link, a link without
/// `https://`, a link inside a sentence, or a bare post number.
pub fn parse_post_link(input: &str) -> Option<PostLink> {
    let is_id = |text: &str| (1..=24).contains(&text.len());
    let whole = input.trim();
    if whole.len() >= 5 && is_id(whole) && whole.bytes().all(|b| b.is_ascii_digit()) {
        return Some(PostLink {
            id: whole.to_string(),
            username: None,
            item: None,
        });
    }
    whole.split_whitespace().find_map(|word| {
        let word = word.trim_matches(|c: char| "<>()[]{}\"'“”".contains(c));
        let bare = word.split_once("://").map_or(word, |(_, rest)| rest);
        let path = bare.split(['?', '#']).next()?;
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        if !is_post_host(&parts.next()?.to_ascii_lowercase()) {
            return None;
        }
        let parts: Vec<&str> = parts.collect();
        let at = parts
            .iter()
            .position(|part| matches!(*part, "status" | "statuses" | "article"))?;
        // Stops at the first non-digit, so a full stop after the link is ignored.
        let id: String = parts
            .get(at + 1)?
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        is_id(&id).then(|| PostLink {
            id,
            username: (at == 1 && parts[0] != "i").then(|| parts[0].to_string()),
            item: parts
                .get(at + 2)
                .filter(|part| matches!(**part, "photo" | "video"))
                .and_then(|_| parts.get(at + 3)?.parse::<usize>().ok()?.checked_sub(1)),
        })
    })
}

/// The part of an X media address that stays the same across sizes, so a
/// thumbnail on the page can be matched to its item.
pub fn media_key(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let mut parts = path.split('/');
    parts.find(|part| {
        matches!(
            *part,
            "media"
                | "ext_tw_video"
                | "ext_tw_video_thumb"
                | "amplify_video"
                | "amplify_video_thumb"
                | "tweet_video"
                | "tweet_video_thumb"
        )
    })?;
    let key = parts.next()?.split(['.', ':']).next()?;
    (!key.is_empty()).then(|| key.to_string())
}

/// The item whose picture or video `hint` shows.
pub fn item_for_hint(items: &[MediaItemSpec], hint: &str) -> Option<usize> {
    let key = media_key(hint)?;
    items.iter().position(|item| {
        item.thumbnail_url
            .iter()
            .chain(item.formats.iter().map(|format| &format.video_url))
            .any(|url| media_key(url).as_deref() == Some(key.as_str()))
    })
}

fn parse_dimensions_from_url(url: &str) -> (u32, u32) {
    for seg in url.split(['/', '?']) {
        if let Some((w_str, h_str)) = seg.split_once('x') {
            if let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) {
                if (64..=8192).contains(&w) && (64..=8192).contains(&h) {
                    return (w, h);
                }
            }
        }
    }
    (0, 0)
}

fn push_unique_format(list: &mut Vec<VideoFormat>, candidate: VideoFormat) {
    let dup = list
        .iter()
        .any(|existing| existing.video_url == candidate.video_url && existing.ext == candidate.ext);
    if !dup {
        list.push(candidate);
    }
}

/// Sizes X serves for one picture. It keeps the original only in the format it
/// was posted in (`name=orig` in another format answers 404), but converts at up
/// to 4096 pixels.
fn image_formats(raw_url: &str, width: u32, height: u32) -> Vec<VideoFormat> {
    let Some(clean) = sanitize_media_url(raw_url) else {
        return Vec::new();
    };
    let format = |id: &str, label: &str, ext: &str, (width, height), url: String| VideoFormat {
        id: id.to_string(),
        label: label.to_string(),
        width,
        height,
        bandwidth: 0,
        ext: ext.to_string(),
        approx_bytes: None,
        video_url: url,
    };
    let path = clean.split('?').next().unwrap_or(&clean);
    let query_format = clean
        .split(['?', '&'])
        .find_map(|part| part.strip_prefix("format="));
    let (base, path_ext) = match path.rsplit_once('.') {
        Some((base, ext)) if matches!(ext, "jpg" | "jpeg" | "png" | "webp") => (base, Some(ext)),
        _ => (path, None),
    };
    let source = match query_format.or(path_ext) {
        Some("png") => "png",
        _ => "jpg",
    };
    let size = (width, height);
    if !path.contains("/media/") {
        return vec![format(
            "img-direct",
            "Original",
            source,
            size,
            clean.clone(),
        )];
    }
    let at = |ext: &str, name: &str| format!("{base}?format={ext}&name={name}");
    // X shrinks to the named limit and never enlarges.
    let within = |limit: f64| {
        let shrink = (limit / f64::from(width.max(height).max(1))).min(1.0);
        let scaled = |side: u32| (f64::from(side) * shrink).round() as u32;
        (scaled(width), scaled(height))
    };
    let full = within(4096.0);
    let large = |ext: &str| {
        format(
            &format!("img-{ext}-large"),
            &format!("Large {}", ext.to_ascii_uppercase()),
            ext,
            within(2048.0),
            at(ext, "large"),
        )
    };
    let mut formats = Vec::new();
    if source == "png" {
        formats.push(format(
            "img-png-orig",
            "Original PNG",
            "png",
            size,
            at("png", "orig"),
        ));
        formats.push(format(
            "img-jpg-full",
            "Full-size JPG",
            "jpg",
            full,
            at("jpg", "4096x4096"),
        ));
    } else {
        formats.push(format(
            "img-jpg-orig",
            "Original JPG",
            "jpg",
            size,
            at("jpg", "orig"),
        ));
        formats.push(format(
            "img-png-full",
            "Full-size PNG",
            "png",
            full,
            at("png", "4096x4096"),
        ));
    }
    formats.push(large("jpg"));
    formats.push(large("png"));
    formats
}

/// One entry of X's media list, in the old or the new shape.
fn parse_media_entry(entry: &Value, index: usize, has_ffmpeg: bool) -> Option<MediaItemSpec> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let side = |key: &str| {
        entry
            .pointer(&format!("/original_info/{key}"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32
    };
    let (full_w, full_h) = (side("width"), side("height"));
    let thumbnail_url = text("media_url_https")
        .or_else(|| text("media_url"))
        .and_then(sanitize_media_url);
    let Some(info) = entry.get("video_info") else {
        let url = thumbnail_url?;
        return Some(MediaItemSpec {
            index,
            kind: "image".to_string(),
            formats: image_formats(&url, full_w, full_h),
            thumbnail_url: Some(url),
            note: None,
        });
    };

    let is_gif = text("type") == Some("animated_gif");
    let seconds = info
        .get("duration_millis")
        .and_then(Value::as_u64)
        .unwrap_or(0) as f64
        / 1000.0;
    let mut formats: Vec<VideoFormat> = Vec::new();
    let mut playlist = None;
    for (n, variant) in info
        .get("variants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(url) = variant
            .get("url")
            .and_then(Value::as_str)
            .and_then(sanitize_media_url)
        else {
            continue;
        };
        if url.contains(".m3u8") {
            playlist = playlist.or(Some(url));
            continue;
        }
        if !url.contains(".mp4") {
            continue;
        }
        let (width, height) = match parse_dimensions_from_url(&url) {
            (0, 0) => (full_w, full_h),
            size => size,
        };
        let bandwidth = variant.get("bitrate").and_then(Value::as_u64).unwrap_or(0);
        let short_side = width.min(height);
        push_unique_format(
            &mut formats,
            VideoFormat {
                id: format!("mp4-{n}"),
                label: if is_gif {
                    "MP4 loop".to_string()
                } else if short_side > 0 {
                    format!("{short_side}p")
                } else {
                    "MP4".to_string()
                },
                width,
                height,
                bandwidth,
                ext: "mp4".to_string(),
                approx_bytes: Some((bandwidth as f64 * seconds / 8.0) as u64).filter(|n| *n > 0),
                video_url: url,
            },
        );
    }
    formats.sort_by_key(|f| {
        std::cmp::Reverse((u64::from(f.width) * u64::from(f.height), f.bandwidth))
    });

    if is_gif && has_ffmpeg {
        if let Some(best) = formats.first().cloned() {
            formats.insert(
                0,
                VideoFormat {
                    id: "gif-convert".to_string(),
                    label: "GIF".to_string(),
                    ext: "gif".to_string(),
                    approx_bytes: None,
                    ..best
                },
            );
        }
    }
    let mut note = None;
    if formats.is_empty() {
        match playlist {
            Some(url) if has_ffmpeg => formats.push(VideoFormat {
                id: "hls".to_string(),
                label: "Best quality".to_string(),
                width: full_w,
                height: full_h,
                bandwidth: 0,
                ext: "mp4".to_string(),
                approx_bytes: None,
                video_url: url,
            }),
            Some(_) => {
                note = Some("X offers this video only as a stream. Install FFmpeg to save it.")
            }
            None => note = Some("X does not offer a file for this video."),
        }
    }
    Some(MediaItemSpec {
        index,
        kind: if is_gif { "gif" } else { "video" }.to_string(),
        thumbnail_url,
        formats,
        note: note.map(str::to_string),
    })
}

/// The object itself, or the post inside X's "limited visibility" wrapper.
fn unwrap_tweet(result: &Value) -> &Value {
    result.get("tweet").unwrap_or(result)
}

fn tweet_id_of(node: &Value) -> Option<&str> {
    ["/rest_id", "/legacy/id_str", "/id_str"]
        .iter()
        .find_map(|path| node.pointer(path)?.as_str())
}

/// The post with this id anywhere in X's answer. Only that post: a reply or a
/// recommended post is never taken for the one that was asked for.
fn find_tweet<'a>(root: &'a Value, id: &str) -> Option<&'a Value> {
    let mut stack = vec![root];
    while let Some(value) = stack.pop() {
        let has_content = [
            "/details",
            "/legacy/full_text",
            "/legacy/id_str",
            "/media_entities2",
            "/mediaDetails",
            "/text",
        ]
        .iter()
        .any(|path| value.pointer(path).is_some());
        if has_content && tweet_id_of(value) == Some(id) {
            return Some(value);
        }
        match value {
            Value::Array(items) => stack.extend(items.iter().rev()),
            Value::Object(map) => stack.extend(map.values()),
            _ => {}
        }
    }
    None
}

fn collect_images(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                match child.as_str() {
                    Some(url) if key == "original_img_url" => found.push(url.to_string()),
                    _ => collect_images(child, found),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_images(item, found)),
        _ => {}
    }
}

/// Media of one post, without the posts it quotes: its own attachments, else
/// the pictures of its article, else what its link card shows.
fn own_media(node: &Value) -> Vec<Value> {
    let attached = [
        "/media_entities2",
        "/mediaDetails",
        "/legacy/extended_entities/media",
        "/extended_entities/media",
        "/legacy/entities/media",
        "/entities/media",
    ]
    .iter()
    .filter_map(|path| node.pointer(path)?.as_array())
    .find(|list| list.iter().any(|m| m.get("media_url_https").is_some()));
    if let Some(list) = attached {
        return list.clone();
    }
    let photo = |url: &str| serde_json::json!({ "type": "photo", "media_url_https": url });
    if let Some(article) = node.get("article") {
        let mut urls = Vec::new();
        collect_images(article, &mut urls);
        urls.dedup();
        if !urls.is_empty() {
            return urls.iter().map(|url| photo(url)).collect();
        }
    }
    let Some(bindings) = node
        .pointer("/card/legacy/binding_values")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let binding = |key: &str, path: &str| {
        bindings
            .iter()
            .find(|b| b.get("key").and_then(Value::as_str) == Some(key))
            .and_then(|b| b.pointer(path)?.as_str())
    };
    // Promoted videos and carousels keep their media in JSON inside the card.
    let inside_card = binding("unified_card", "/value/string_value")
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|card| {
            Some(
                card.get("media_entities")?
                    .as_object()?
                    .values()
                    .cloned()
                    .collect(),
            )
        });
    inside_card.unwrap_or_else(|| {
        [
            "photo_image_full_size_original",
            "player_image_original",
            "thumbnail_image_original",
            "broadcast_thumbnail_original",
        ]
        .iter()
        .find_map(|key| binding(key, "/value/image_value/url"))
        .map(photo)
        .into_iter()
        .collect()
    })
}

fn build_post(node: &Value, id: &str, has_ffmpeg: bool) -> InspectedPost {
    let first = |paths: &[&str]| {
        paths
            .iter()
            .find_map(|path| node.pointer(path)?.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let username = first(&[
        "/core/user_results/result/core/screen_name",
        "/core/user_results/result/legacy/screen_name",
        "/user/screen_name",
    ]);
    let created_at = node
        .pointer("/details/created_at_ms")
        .and_then(Value::as_u64)
        .map(|ms| iso_utc(ms / 1000))
        .unwrap_or_else(|| first(&["/legacy/created_at", "/created_at"]));

    let mut media = own_media(node);
    // A quoted or reposted post is part of what the user sees, so its media
    // follows the post's own.
    for key in [
        "quoted_tweet_results",
        "quoted_status_result",
        "retweeted_status_result",
    ] {
        if let Some(inner) = node
            .get(key)
            .or_else(|| node.pointer(&format!("/legacy/{key}")))
            .and_then(|found| found.get("result"))
        {
            media.extend(own_media(unwrap_tweet(inner)));
        }
    }
    let mut items: Vec<MediaItemSpec> = Vec::new();
    for entry in &media {
        let Some(item) = parse_media_entry(entry, items.len(), has_ffmpeg) else {
            continue;
        };
        if item.thumbnail_url.is_none()
            || items
                .iter()
                .all(|seen| seen.thumbnail_url != item.thumbnail_url)
        {
            items.push(item);
        }
    }
    let is_broadcast = node
        .pointer("/card/legacy/name")
        .and_then(Value::as_str)
        .is_some_and(|name| name.contains("broadcast") || name.contains("audiospace"))
        || node
            .pointer("/card/legacy/binding_values")
            .is_some_and(|b| {
                b.as_array()
                    .into_iter()
                    .flatten()
                    .any(|b| b.get("key").and_then(Value::as_str) == Some("broadcast_url"))
            });
    let notice = if is_broadcast {
        Some("X does not offer live broadcasts as files. Only the cover picture can be saved.")
    } else if items.is_empty() {
        Some("This post has no photo, video or GIF. You can still save its text.")
    } else {
        None
    };
    InspectedPost {
        tweet_id: id.to_string(),
        post_url: canonical_post_url(&username, id),
        username,
        display_name: first(&[
            "/core/user_results/result/core/name",
            "/core/user_results/result/legacy/name",
            "/user/name",
        ]),
        created_at,
        // X escapes these three in post text, and only these.
        text: first(&[
            "/note_tweet/note_tweet_results/result/text",
            "/details/full_text",
            "/legacy/full_text",
            "/text",
        ])
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&"),
        ffmpeg_available: has_ffmpeg,
        items,
        selected_item: 0,
        file_stem: String::new(),
        notice: notice.map(str::to_string),
    }
}

fn canonical_post_url(username: &str, tweet_id: &str) -> String {
    let user = if username.is_empty() { "i" } else { username };
    format!("https://x.com/{user}/status/{tweet_id}")
}

/// Reads one post out of an answer from X. `None` when the answer is about
/// something else.
pub fn extract_post(raw: &str, id: &str, has_ffmpeg: bool) -> Option<Lookup> {
    let root: Value = serde_json::from_str(raw.trim()).ok()?;
    if let Some(node) = find_tweet(&root, id) {
        let post = build_post(node, id, has_ffmpeg);
        return Some(if post.items.is_empty() {
            Lookup::NoMedia(post)
        } else {
            Lookup::Found(post)
        });
    }
    let answer = root
        .pointer("/data/tweet_result_by_rest_id")
        .or_else(|| root.pointer("/data/tweetResult"))?;
    let reason = answer
        .pointer("/result/reason")
        .and_then(Value::as_str)
        .unwrap_or("");
    Some(Lookup::Unavailable(
        if reason.contains("Nsfw") {
            "X shows this post only to signed-in adults. Sign in to X in the main window, then try again."
        } else if reason.contains("Protected") {
            "This account is private. X shows its posts only to approved followers."
        } else {
            "X does not show this post. It may be deleted, private or age-restricted."
        }
        .to_string(),
    ))
}

/// What the page script could read off the screen, used when X itself does not
/// answer. It has the same fields as `x-tools.js` sends.
pub fn post_from_page(raw: &str, has_ffmpeg: bool) -> Option<InspectedPost> {
    let seed: Value = serde_json::from_str(raw.trim()).ok()?;
    let text = |key: &str| seed.get(key).and_then(Value::as_str).unwrap_or("").trim();
    let id = text("tweetId");
    let mut items = Vec::new();
    for item in seed.get("items")?.as_array()? {
        let urls: Vec<&str> = item
            .get("urls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let thumbnail = item.get("thumbnailUrl").and_then(Value::as_str);
        let entry = if item.get("kind").and_then(Value::as_str) == Some("video") {
            let is_gif = urls.iter().any(|url| url.contains("/tweet_video/"));
            serde_json::json!({
                "type": if is_gif { "animated_gif" } else { "video" },
                "media_url_https": thumbnail,
                "video_info": {
                    "variants": urls.iter().map(|url| serde_json::json!({ "url": url })).collect::<Vec<_>>()
                }
            })
        } else {
            serde_json::json!({ "media_url_https": urls.first().copied().or(thumbnail) })
        };
        items.extend(parse_media_entry(&entry, items.len(), has_ffmpeg));
    }
    // A streaming video has no address on the page. That is nothing to offer.
    let usable = items
        .iter()
        .any(|item: &MediaItemSpec| !item.formats.is_empty());
    usable.then(|| InspectedPost {
        tweet_id: id.to_string(),
        username: text("username").to_string(),
        display_name: String::new(),
        post_url: canonical_post_url(text("username"), id),
        created_at: text("createdAt").to_string(),
        text: text("text").to_string(),
        ffmpeg_available: has_ffmpeg,
        items,
        selected_item: 0,
        file_stem: String::new(),
        notice: None,
    })
}

fn find_ffmpeg_in_paths_and_candidates(
    path_var: Option<&OsStr>,
    candidates: &[PathBuf],
) -> Option<PathBuf> {
    let names = if cfg!(windows) {
        &["ffmpeg.exe", "ffmpeg"][..]
    } else {
        &["ffmpeg"][..]
    };
    if let Some(paths) = path_var {
        for dir in env::split_paths(paths) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    candidates.iter().find(|c| c.is_file()).cloned()
}

pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    let extra = {
        let mut list = vec![PathBuf::from(r"C:\ProgramData\chocolatey\bin\ffmpeg.exe")];
        if let Ok(local_app) = env::var("LOCALAPPDATA") {
            list.push(PathBuf::from(local_app).join(r"Microsoft\WinGet\Links\ffmpeg.exe"));
        }
        if let Ok(profile) = env::var("USERPROFILE") {
            list.push(PathBuf::from(profile).join(r"scoop\shims\ffmpeg.exe"));
        }
        list
    };
    #[cfg(not(windows))]
    let extra = vec![
        PathBuf::from("/opt/homebrew/bin/ffmpeg"),
        PathBuf::from("/usr/local/bin/ffmpeg"),
        PathBuf::from("/opt/local/bin/ffmpeg"),
        PathBuf::from("/usr/bin/ffmpeg"),
    ];
    find_ffmpeg_in_paths_and_candidates(env::var_os("PATH").as_deref(), &extra)
}

pub fn unique_temp_media_path(tag: &str, ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    env::temp_dir().join(format!("xnow-{tag}-{ts}-{seq}.{ext}"))
}

/// Runs FFmpeg into a `.part` file and renames it when the result is complete,
/// so a failed run never leaves a broken file under the final name.
fn run_ffmpeg(
    ffmpeg: &Path,
    what: &str,
    out: &Path,
    args: impl FnOnce(&mut Command),
) -> Result<(), String> {
    let ext = out.extension().and_then(OsStr::to_str).unwrap_or("tmp");
    let part = out.with_extension(format!("part.{ext}"));
    let mut cmd = Command::new(ffmpeg);
    apply_no_window(&mut cmd);
    cmd.args(["-y", "-nostdin"]);
    args(&mut cmd);
    let result = cmd
        .arg(&part)
        .output()
        .map_err(|error| format!("FFmpeg could not start: {error}"))
        .and_then(|output| {
            let written = fs::metadata(&part).is_ok_and(|meta| meta.len() > 0);
            if output.status.success() && written {
                return fs::rename(&part, out).map_err(|error| error.to_string());
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            let reason = stderr.lines().next_back().unwrap_or("no reason given");
            Err(format!("FFmpeg could not {what}: {reason}"))
        });
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

pub fn extract_audio_aac_m4a_ffmpeg(ffmpeg: &Path, input: &Path, out: &Path) -> Result<(), String> {
    run_ffmpeg(ffmpeg, "save the sound", out, |cmd| {
        cmd.args(["-fflags", "+genpts", "-i"]).arg(input).args([
            "-vn",
            "-sn",
            "-dn",
            "-map",
            "0:a:0",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-ac",
            "2",
            "-ar",
            "44100",
            "-movflags",
            "+faststart",
        ]);
    })
}

pub fn convert_image_ffmpeg(ffmpeg: &Path, input: &Path, out: &Path) -> Result<(), String> {
    run_ffmpeg(ffmpeg, "convert the picture", out, |cmd| {
        cmd.arg("-i").arg(input).args(["-frames:v", "1"]);
        if out.extension().is_some_and(|ext| ext == "jpg") {
            cmd.args(["-q:v", "1"]);
        }
    })
}

/// Keeps the size and frame timing of the source, with a full 256-colour palette.
pub fn convert_mp4_to_gif_ffmpeg(ffmpeg: &Path, input: &Path, out: &Path) -> Result<(), String> {
    run_ffmpeg(ffmpeg, "make the GIF", out, |cmd| {
        cmd.arg("-i").arg(input).args([
            "-vf",
            "split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=floyd_steinberg",
            "-loop",
            "0",
        ]);
    })
}

pub fn download_hls_to_mp4_ffmpeg(ffmpeg: &Path, url: &str, out: &Path) -> Result<(), String> {
    if !is_x_media_url(url) {
        return Err("This video is not hosted by X.".to_string());
    }
    run_ffmpeg(ffmpeg, "save the stream", out, |cmd| {
        cmd.args(["-rw_timeout", "30000000", "-user_agent", DEFAULT_UA])
            .args(["-referer", "https://x.com/", "-i", url])
            .args(["-c", "copy", "-bsf:a", "aac_adtstoasc"])
            .args(["-movflags", "+faststart"]);
    })
}

/// `2023-12-07T18:09:33Z` from Unix seconds.
fn iso_utc(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn parse_created_date_digits(created_at: &str) -> Option<String> {
    let trimmed = created_at.trim();
    if trimmed.is_empty() {
        return None;
    }
    // ISO 8601: YYYY-MM-DD...
    let digits: String = trimmed
        .chars()
        .take(10)
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.len() == 8 {
        return Some(digits);
    }
    // Twitter legacy RFC 2822: "Wed Oct 10 20:19:24 +0000 2018"
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() == 6 {
        let month = match parts[1] {
            "Jan" => "01",
            "Feb" => "02",
            "Mar" => "03",
            "Apr" => "04",
            "May" => "05",
            "Jun" => "06",
            "Jul" => "07",
            "Aug" => "08",
            "Sep" => "09",
            "Oct" => "10",
            "Nov" => "11",
            "Dec" => "12",
            _ => return None,
        };
        let day: u32 = parts[2].parse().ok()?;
        let year: u32 = parts[5].parse().ok()?;
        return Some(format!("{year:04}{month}{day:02}"));
    }
    None
}

pub fn build_source_filename_stem(username: &str, created_at: &str, tweet_id: &str) -> String {
    let cleaned_user: String = username
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let user_part = cleaned_user.trim_matches(|c| c == '.' || c == '_');
    let user = if user_part.is_empty() {
        "x_post"
    } else {
        user_part
    };
    let mut user_capped: String = user.chars().take(36).collect();
    if is_windows_reserved_stem(&user_capped) {
        user_capped = format!("_{user_capped}");
    }

    // An unknown date is left out; today's date would be wrong.
    let date_part = parse_created_date_digits(created_at)
        .map(|date| format!("-{date}"))
        .unwrap_or_default();

    let id_part: String = tweet_id
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(22)
        .collect();
    if id_part.is_empty() {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("{user_capped}{date_part}-{seq}")
    } else {
        format!("{user_capped}{date_part}-{id_part}")
    }
}

pub fn format_post_document(post: &InspectedPost) -> String {
    let mut lines = Vec::new();
    if !post.username.trim().is_empty() {
        if post.display_name.trim().is_empty() {
            lines.push(format!("Author: @{}", post.username.trim()));
        } else {
            lines.push(format!(
                "Author: {} (@{})",
                post.display_name.trim(),
                post.username.trim()
            ));
        }
    }
    if !post.post_url.trim().is_empty() {
        lines.push(format!("URL: {}", post.post_url.trim()));
    }
    if !post.created_at.trim().is_empty() {
        lines.push(format!("Date: {}", post.created_at.trim()));
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    let body = post.text.trim();
    lines.push(if body.is_empty() {
        "(No post text available)".to_string()
    } else {
        body.to_string()
    });
    lines.join("\n")
}

pub fn build_metadata_json(post: &InspectedPost) -> Result<String, String> {
    let payload = serde_json::json!({
        "tweetId": post.tweet_id,
        "username": post.username,
        "displayName": post.display_name,
        "postUrl": post.post_url,
        "createdAt": post.created_at,
        "text": post.text,
        "mediaCount": post.items.len(),
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

/// File size from the headers curl saved. After a redirect, the last one counts.
fn content_length(headers: &str) -> Option<u64> {
    headers.lines().rev().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse().ok())?
    })
}

/// Words for the curl exit codes people actually meet.
fn curl_error(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(6 | 7) => "Could not reach X. Check your internet connection.".to_string(),
        Some(22) if stderr.contains("404") => "X no longer has this file.".to_string(),
        Some(22) => format!("X refused the download ({}).", stderr.trim()),
        Some(23) => "The file could not be written. Check the free space on your disk.".to_string(),
        Some(28) => "The download stopped: no data arrived for 30 seconds.".to_string(),
        _ => format!("The download failed ({}).", stderr.trim()),
    }
}

/// Downloads one file from X. The data goes to a `.part` file that takes the
/// final name only when complete. A slow download may take as long as it needs;
/// a stalled one stops after 30 seconds. `progress` gets the bytes so far and
/// the full size, when X says it.
pub fn curl_download_file(
    url: &str,
    referer: &str,
    target_path: &Path,
    progress: &dyn Fn(u64, Option<u64>),
) -> Result<u64, String> {
    if !is_x_media_url(url) || !is_safe_http_url(url) {
        return Err("X did not provide a valid media address.".to_string());
    }
    let mut part = target_path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let headers = unique_temp_media_path("headers", "txt");
    let mut cmd = Command::new(system_curl_bin());
    apply_no_window(&mut cmd);
    cmd.args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--max-redirs", "5", "--retry", "2"])
        .args(["--connect-timeout", "20"])
        .args(["--speed-limit", "1024", "--speed-time", "30"])
        .args(["--user-agent", DEFAULT_UA, "--referer", referer])
        .arg("--dump-header")
        .arg(&headers)
        .arg("--output")
        .arg(&part)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let result = (|| {
        let mut child = cmd
            .spawn()
            .map_err(|error| format!("The download could not start: {error}"))?;
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(150));
            if let Ok(meta) = fs::metadata(&part) {
                let total = fs::read_to_string(&headers).ok();
                progress(meta.len(), total.as_deref().and_then(content_length));
            }
        }
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(curl_error(output.status.code(), &stderr));
        }
        let size = fs::metadata(&part).map_err(|e| e.to_string())?.len();
        if size == 0 {
            return Err("X sent an empty file.".to_string());
        }
        fs::rename(&part, target_path).map_err(|e| e.to_string())?;
        Ok(size)
    })();
    let _ = fs::remove_file(&headers);
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: &str = include_str!("../tests-data/post-video.json");
    const PHOTO: &str = include_str!("../tests-data/post-photo.json");
    const QUOTE: &str = include_str!("../tests-data/post-quote.json");
    const TEXT: &str = include_str!("../tests-data/post-text.json");
    const MISSING: &str = include_str!("../tests-data/post-missing.json");
    const BROADCAST: &str = include_str!("../tests-data/post-broadcast.json");

    fn found(raw: &str, id: &str) -> InspectedPost {
        match extract_post(raw, id, false) {
            Some(Lookup::Found(post)) => post,
            other => panic!("expected media, got {other:?}"),
        }
    }

    #[test]
    fn finds_the_post_in_whatever_was_pasted() {
        let id = Some("1732824684683784516".to_string());
        for text in [
            "https://x.com/SpaceX/status/1732824684683784516?s=20",
            "x.com/SpaceX/status/1732824684683784516",
            "Look at this https://twitter.com/SpaceX/status/1732824684683784516.",
            "https://mobile.twitter.com/SpaceX/statuses/1732824684683784516",
            "https://x.com/i/web/status/1732824684683784516",
            "https://X.com/SpaceX/article/1732824684683784516",
            "https://www.fixvx.com/SpaceX/status/1732824684683784516",
            "https://nitter.net/SpaceX/status/1732824684683784516#m",
            "(https://x.com/SpaceX/status/1732824684683784516)",
            " 1732824684683784516 ",
        ] {
            assert_eq!(parse_post_link(text).map(|link| link.id), id, "{text}");
        }
        assert_eq!(
            parse_post_link("https://x.com/jack/status/20").map(|link| link.id),
            Some("20".to_string())
        );
        for text in [
            "",
            "https://evil.example/user/status/1234567890123",
            "https://notx.com/user/status/1234567890123",
            "https://x.com/SpaceX",
            "https://x.com/SpaceX/status/",
            "hello 123456",
        ] {
            assert_eq!(parse_post_link(text), None, "{text}");
        }
    }

    #[test]
    fn a_link_names_its_author_and_its_item() {
        let link = parse_post_link("https://x.com/NASA/status/123456/photo/2").unwrap();
        assert_eq!(
            (link.username.as_deref(), link.item),
            (Some("NASA"), Some(1))
        );
        let link = parse_post_link("https://x.com/i/status/123456").unwrap();
        assert_eq!((link.username, link.item), (None, None));
    }

    #[test]
    fn reads_every_quality_of_a_video_from_x_today() {
        let post = found(VIDEO, "1732824684683784516");
        assert_eq!(post.username, "SpaceX");
        assert!(post.text.starts_with("At dawn from the gateway to Mars"));
        assert_eq!(post.created_at, "2023-12-07T18:09:33Z");
        assert_eq!(post.items.len(), 1);
        let item = &post.items[0];
        assert_eq!(item.kind, "video");
        let labels: Vec<&str> = item.formats.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["1080p", "720p", "360p", "270p"]);
        assert_eq!(
            (item.formats[0].width, item.formats[0].height),
            (1920, 1080)
        );
        // 10,368 kbit/s for 114.322 s.
        assert_eq!(item.formats[0].approx_bytes, Some(148_161_312));
    }

    #[test]
    fn reads_a_photo_and_offers_only_addresses_x_serves() {
        let post = found(PHOTO, "2136220373238645168");
        let formats = &post.items[0].formats;
        assert_eq!(post.items[0].kind, "image");
        assert!(formats[0].video_url.ends_with("?format=jpg&name=orig"));
        assert!(formats[1].video_url.ends_with("?format=png&name=4096x4096"));
        // The original exists only in the format it was posted in.
        assert!(!formats
            .iter()
            .any(|f| f.video_url.contains("png&name=orig")));
        assert_eq!((formats[0].width, formats[0].height), (8000, 4501));
        assert_eq!((formats[1].width, formats[1].height), (4096, 2305));
    }

    #[test]
    fn a_png_photo_keeps_its_original_first() {
        let formats = image_formats(
            "https://pbs.twimg.com/media/Ab?format=png&name=small",
            3000,
            1500,
        );
        assert_eq!(formats[0].ext, "png");
        assert!(formats[0]
            .video_url
            .ends_with("/media/Ab?format=png&name=orig"));
        assert_eq!((formats[2].width, formats[2].height), (2048, 1024));
        let webp = image_formats("https://pbs.twimg.com/media/Ab.webp", 0, 0);
        assert_eq!(
            webp[0].video_url,
            "https://pbs.twimg.com/media/Ab?format=jpg&name=orig"
        );
    }

    #[test]
    fn a_quoted_posts_media_belongs_to_the_post_that_was_asked_for() {
        let post = found(QUOTE, "2135519149774532870");
        assert!(post.text.starts_with("holy grail"));
        assert_eq!(post.tweet_id, "2135519149774532870");
        assert_eq!(post.items.len(), 2);
        assert!(post.items.iter().all(|item| item.kind == "video"));
        assert_eq!(post.items[1].index, 1);
    }

    #[test]
    fn another_post_is_never_returned_as_the_one_asked_for() {
        assert_eq!(
            extract_post(QUOTE, "999", false),
            extract_post(MISSING, "999", false)
        );
        assert!(!matches!(
            extract_post(VIDEO, "999", false),
            Some(Lookup::Found(_))
        ));
        assert_eq!(
            extract_post(r#"{"data":{"viewer":{}}}"#, "999", false),
            None
        );
        assert_eq!(extract_post("not json", "999", false), None);
    }

    #[test]
    fn a_text_post_and_a_missing_post_are_told_apart() {
        match extract_post(TEXT, "20", false) {
            Some(Lookup::NoMedia(post)) => {
                assert_eq!(post.username, "jack");
                assert!(post.notice.is_some());
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            extract_post(MISSING, "1899999999999999999", false),
            Some(Lookup::Unavailable(_))
        ));
    }

    #[test]
    fn a_broadcast_offers_its_cover_and_says_so() {
        let post = found(BROADCAST, "2136054423281406069");
        assert_eq!(post.items[0].kind, "image");
        assert!(post.notice.unwrap().contains("broadcast"));
    }

    #[test]
    fn older_answers_with_long_text_and_a_gif_still_work() {
        let json = r#"{"data":{"tweetResult":{"result":{"__typename":"TweetWithVisibilityResults","tweet":{
          "rest_id":"555666777888",
          "core":{"user_results":{"result":{"legacy":{"screen_name":"x_creator","name":"Creator"}}}},
          "note_tweet":{"note_tweet_results":{"result":{"text":"Long &amp; full text"}}},
          "legacy":{"id_str":"555666777888","created_at":"Wed Oct 10 20:19:24 +0000 2018","full_text":"Truncated",
            "extended_entities":{"media":[{"type":"animated_gif",
              "media_url_https":"https://pbs.twimg.com/tweet_video_thumb/XYZ.jpg",
              "video_info":{"variants":[{"bitrate":0,"content_type":"video/mp4","url":"https://video.twimg.com/tweet_video/XYZ.mp4"}]}}]}}
        }}}}}"#;
        let Some(Lookup::Found(post)) = extract_post(json, "555666777888", true) else {
            panic!("not found");
        };
        assert_eq!(
            (post.username.as_str(), post.text.as_str()),
            ("x_creator", "Long & full text")
        );
        assert_eq!(post.items[0].kind, "gif");
        let exts: Vec<&str> = post.items[0]
            .formats
            .iter()
            .map(|f| f.ext.as_str())
            .collect();
        assert_eq!(exts, ["gif", "mp4"]);
        assert_eq!(
            build_source_filename_stem(&post.username, &post.created_at, &post.tweet_id),
            "x_creator-20181010-555666777888"
        );
    }

    #[test]
    fn a_stream_only_video_stays_a_video_without_ffmpeg() {
        let entry = serde_json::json!({
            "type": "video",
            "media_url_https": "https://pbs.twimg.com/ext_tw_video_thumb/9/pu/img/t.jpg",
            "video_info": { "variants": [{ "url": "https://video.twimg.com/ext_tw_video/9/pl/s.m3u8" }] }
        });
        let item = parse_media_entry(&entry, 0, false).unwrap();
        assert_eq!((item.kind.as_str(), item.formats.len()), ("video", 0));
        assert!(item.note.unwrap().contains("FFmpeg"));
        assert_eq!(parse_media_entry(&entry, 0, true).unwrap().formats.len(), 1);
    }

    #[test]
    fn what_the_page_shows_is_a_usable_fallback() {
        let seed = r#"{"xnowSeed":true,"tweetId":"123456","username":"nasa","items":[
          {"kind":"video","thumbnailUrl":"https://pbs.twimg.com/ext_tw_video_thumb/7/pu/img/t.jpg",
           "urls":["https://video.twimg.com/ext_tw_video/7/pu/vid/avc1/1280x720/a.mp4"]},
          {"kind":"image","urls":["https://pbs.twimg.com/media/Zz?format=jpg&name=small"]}]}"#;
        let post = post_from_page(seed, false).unwrap();
        assert_eq!(post.items.len(), 2);
        assert_eq!(post.items[0].formats[0].label, "720p");
        assert_eq!(post.post_url, "https://x.com/nasa/status/123456");
        assert_eq!(post_from_page(r#"{"items":[]}"#, false), None);
    }

    #[test]
    fn the_clicked_picture_selects_its_item() {
        let post = found(QUOTE, "2135519149774532870");
        let thumb = post.items[1].thumbnail_url.clone().unwrap();
        assert_eq!(item_for_hint(&post.items, &thumb), Some(1));
        assert_eq!(item_for_hint(&post.items, "blob:https://x.com/1"), None);
        assert_eq!(
            media_key("https://pbs.twimg.com/media/AbC?format=jpg&name=small"),
            media_key("https://pbs.twimg.com/media/AbC.jpg:large")
        );
    }

    #[test]
    fn media_from_other_hosts_is_refused() {
        let evil = r#"{"id_str":"12345","text":"x","mediaDetails":[{"type":"photo","media_url_https":"https://evil.example/a.jpg"}]}"#;
        assert!(matches!(
            extract_post(evil, "12345", false),
            Some(Lookup::NoMedia(_))
        ));
        assert!(is_x_media_url("https://pbs.twimg.com/media/a.jpg"));
        for url in [
            "https://twimg.com.evil.example/a",
            "https://a@evil.example/",
            "http://pbs.twimg.com/a",
        ] {
            assert!(!is_x_media_url(url), "{url}");
        }
    }

    #[test]
    fn an_unknown_date_is_left_out_of_the_file_name() {
        assert_eq!(
            build_source_filename_stem("nasa", "", "998877"),
            "nasa-998877"
        );
        assert_eq!(
            build_source_filename_stem("CON", "2026-11-25T00:00:00Z", "998877"),
            "_CON-20261125-998877"
        );
    }

    #[test]
    fn dates_convert_from_unix_time() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn the_size_comes_from_the_last_response() {
        let headers = "HTTP/1.1 302\r\nContent-Length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 1237645\r\n\r\n";
        assert_eq!(content_length(headers), Some(1_237_645));
        assert_eq!(content_length("HTTP/2 200\r\n"), None);
    }

    #[test]
    fn a_failed_download_leaves_no_file() {
        let target = unique_temp_media_path("refused", "jpg");
        assert!(curl_download_file(
            "https://evil.example/a.jpg",
            "https://x.com/",
            &target,
            &|_, _| {}
        )
        .is_err());
        assert!(!target.exists());
        assert!(curl_error(Some(28), "").contains("30 seconds"));
    }
}
