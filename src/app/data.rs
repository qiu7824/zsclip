use super::prelude::*;
use crate::platform::gdi as platform_gdi;
use std::sync::atomic::{AtomicU64, Ordering};

struct ItemsPageLoadTask {
    hwnd: isize,
    tab: usize,
    request_seq: u64,
    app_data_generation: u64,
    query: ItemsQuery,
    cursor: Option<ItemsCursor>,
    reset: bool,
}

impl ItemsPageLoadTask {
    fn page_size(&self) -> usize {
        // Return the visible matches early. Continuation pages use the normal
        // batch size and the same (pinned, id) cursor, without a result cap.
        if self.reset && !self.query.search_text.is_empty() && self.query.near_query.is_none() {
            64
        } else {
            ITEMS_PAGE_SIZE
        }
    }
}

#[derive(Default)]
struct ItemsPageLoadQueue {
    pending: VecDeque<ItemsPageLoadTask>,
    worker_running: bool,
}

impl ItemsPageLoadQueue {
    fn enqueue(&mut self, task: ItemsPageLoadTask) -> bool {
        self.pending
            .retain(|pending| !(pending.hwnd == task.hwnd && pending.tab == task.tab));
        // New searches precede speculative continuation pages, while preserving
        // fairness between windows that both requested a first page.
        if task.reset {
            let index = self.pending.iter().position(|queued| !queued.reset)
                .unwrap_or(self.pending.len());
            self.pending.insert(index, task);
        } else {
            self.pending.push_back(task);
        }
        if self.worker_running {
            false
        } else {
            self.worker_running = true;
            true
        }
    }

    fn pop_next(&mut self) -> Option<ItemsPageLoadTask> {
        let task = self.pending.pop_front();
        if task.is_none() {
            self.worker_running = false;
        }
        task
    }
}

static ITEMS_PAGE_LOAD_QUEUE: OnceLock<Mutex<ItemsPageLoadQueue>> = OnceLock::new();
static IMAGE_OUTPUT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) fn discard_pending_protected_content() {
    if let Some(queue) = ITEMS_PAGE_LOAD_QUEUE.get() {
        if let Ok(mut queue) = queue.lock() { queue.pending.clear(); }
    }
    if let Ok(mut queue) = page_load_results().lock() { queue.clear(); }
}

fn items_page_load_queue() -> &'static Mutex<ItemsPageLoadQueue> {
    ITEMS_PAGE_LOAD_QUEUE.get_or_init(|| Mutex::new(ItemsPageLoadQueue::default()))
}

struct DbItem {
    id: i64,
    kind: String,
    preview: String,
    phrase_title: String,
    text: Option<String>,
    rich_text_html: Option<String>,
    source_app: String,
    file_paths: Option<String>,
    image_bytes: Option<Vec<u8>>,
    image_path: Option<String>,
    image_width: i64,
    image_height: i64,
    pinned: i64,
    group_id: i64,
    created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LanOriginMetadata {
    pub(super) message_id: String,
    pub(super) origin_device_id: String,
    pub(super) origin_seq: u64,
    pub(super) hash: String,
}

fn split_paths_blob(value: Option<String>) -> Option<Vec<String>> {
    let paths: Vec<String> = value
        .unwrap_or_default()
        .split('\n')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| item.to_string())
        .collect();
    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

fn row_to_clip_item_impl(row: DbItem, summary_only: bool) -> ClipItem {
    let kind = match row.kind.as_str() {
        "image" => ClipKind::Image,
        "phrase" => ClipKind::Phrase,
        "files" => ClipKind::Files,
        _ => ClipKind::Text,
    };
    let file_paths = if matches!(kind, ClipKind::Files) {
        split_paths_blob(row.file_paths.or(row.text.clone()))
    } else {
        split_paths_blob(row.file_paths)
    };
    let preview = if matches!(kind, ClipKind::Files) {
        file_paths
            .as_ref()
            .map(|paths| build_files_preview(paths))
            .filter(|value| !value.is_empty())
            .unwrap_or(row.preview)
    } else {
        crate::app_core::clipboard_text::stored_preview(
            row.text.as_deref(), &row.preview, row.rich_text_html.is_some())
    };
    ClipItem {
        phrase_title: row.phrase_title,
        id: row.id,
        kind,
        preview,
        text: if summary_only { None } else { row.text },
        rich_text_html: if summary_only {
            None
        } else {
            row.rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html)
        },
        source_app: row.source_app,
        file_paths,
        image_bytes: if summary_only { None } else { row.image_bytes },
        image_path: row.image_path,
        image_width: row.image_width.max(0) as usize,
        image_height: row.image_height.max(0) as usize,
        pinned: row.pinned == 1,
        group_id: row.group_id,
        created_at: row.created_at,
    }
}

fn remove_stored_image_files(conn: &rusqlite::Connection, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    let root = data_dir().join("images");
    let root_canon = root.canonicalize().unwrap_or(root);
    for raw in paths {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        let path_canon = path.canonicalize().unwrap_or(path);
        let still_referenced = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND image_path = ? COLLATE NOCASE)",
                [raw],
                |row| row.get::<_, bool>(0),
            )
            .unwrap_or(true);
        if path_canon.starts_with(&root_canon) && !still_referenced {
            let _ = fs::remove_file(path_canon);
        }
    }
}

fn collect_image_paths_for_delete(
    conn: &rusqlite::Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, |row| row.get::<_, Option<String>>(0))?;
    Ok(rows
        .filter_map(|row| row.ok().flatten())
        .filter(|path| !path.trim().is_empty())
        .collect())
}

pub(super) fn db_cleanup_orphan_image_files() -> rusqlite::Result<usize> {
    with_db(|conn| {
        let root = data_dir().join("images");
        if !root.is_dir() {
            return Ok(0);
        }
        let root_canon = root.canonicalize().unwrap_or(root);
        let mut stmt = conn.prepare(
            "SELECT image_path FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND image_path IS NOT NULL AND TRIM(image_path)<>''",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let referenced_paths = rows.filter_map(Result::ok).collect::<Vec<String>>();
        drop(stmt);

        let mut referenced = HashSet::<PathBuf>::new();
        for raw in referenced_paths {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let path = PathBuf::from(raw);
            let path_canon = path.canonicalize().unwrap_or(path);
            if path_canon.starts_with(&root_canon) {
                referenced.insert(path_canon);
            }
        }

        let mut removed = 0;
        if let Ok(entries) = fs::read_dir(&root_canon) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let path_canon = path.canonicalize().unwrap_or(path);
                if path_canon.starts_with(&root_canon)
                    && !referenced.contains(&path_canon)
                    && entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.elapsed().ok())
                        .map(|age| age.as_secs() >= 3600)
                        .unwrap_or(false)
                    && fs::remove_file(&path_canon).is_ok()
                {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    })
}

fn row_to_clip_item(row: DbItem) -> ClipItem {
    row_to_clip_item_impl(row, false)
}

fn row_to_clip_item_summary(row: DbItem) -> ClipItem {
    row_to_clip_item_impl(row, true)
}

pub(crate) fn clip_item_to_summary(item: &ClipItem) -> ClipItem {
    let file_paths = if matches!(item.kind, ClipKind::Files) {
        item.file_paths.clone()
    } else {
        None
    };
    let preview = if matches!(item.kind, ClipKind::Files) {
        file_paths
            .as_ref()
            .map(|paths| build_files_preview(paths))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| item.preview.clone())
    } else {
        item.preview.clone()
    };
    ClipItem {
        phrase_title: item.phrase_title.clone(),
        id: item.id,
        kind: item.kind,
        preview,
        text: None,
        rich_text_html: None,
        source_app: item.source_app.clone(),
        file_paths,
        image_bytes: None,
        image_path: item.image_path.clone(),
        image_width: item.image_width,
        image_height: item.image_height,
        pinned: item.pinned,
        group_id: item.group_id,
        created_at: item.created_at.clone(),
    }
}

pub(super) fn build_preview(text: &str) -> String {
    crate::app_core::clipboard_text::preview(text)
}

fn count_html_tag(lower_html: &str, tag: &str) -> usize {
    let open = format!("<{tag}");
    lower_html.match_indices(&open).count()
}

fn html_table_shape(html: &str) -> Option<(usize, usize)> {
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<table") {
        return None;
    }
    let row_count = count_html_tag(&lower, "tr").max(1);
    let mut max_cols = 0usize;
    let mut search_from = 0usize;
    while let Some(start_rel) = lower[search_from..].find("<tr") {
        let start = search_from + start_rel;
        let end = lower[start..]
            .find("</tr")
            .map(|end_rel| start + end_rel)
            .unwrap_or(lower.len());
        let row = &lower[start..end];
        let cols = count_html_tag(row, "td") + count_html_tag(row, "th");
        max_cols = max_cols.max(cols);
        search_from = end.saturating_add(4).min(lower.len());
        if search_from >= lower.len() {
            break;
        }
    }
    Some((row_count, max_cols.max(1)))
}

fn html_tag_separator(tag: &str) -> &'static str {
    let tag = tag.trim_start_matches('/').trim();
    let name = tag
        .split(|ch: char| ch.is_ascii_whitespace() || ch == '/' || ch == '>')
        .next()
        .unwrap_or_default();
    match name {
        "br" | "p" | "div" | "section" | "article" | "header" | "footer" | "li" | "ul" | "ol"
        | "table" | "thead" | "tbody" | "tfoot" | "tr" => "\n",
        "td" | "th" => "\t",
        _ => "",
    }
}

fn decode_html_entities(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';').filter(|end| *end <= 32) else {
            decoded.push('&'); rest = &rest[1..]; continue;
        };
        let entity = &rest[1..end];
        let value = match entity {
            "nbsp" => Some(' '), "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'),
            "quot" => Some('"'), "apos" => Some('\''),
            _ => entity.strip_prefix('#').and_then(|digits| {
                if let Some(hex) = digits.strip_prefix('x').or_else(|| digits.strip_prefix('X')) {
                    u32::from_str_radix(hex, 16).ok()
                } else { digits.parse::<u32>().ok() }
            }).and_then(char::from_u32),
        };
        if let Some(value) = value { decoded.push(value); }
        else { decoded.push_str(&rest[..=end]); }
        rest = &rest[end + 1..];
    }
    decoded.push_str(rest);
    decoded
}

pub(crate) fn html_to_text(html: &str) -> String {
    let fragment = crate::app_core::clipboard_html::fragment(html);
    let html = fragment.as_deref().unwrap_or(html);
    let mut out = String::with_capacity(html.len().min(4096));
    let mut index = 0usize;
    while index < html.len() {
        let Some(start_rel) = html[index..].find('<') else {
            out.push_str(&html[index..]);
            break;
        };
        let start = index + start_rel;
        out.push_str(&html[index..start]);
        let Some(end_rel) = html[start..].find('>') else {
            break;
        };
        let end = start + end_rel;
        out.push_str(html_tag_separator(
            &html[start + 1..end].to_ascii_lowercase(),
        ));
        index = end + 1;
    }
    decode_html_entities(&out)
}

fn normalize_rich_text_preview_text(text: &str, max_lines: usize, max_chars: usize) -> String {
    let mut lines = Vec::new();
    let mut used_chars = 0usize;
    for line in text
        .replace('\r', "\n")
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
    {
        if lines.len() >= max_lines || used_chars >= max_chars {
            break;
        }
        let remaining = max_chars.saturating_sub(used_chars);
        let clipped = line.chars().take(remaining).collect::<String>();
        used_chars += clipped.chars().count();
        lines.push(clipped);
    }
    lines.join("\n")
}

pub(crate) fn rich_text_preview_text(
    html: &str,
    fallback_text: &str,
    max_lines: usize,
    max_chars: usize,
) -> String {
    // CF_UNICODETEXT contains Excel's displayed values (dates, currency,
    // formula results), while HTML may contain different underlying values.
    // Only use HTML extraction when no plain representation is available.
    let plain = normalize_rich_text_preview_text(fallback_text, max_lines, max_chars);
    if !plain.is_empty() { return plain; }
    normalize_rich_text_preview_text(&html_to_text(html), max_lines, max_chars)
}

pub(super) fn build_rich_text_preview(html: &str, fallback_text: &str) -> String {
    let text = rich_text_preview_text(html, fallback_text, 2, 96).replace('\n', " ");
    if !text.is_empty() {
        build_preview(&text)
    } else if let Some((rows, cols)) = html_table_shape(html) {
        format!("{} {rows}x{cols}", tr("空白表格", "Empty table"))
    } else {
        tr("富文本", "Rich text").to_string()
    }
}

pub(super) fn build_files_preview(paths: &[String]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    let names: Vec<String> = paths
        .iter()
        .map(|path| {
            let parsed = Path::new(path);
            parsed
                .file_name()
                .and_then(|value| value.to_str())
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(path)
                .to_string()
        })
        .collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} + {}", names[0], names[1]),
        _ => format!("{} + {} 等 {} 项", names[0], names[1], names.len()),
    }
}

pub(super) fn text_content_signature(text: &str) -> String {
    let normalized = normalize_captured_text(text);
    if normalized.is_empty() {
        String::new()
    } else {
        crc32_signature([b"text".as_slice(), normalized.as_bytes()])
    }
}

pub(super) fn rich_text_content_signature(text: &str, html: &str) -> String {
    let normalized = normalize_captured_text(text);
    let html = html.trim();
    if normalized.is_empty() && html.is_empty() {
        String::new()
    } else {
        crc32_signature([
            b"rich-text".as_slice(),
            normalized.as_bytes(),
            html.as_bytes(),
        ])
    }
}

pub(super) fn image_content_signature(bytes: &[u8], width: usize, height: usize) -> String {
    if bytes.is_empty() || width == 0 || height == 0 {
        String::new()
    } else {
        let width = (width as u64).to_le_bytes();
        let height = (height as u64).to_le_bytes();
        crc32_signature([b"image".as_slice(), &width, &height, bytes])
    }
}

fn normalized_file_paths_for_signature(paths: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = paths
        .iter()
        .map(|path| path.trim())
        .filter(|path| !path.is_empty())
        .map(|path| {
            let mut value = path.replace('/', "\\");
            while value.ends_with('\\') && value.len() > 3 {
                value.pop();
            }
            value.to_lowercase()
        })
        .collect();
    normalized.sort_unstable();
    normalized.dedup();
    normalized
}

pub(super) fn file_paths_signature(paths: &[String]) -> String {
    let normalized = normalized_file_paths_for_signature(paths);
    if normalized.is_empty() {
        String::new()
    } else {
        let joined = normalized.join("\n");
        crc32_signature([b"files".as_slice(), joined.as_bytes()])
    }
}

fn signature_prefix<const N: usize>(parts: [&[u8]; N]) -> crc32fast::Hasher {
    let mut hasher = crc32fast::Hasher::new();
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hasher
}

fn crc32_signature<const N: usize>(parts: [&[u8]; N]) -> String {
    format!("crc:{:08x}", signature_prefix(parts).finalize())
}

/// Keep the exact length-prefixed signature used for in-memory images.
pub(super) fn image_file_signature(file: &mut fs::File, width: usize, height: usize) -> Option<String> {
    use std::io::{Read, Seek};
    let len = width.checked_mul(height)?.checked_mul(4)?;
    let mut hash = signature_prefix([
        b"image".as_slice(), &(width as u64).to_le_bytes(), &(height as u64).to_le_bytes(),
    ]);
    hash.update(&(len as u64).to_le_bytes());
    let mut buffer = vec![0; len.min(64 * 1024)];
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(buffer.len());
        file.read_exact(&mut buffer[..n]).ok()?;
        hash.update(&buffer[..n]);
        remaining -= n;
    }
    file.rewind().ok()?;
    Some(format!("crc:{:08x}", hash.finalize()))
}

pub(super) fn dedupe_signature_for_item(item: &ClipItem, fallback_signature: &str) -> String {
    let computed = match item.kind {
        ClipKind::Text | ClipKind::Phrase => item
            .text
            .as_deref()
            .map(|text| {
                item.rich_text_html
                    .as_deref()
                    .filter(|html| !html.trim().is_empty())
                    .map(|html| rich_text_content_signature(text, html))
                    .unwrap_or_else(|| text_content_signature(text))
            })
            .unwrap_or_default(),
        ClipKind::Files => item
            .file_paths
            .as_deref()
            .map(|paths| {
                let fallback = fallback_signature.trim();
                if item.source_app.starts_with("LAN:")
                    && fallback.len() == 12
                    && fallback.starts_with("crc:")
                    && fallback[4..].chars().all(|ch| ch.is_ascii_hexdigit())
                {
                    fallback.to_string()
                } else {
                    file_paths_signature(paths)
                }
            })
            .or_else(|| item.text.as_deref().map(text_content_signature))
            .unwrap_or_default(),
        ClipKind::Image => {
            if let Some(bytes) = item.image_bytes.as_ref() {
                image_content_signature(bytes, item.image_width, item.image_height)
            } else if let Some(path) = item.image_path.as_deref() {
                load_image_bytes_from_path(path)
                    .map(|(bytes, width, height)| image_content_signature(&bytes, width, height))
                    .unwrap_or_default()
            } else {
                String::new()
            }
        }
    };
    if computed.is_empty() {
        fallback_signature.trim().to_string()
    } else {
        computed
    }
}

pub(super) fn build_qr_clip_item(text: &str) -> Option<(ClipItem, String)> {
    use qrcodegen::{QrCode, QrCodeEcc};

    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let module_count = qr.size().max(1) as usize;
    let border = 4usize;
    let total_modules = module_count + border * 2;
    let scale = (512usize / total_modules).clamp(4, 16);
    let side = total_modules * scale;
    let mut bytes = vec![255u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let mx = x / scale;
            let my = y / scale;
            let dark = mx >= border
                && my >= border
                && mx < border + module_count
                && my < border + module_count
                && qr.get_module((mx - border) as i32, (my - border) as i32);
            if dark {
                let idx = (y * side + x) * 4;
                bytes[idx] = 0;
                bytes[idx + 1] = 0;
                bytes[idx + 2] = 0;
                bytes[idx + 3] = 255;
            }
        }
    }
    let preview_text: String = text.chars().take(32).collect();
    let sig = image_content_signature(&bytes, side, side);
    Some((
        ClipItem {
            phrase_title: String::new(),
            id: 0,
            kind: ClipKind::Image,
            preview: format!("{} {}", tr("二维码", "QR"), preview_text),
            text: None,
            rich_text_html: None,
            source_app: String::new(),
            file_paths: None,
            image_bytes: Some(bytes),
            image_path: None,
            image_width: side,
            image_height: side,
            pinned: false,
            group_id: 0,
            created_at: now_utc_sqlite(),
        },
        sig,
    ))
}

pub(super) fn output_image_path() -> PathBuf {
    let base = data_dir().join("images");
    let _ = fs::create_dir_all(&base);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = IMAGE_OUTPUT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    base.join(format!(
        "zsclip_{}_{}_{}.png",
        std::process::id(),
        ts,
        sequence
    ))
}

pub(super) enum PngSource<'a> {
    Pixels(&'a [u8]),
    Capture(&'a mut fs::File),
}

fn write_image_bytes_to_file(
    file: std::fs::File,
    source: PngSource<'_>,
    width: u32,
    height: u32,
) -> Option<()> {
    use std::io::BufWriter;

    let sync_file = file.try_clone().ok()?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let expected = u64::from(width).checked_mul(u64::from(height))?.checked_mul(4)?;
    if matches!(source, PngSource::Capture(_)) && expected >= 1024 * 1024 {
        // Screenshots have many vertically repeated pixels. A fixed lossless
        // filter avoids evaluating five alternatives for every scanline.
        encoder.set_filter(png::Filter::Up);
        encoder.set_deflate_compression(png::DeflateCompression::Level(1));
    }
    let mut png_writer = encoder.write_header().ok()?;
    match source {
        PngSource::Pixels(bytes) => png_writer.write_image_data(bytes).ok()?,
        PngSource::Capture(pixels) => {
            let mut stream = png_writer.stream_writer_with_size(64 * 1024).ok()?;
            if std::io::copy(pixels, &mut stream).ok()? != expected {
                return None;
            }
            stream.finish().ok()?;
        }
    }
    png_writer.finish().ok()?;
    sync_file.sync_all().ok()?;
    Some(())
}

pub(super) fn write_image_bytes_to_path(
    out: &Path,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Option<PathBuf> {
    use std::fs::File;

    let file = File::create(out).ok()?;
    if write_image_bytes_to_file(file, PngSource::Pixels(bytes), width, height).is_none() {
        let _ = fs::remove_file(out);
        return None;
    }
    Some(out.to_path_buf())
}

pub(super) fn write_image_bytes_to_output_path(
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Option<PathBuf> {
    write_new_image_file(PngSource::Pixels(bytes), width, height)
}

pub(super) fn write_new_image_file(
    source: PngSource<'_>,
    width: u32,
    height: u32,
) -> Option<PathBuf> {
    for _ in 0..8 {
        let out = output_image_path();
        let file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)
        {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        };
        if write_image_bytes_to_file(file, source, width, height).is_some() {
            return Some(out);
        }
        let _ = fs::remove_file(out);
        return None;
    }
    None
}

pub(super) fn load_image_bytes_from_path(path: &str) -> Option<(Vec<u8>, usize, usize)> {
    use image::ImageDecoder;
    const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
    if fs::metadata(path).ok()?.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(MAX_IMAGE_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if (width as u64).checked_mul(height as u64)?.checked_mul(4)? > MAX_IMAGE_BYTES {
        return None;
    }
    let image = image::DynamicImage::from_decoder(decoder).ok()?;
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((rgba.into_raw(), width as usize, height as usize))
}

pub(super) fn save_image_item(item: &ClipItem) -> Option<PathBuf> {
    if let Some(path) = item.image_path.as_ref() {
        let src = PathBuf::from(path);
        if src.exists() {
            return Some(src);
        }
    }
    let (bytes, width, height) = ensure_item_image_bytes(item)?;
    write_image_bytes_to_output_path(&bytes, width as u32, height as u32)
}

pub(crate) fn ensure_item_image_bytes(item: &ClipItem) -> Option<(Vec<u8>, usize, usize)> {
    if let Some(bytes) = &item.image_bytes {
        return Some((bytes.clone(), item.image_width, item.image_height));
    }
    if let Some(path) = item.image_path.as_ref() {
        if let Some(loaded) = load_image_bytes_from_path(path) {
            return Some(loaded);
        }
    }
    if item.kind != ClipKind::Image || item.id <= 0 {
        return None;
    }
    let full = db_load_item_full(item.id)?;
    if let Some(bytes) = full.image_bytes {
        return Some((bytes, full.image_width, full.image_height));
    }
    full.image_path
        .as_deref()
        .and_then(load_image_bytes_from_path)
}

#[derive(Clone, Copy)]
pub(crate) struct PreviewBounds {
    width: u32,
    height: u32,
}

impl PreviewBounds {
    pub(crate) fn new(width: i32, height: i32) -> Self {
        Self { width: width.clamp(1, 1024) as u32, height: height.clamp(1, 1024) as u32 }
    }
}

fn build_image_thumbnail_rgba(
    bytes: &[u8],
    width: usize,
    height: usize,
    bounds: PreviewBounds,
) -> Option<ImageThumbnail> {
    if width == 0
        || height == 0
        || width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .map(|n| n != bytes.len())
            .unwrap_or(true)
    {
        return None;
    }
    if width <= bounds.width as usize && height <= bounds.height as usize {
        return ImageThumbnail::from_rgba8(zsui::ZsImageFrameId(0), width.try_into().ok()?, height.try_into().ok()?, bytes).ok();
    }
    let scale = (bounds.width as f32 / width as f32).min(bounds.height as f32 / height as f32);
    let out_w = ((width as f32 * scale).round() as usize).max(1);
    let out_h = ((height as f32 * scale).round() as usize).max(1);
    let mut out = vec![0u8; out_w * out_h * 4];
    for y in 0..out_h {
        let src_y = y * height / out_h;
        for x in 0..out_w {
            let src_x = x * width / out_w;
            let src_idx = (src_y * width + src_x) * 4;
            let dst_idx = (y * out_w + x) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&bytes[src_idx..src_idx + 4]);
        }
    }
    ImageThumbnail::from_rgba8(zsui::ZsImageFrameId(0), out_w as u32, out_h as u32, out).ok()
}

// Only previews may be reduced. Paste, export and sync always use the original.
pub(crate) fn load_preview_frame(
    id: i64,
    path: Option<&str>,
    bounds: PreviewBounds,
) -> Option<ImageThumbnail> {
    use std::io::Read;
    const MAX_BYTES: usize = 128 * 1024 * 1024;
    let full = if path.is_none() { Some(db_load_item_full(id)?) } else { None };
    if let Some(item) = &full {
        if let Some(rgba) = &item.image_bytes {
            return build_image_thumbnail_rgba(rgba, item.image_width, item.image_height, bounds);
        }
    }
    let path = path.or_else(|| full.as_ref()?.image_path.as_deref())?;
    let mut file = fs::File::open(path).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if size > MAX_BYTES { return None; }
    let mut header = [0u8; 24];
    file.read_exact(&mut header).ok()?;
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        for offset in [16, 20] {
            let side = u32::from_be_bytes(header[offset..offset + 4].try_into().ok()?);
            if side == 0 || side > 32768 { return None; }
        }
        let mut png = Vec::with_capacity(size);
        png.extend_from_slice(&header);
        file.take((MAX_BYTES + 1 - header.len()) as u64).read_to_end(&mut png).ok()?;
        if png.len() > MAX_BYTES { return None; }
        return ImageThumbnail::from_png_sized(
            zsui::ZsImageFrameId(id as u64), &png, bounds.width, bounds.height, MAX_BYTES,
        ).ok();
    }
    let (bytes, width, height) = load_image_bytes_from_path(path)?;
    build_image_thumbnail_rgba(&bytes, width, height, bounds)
}

fn spawn_image_thumbnail_load(
    hwnd: HWND,
    item_id: i64,
    app_data_generation: u64,
    path: Option<String>,
    bounds: PreviewBounds,
) -> bool {
    let hwnd_raw = hwnd as isize;
    crate::image_preview_jobs::submit(move || {
        let image = std::panic::catch_unwind(|| {
            crate::db_runtime::with_shared_app_data_generation(app_data_generation, || {
                load_preview_frame(item_id, path.as_deref(), bounds)
            })
            .flatten()
        })
        .ok()
        .flatten();
        let payload = Box::new(ImageThumbReadyResult {
            item_id,
            app_data_generation,
            image,
        });
        unsafe {
            let _ = post_boxed_message(hwnd_raw, WM_IMAGE_THUMB_READY, 0, payload);
        }
    })
}

pub(super) fn ensure_item_thumbnail_bytes(
    state: &mut AppState,
    row: usize,
    bounds: PreviewBounds,
) -> Option<ImageThumbnail> {
    let id = state.active_items().get(row)?.id;
    if id <= 0 { return None; }
    if let Some(image) = state.image_thumb_cache.get(id) {
        return Some(image);
    }
    if !state.image_thumb_failed.contains(&id)
        && state.image_thumb_loading.len() < 2
        && state.image_thumb_loading.insert(id)
    {
        let path = state.active_items()[row].image_path.clone();
        if !spawn_image_thumbnail_load(state.hwnd, id, state.app_data_generation, path, bounds) {
            state.image_thumb_loading.remove(&id);
        }
    }
    None
}

fn current_search_date_context() -> SearchDateContext {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let (year, month, day, _, _, _) = utc_secs_to_local_parts(now_secs);
    SearchDateContext::from_date(year, month, day)
}

fn db_load_items_page_from_connection(
    conn: &rusqlite::Connection,
    query: &ItemsQuery,
    cursor: Option<ItemsCursor>,
    limit: usize,
) -> rusqlite::Result<(Vec<ClipItem>, Option<ItemsCursor>, bool)> {
    crate::db_runtime::with_search_protection(|| {
        db_load_items_page_query(conn, query, cursor, limit)
    })
}

fn items_page_query_sql(
    query: &ItemsQuery,
    cursor: Option<ItemsCursor>,
    limit: usize,
) -> (String, Vec<SqlValue>) {
    let date_context = current_search_date_context();
    let (search_terms, time_filter, app_filter, near_query) =
        parse_search_query_with_context(query.search_text.trim(), date_context);
    let select_columns = if near_query.is_some() {
        format!("id, kind, {} AS preview, text_data, COALESCE(source_app, '') as source_app, file_paths, image_path, image_width, image_height, pinned, group_id, COALESCE(created_at, '') as created_at, phrase_title", crate::db_runtime::CLIP_LIST_PREVIEW_SQL)
    } else {
        format!("id, kind, {} AS preview, CASE WHEN kind='files' THEN text_data ELSE NULL END AS text_data, COALESCE(source_app, '') as source_app, file_paths, image_path, image_width, image_height, pinned, group_id, COALESCE(created_at, '') as created_at, phrase_title", crate::db_runtime::CLIP_LIST_PREVIEW_SQL)
    };
    let category_filter = if query.manual_tab_id.is_some() { "category IN (0,1)" } else { "category=?" };
    let phrases = query.category == 1 && query.manual_tab_id.is_none();
    let order = if phrases { "COALESCE(phrase_order, id)" } else { "id" };
    let mut sql = if near_query.is_some() {
        format!(
                "WITH base AS (SELECT {select_columns}, phrase_order, ROW_NUMBER() OVER (ORDER BY pinned DESC, {order} DESC) AS rn FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND {category_filter}"
            )
    } else {
        format!("SELECT {select_columns} FROM items WHERE {category_filter}")
    };
    let mut bind_values = if query.manual_tab_id.is_some() { Vec::new() } else { vec![SqlValue::from(query.category)] };
    if let Some(tab_id) = &query.manual_tab_id {
        sql.push_str(" AND EXISTS(SELECT 1 FROM clip_tab_items t WHERE t.item_id=items.id AND t.tab_id=?)");
        bind_values.push(SqlValue::from(tab_id.clone()));
    }

    if query.group_id > 0 {
        sql.push_str(" AND group_id=?");
        bind_values.push(SqlValue::from(query.group_id));
    }

    let kind_values = query.kind_filter.db_kinds(query.category);
    if !kind_values.is_empty() {
        sql.push_str(" AND kind IN (");
        for index in 0..kind_values.len() {
            if index > 0 {
                sql.push(',');
            }
            sql.push('?');
        }
        sql.push(')');
        for kind in kind_values {
            bind_values.push(SqlValue::from((*kind).to_string()));
        }
    }

    for term in search_terms {
        sql.push_str(" AND ");
        crate::db_runtime::append_search_match(
            &mut sql, &mut bind_values, &term, "COALESCE(file_paths, text_data)",
        );
    }

    if let Some(app_value) = app_filter {
        sql.push_str(" AND source_app LIKE ? ESCAPE '\\'");
        bind_values.push(SqlValue::from(crate::db_runtime::search_like_pattern(&app_value)));
    }

    match time_filter {
        Some(SearchTimeFilter::ExactDay(day)) => {
            sql.push_str(" AND created_at >= datetime(?, 'utc') AND created_at < datetime(?, 'utc')");
            bind_values.push(SqlValue::from(days_to_sqlite_date(day)));
            bind_values.push(SqlValue::from(days_to_sqlite_date(day + 1)));
        }
        Some(SearchTimeFilter::RecentDays(days)) => {
            let end_day = date_context.current_day;
            let start_day = end_day - (days.max(1) - 1);
            sql.push_str(
                " AND created_at >= datetime(?, 'utc') AND created_at < datetime(?, 'utc')",
            );
            bind_values.push(SqlValue::from(days_to_sqlite_date(start_day)));
            bind_values.push(SqlValue::from(days_to_sqlite_date(end_day + 1)));
        }
        None => {}
    }

    let is_near_query = near_query.is_some();
    if let Some(near_value) = near_query {
        sql.push_str("), hits AS (SELECT rn FROM base WHERE ");
        crate::db_runtime::append_search_match(
            &mut sql, &mut bind_values, &near_value, "COALESCE(file_paths, text_data)",
        );
        // Expand just the seven positions per hit instead of range-joining
        // every hit against the full history. IN merges overlapping windows.
        sql.push_str(
                "), offsets(n) AS (VALUES(-3),(-2),(-1),(0),(1),(2),(3)) \
                 SELECT id, kind, preview, text_data, source_app, file_paths, image_path, image_width, image_height, pinned, group_id, created_at, phrase_title \
                 FROM base WHERE rn IN (SELECT rn + n FROM hits CROSS JOIN offsets)",
            );
    }

    if let Some(cursor) = cursor {
        let pinned = if cursor.pinned { 1_i64 } else { 0_i64 };
        if phrases {
            sql.push_str(" AND (pinned < ? OR (pinned = ? AND COALESCE(phrase_order, id) <
                (SELECT COALESCE(phrase_order, id) FROM items WHERE id=?)))");
        } else {
            sql.push_str(" AND (pinned < ? OR (pinned = ? AND id < ?))");
        }
        bind_values.push(SqlValue::from(pinned));
        bind_values.push(SqlValue::from(pinned));
        bind_values.push(SqlValue::from(cursor.id));
    }

    if !is_near_query {
        sql.push_str(" AND (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0))");
    }
    sql.push_str(&format!(" ORDER BY pinned DESC, {order} DESC LIMIT ?"));
    bind_values.push(SqlValue::from(limit.max(1) as i64 + 1));

    (sql, bind_values)
}

fn db_load_items_page_query(
    conn: &rusqlite::Connection,
    query: &ItemsQuery,
    cursor: Option<ItemsCursor>,
    limit: usize,
) -> rusqlite::Result<(Vec<ClipItem>, Option<ItemsCursor>, bool)> {
    crate::db_runtime::register_protected_text_filter(conn)?;
    let (sql, bind_values) = items_page_query_sql(query, cursor, limit);

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(bind_values.iter()), |row| {
        Ok(DbItem {
            id: row.get(0)?,
            kind: row.get(1)?,
            preview: row.get(2)?,
            text: row.get(3)?,
            rich_text_html: None,
            source_app: row.get(4)?,
            file_paths: row.get(5)?,
            image_path: row.get(6)?,
            image_bytes: None,
            image_width: row.get(7)?,
            image_height: row.get(8)?,
            pinned: row.get(9)?,
            group_id: row.get(10)?,
            created_at: row.get(11)?,
            phrase_title: row.get(12)?,
        })
    })?;

    // SQL interruption and corrupt rows are errors, never successful empty or
    // partial search results.
    let mut items: Vec<ClipItem> = rows
        .map(|row| row.map(row_to_clip_item_summary))
        .collect::<rusqlite::Result<_>>()?;
    let has_more = items.len() > limit.max(1);
    if has_more {
        items.truncate(limit.max(1));
    }
    let next_cursor = items.last().map(|item| ItemsCursor {
        pinned: item.pinned,
        id: item.id,
    });
    Ok((items, next_cursor, has_more))
}

pub(super) fn db_load_items_page(
    query: &ItemsQuery,
    cursor: Option<ItemsCursor>,
    limit: usize,
) -> rusqlite::Result<(Vec<ClipItem>, Option<ItemsCursor>, bool)> {
    with_db(|conn| db_load_items_page_from_connection(conn, query, cursor, limit))
}

fn db_load_items_page_if_latest(
    hwnd: isize,
    tab: usize,
    request_seq: u64,
    query: &ItemsQuery,
    cursor: Option<ItemsCursor>,
    limit: usize,
) -> rusqlite::Result<Option<(Vec<ClipItem>, Option<ItemsCursor>, bool)>> {
    with_db(|conn| run_latest_search(conn, hwnd, tab, request_seq, || {
        db_load_items_page_from_connection(conn, query, cursor, limit)
    }))
}

fn run_latest_search<T>(conn: &rusqlite::Connection, hwnd: isize, tab: usize, request_seq: u64,
    query: impl FnOnce() -> rusqlite::Result<T>) -> rusqlite::Result<Option<T>> {
        if !page_request_is_latest(hwnd, tab, request_seq) {
            return Ok(None);
        }
        struct ResetProgress<'a>(&'a rusqlite::Connection);
        impl Drop for ResetProgress<'_> {
            fn drop(&mut self) {
                self.0.progress_handler(0, None::<fn() -> bool>);
                let _ = self.0.busy_timeout(std::time::Duration::from_secs(5));
            }
        }
        conn.busy_timeout(std::time::Duration::from_millis(50))?;
        conn.progress_handler(500, Some(move || !page_request_is_latest(hwnd, tab, request_seq)));
        let _reset = ResetProgress(conn);
        let result = query();
        if !page_request_is_latest(hwnd, tab, request_seq) {
            return Ok(None);
        }
        result.map(Some)
}

pub(super) fn db_load_vv_popup_items(category: i64, group_id: i64, limit: usize) -> Vec<ClipItem> {
    let query = ItemsQuery {
        manual_tab_id: None, category,
        group_id,
        search_text: String::new(),
        kind_filter: ClipKindFilter::All,
        near_query: None,
    };
    db_load_items_page(&query, None, limit)
        .map(|(items, _, _)| items)
        .unwrap_or_default()
}

pub(super) fn spawn_items_page_load(
    hwnd: HWND,
    tab: usize,
    request_seq: u64,
    app_data_generation: u64,
    query: ItemsQuery,
    cursor: Option<ItemsCursor>,
    reset: bool,
) {
    let hwnd_value = hwnd as isize;
    mark_latest_page_request(hwnd_value, tab, request_seq);
    let task = ItemsPageLoadTask {
        hwnd: hwnd_value,
        tab,
        request_seq,
        app_data_generation,
        query,
        cursor,
        reset,
    };
    let start_worker = items_page_load_queue()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .enqueue(task);
    if start_worker {
        std::thread::spawn(run_items_page_load_worker);
    }
}

fn run_items_page_load_worker() {
    loop {
        let task = items_page_load_queue()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_next();
        let Some(task) = task else {
            return;
        };
        let protection_revision = crate::db_runtime::search_protection_revision().unwrap_or_default();
        let started = Instant::now();
        let loaded =
            crate::db_runtime::with_shared_app_data_generation(task.app_data_generation, || {
                db_load_items_page_if_latest(
                    task.hwnd,
                    task.tab,
                    task.request_seq,
                    &task.query,
                    task.cursor,
                    task.page_size(),
                )
            })
            .unwrap_or(Ok(None));
        let result = match loaded {
            Ok(Some((items, next_cursor, has_more))) => PageLoadResult {
                hwnd: task.hwnd,
                tab: task.tab,
                request_seq: task.request_seq,
                app_data_generation: task.app_data_generation,
                query: task.query,
                reset: task.reset,
                items,
                next_cursor,
                has_more,
                error: None,
                protection_revision: protection_revision.clone(),
            },
            Ok(None) => continue,
            Err(err) => PageLoadResult {
                hwnd: task.hwnd,
                tab: task.tab,
                request_seq: task.request_seq,
                app_data_generation: task.app_data_generation,
                query: task.query,
                reset: task.reset,
                items: Vec::new(),
                next_cursor: task.cursor,
                has_more: false,
                error: Some(err.to_string()),
                protection_revision: protection_revision.clone(),
            },
        };

        if std::env::var_os("ZSCLIP_SEARCH_TRACE").is_some() {
            eprintln!("search seq={} category={} query_chars={} sql_ms={} rows={} error={}",
                task.request_seq, task.tab, result.query.search_text.chars().count(),
                started.elapsed().as_millis(), result.items.len(), result.error.is_some());
        }
        if page_request_is_latest(task.hwnd, task.tab, task.request_seq)
            && platform_window::is_window_alive(task.hwnd)
        {
            if let Ok(mut queue) = page_load_results().lock() {
                queue.retain(|queued| queued.hwnd != task.hwnd || queued.tab != task.tab);
                queue.push_back(result);
            }
            platform_window::post_message(task.hwnd, WM_ITEMS_PAGE_READY, 0, 0);
        }
    }
}

pub(super) fn spawn_startup_data_reconcile(hwnd: HWND, keep_duplicates: bool) {
    let hwnd_value = hwnd as isize;
    std::thread::spawn(move || {
        let protected_cleanup = with_db(crate::db_runtime::purge_protected_items).is_ok();
        let deleted = db_reconcile_dedupe_signatures_impl(0, keep_duplicates).unwrap_or(0);
        if platform_window::is_window_alive(hwnd_value) {
            platform_window::post_message(hwnd_value, WM_STARTUP_DATA_RECONCILED, deleted.max(if protected_cleanup { 1 } else { 0 }), 0);
        }
    });
}

pub(super) unsafe fn apply_ready_page_loads(hwnd: HWND, state: &mut AppState) {
    let expected_generation = state.app_data_generation;
    let _ = crate::db_runtime::with_shared_app_data_generation(expected_generation, || {
        apply_ready_page_loads_locked(hwnd, state);
    });
}

unsafe fn apply_ready_page_loads_locked(hwnd: HWND, state: &mut AppState) {
    let mut changed = false;
    let mut retry_tabs = [false; 2];
    if let Ok(mut queue) = page_load_results().lock() {
        let mut pending = VecDeque::new();
        while let Some(result) = queue.pop_front() {
            if result.hwnd != hwnd as isize {
                pending.push_back(result);
                continue;
            }
            if result.app_data_generation != state.app_data_generation {
                continue;
            }
            if result.tab>=retry_tabs.len()
                || !state.load_state_for_tab(result.tab).accepts_result(result.request_seq,&result.query) {
                continue;
            }
            if result.error.is_none() && crate::db_runtime::search_protection_revision()
                .ok().as_deref() != Some(result.protection_revision.as_str()) {
                let tab=result.tab;
                if state.load_state_for_tab_mut(tab).invalidate_rejected_result(result.request_seq,&result.query) {
                    state.items_for_tab_mut(tab).clear();
                    mark_latest_page_request(hwnd as isize,tab,state.load_state_for_tab(tab).request_seq);
                    retry_tabs[tab]=true;
                }
                continue;
            }
            changed |= state.apply_page_load_result(result);
        }
        *queue = pending;
    }
    for (tab,retry) in retry_tabs.into_iter().enumerate() {
        if !retry {continue;}
        if tab==state.tab_index {
            state.refilter();
            changed=true;
        }
    }
    if changed {
        platform_gdi::invalidate_rect(hwnd, null(), 1);
    }
}

pub(super) fn db_load_item_full(id: i64) -> Option<ClipItem> {
    with_db(|conn| load_item_full(conn, id)).ok()
}

fn load_item_full(conn: &rusqlite::Connection, id: i64) -> rusqlite::Result<ClipItem> {
    conn.query_row(
        "SELECT id, kind, preview, text_data, rich_text_html, COALESCE(source_app, '') as source_app, file_paths, image_data, image_width, image_height, pinned, group_id, image_path, \
         COALESCE(created_at, '') as created_at, phrase_title \
         FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
        params![id],
        |row| {
            Ok(row_to_clip_item(DbItem {
                id: row.get(0)?,
                kind: row.get(1)?,
                preview: row.get(2)?,
                text: row.get(3)?,
                rich_text_html: row.get(4)?,
                source_app: row.get(5)?,
                file_paths: row.get(6)?,
                image_bytes: row.get(7)?,
                image_path: row.get(12)?,
                image_width: row.get(8)?,
                image_height: row.get(9)?,
                pinned: row.get(10)?,
                group_id: row.get(11)?,
                created_at: row.get(13)?,
                phrase_title: row.get(14)?,
            }))
        },
    )
}

pub(super) fn db_load_latest_item_with_signature(category: i64) -> Option<(ClipItem, String)> {
    with_db(|conn| {
        conn.query_row(
            "SELECT id, kind, preview, text_data, rich_text_html, COALESCE(source_app, '') as source_app, file_paths, image_data, image_width, image_height, pinned, group_id, image_path, \
             COALESCE(created_at, '') as created_at, COALESCE(signature, '') as signature, phrase_title \
             FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? ORDER BY id DESC LIMIT 1",
            params![category],
            |row| {
                let item = row_to_clip_item(DbItem {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    preview: row.get(2)?,
                    text: row.get(3)?,
                    rich_text_html: row.get(4)?,
                    source_app: row.get(5)?,
                    file_paths: row.get(6)?,
                    image_bytes: row.get(7)?,
                    image_path: row.get(12)?,
                    image_width: row.get(8)?,
                    image_height: row.get(9)?,
                    pinned: row.get(10)?,
                    group_id: row.get(11)?,
                    created_at: row.get(13)?,
                    phrase_title: row.get(15)?,
                });
                Ok((item, row.get::<_, String>(14)?))
            },
        )
    })
    .ok()
}

pub(super) fn db_latest_item_id(category: i64) -> Option<i64> {
    with_db(|conn| {
        conn.query_row(
            "SELECT id FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? ORDER BY id DESC LIMIT 1",
            params![category],
            |row| row.get::<_, i64>(0),
        )
    })
    .ok()
}

pub(super) fn db_load_lan_origin_metadata(item_id: i64) -> Option<LanOriginMetadata> {
    if item_id <= 0 {
        return None;
    }
    with_db(|conn| {
        conn.query_row(
            "SELECT COALESCE(lan_origin_message_id, ''), COALESCE(lan_origin_device_id, ''), \
             COALESCE(lan_origin_seq, 0), COALESCE(lan_origin_hash, '') \
             FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
            params![item_id],
            |row| {
                let origin_seq_i64: i64 = row.get(2)?;
                Ok(LanOriginMetadata {
                    message_id: row.get(0)?,
                    origin_device_id: row.get(1)?,
                    origin_seq: origin_seq_i64.max(0) as u64,
                    hash: row.get(3)?,
                })
            },
        )
    })
    .ok()
    .filter(|meta| {
        !meta.message_id.trim().is_empty()
            && !meta.origin_device_id.trim().is_empty()
            && meta.origin_seq > 0
            && !meta.hash.trim().is_empty()
    })
}

pub(super) fn db_save_lan_origin_metadata(
    item_id: i64,
    metadata: &LanOriginMetadata,
) -> rusqlite::Result<()> {
    if item_id <= 0 {
        return Ok(());
    }
    with_db_mut(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if crate::db_runtime::lan_receipt_exists(&tx, &metadata.origin_device_id, &metadata.message_id)? {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let updated = tx.execute(
            "UPDATE items SET lan_origin_message_id=?, lan_origin_device_id=?, lan_origin_seq=?, lan_origin_hash=? WHERE id=?
             AND (kind NOT IN ('text','phrase') OR (NOT zsclip_is_protected(COALESCE(NULLIF(text_data,''),preview,'')) AND NOT zsclip_is_protected_html(rich_text_html)))",
            params![
                metadata.message_id.trim(),
                metadata.origin_device_id.trim(),
                metadata.origin_seq as i64,
                metadata.hash.trim(),
                item_id,
            ],
        )?;
        if updated != 1 { return Err(rusqlite::Error::QueryReturnedNoRows); }
        crate::db_runtime::record_lan_receipt(&tx, &metadata.origin_device_id, &metadata.message_id)?;
        tx.commit()?;
        Ok(())
    })
}

pub(super) fn db_insert_item(
    category: i64,
    item: &ClipItem,
    signature: Option<&str>,
) -> rusqlite::Result<i64> {
    db_insert_item_with_lan_origin(category,item,signature,None)
}

pub(super) fn db_insert_item_with_lan_origin(category:i64,item:&ClipItem,signature:Option<&str>,origin:Option<&LanOriginMetadata>) -> rusqlite::Result<i64> {
    let phrase_title = if category == 1 {
        crate::app_core::normalize_phrase_title(&item.phrase_title)
            .map_err(|message| rusqlite::Error::InvalidParameterName(message.into()))?
    } else { String::new() };
    if crate::db_runtime::text_is_protected(&phrase_title) { return Ok(0); }
    if matches!(item.kind, ClipKind::Text | ClipKind::Phrase) && item.text.as_deref().is_some_and(crate::db_runtime::text_is_protected) { return Ok(0); }
    let kind = match item.kind {
        ClipKind::Image => "image",
        ClipKind::Phrase => "phrase",
        ClipKind::Files => "files",
        _ => "text",
    };
    let preview = item.preview.clone();
    let signature = signature.unwrap_or_default().trim().to_string();
    let text_data = item.text.clone();
    let rich_text_html = item.rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html);
    let source_app = item.source_app.clone();
    let file_paths = item.file_paths.as_ref().map(|paths| paths.join("\n"));
    let image_data = item.image_bytes.as_deref();
    let image_path = item.image_path.clone();
    with_db_mut(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(origin) = origin {
            if crate::db_runtime::lan_receipt_exists(&tx, &origin.origin_device_id, &origin.message_id)? {
                return Err(rusqlite::Error::InvalidQuery);
            }
        }
        let inserted = tx.execute(
            "INSERT INTO items(category, kind, preview, signature, text_data, rich_text_html, source_app, file_paths, image_data, image_path, image_width, image_height, pinned, group_id, lan_origin_message_id,lan_origin_device_id,lan_origin_seq,lan_origin_hash,phrase_title)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19
             WHERE ?2 NOT IN ('text','phrase') OR NOT zsclip_is_protected(COALESCE(NULLIF(?5,''),?3,''))",
            params![
                category,
                kind,
                preview,
                signature,
                text_data,
                rich_text_html,
                source_app,
                file_paths,
                image_data,
                image_path,
                item.image_width as i64,
                item.image_height as i64,
                if item.pinned { 1 } else { 0 },
                item.group_id,
                origin.map(|origin|origin.message_id.as_str()).unwrap_or(""),
                origin.map(|origin|origin.origin_device_id.as_str()).unwrap_or(""),
                origin.map(|origin|origin.origin_seq as i64).unwrap_or(0),
                origin.map(|origin|origin.hash.as_str()).unwrap_or(""),
                phrase_title,
            ],
        )?;
        let id = if inserted == 0 { 0 } else { tx.last_insert_rowid() };
        if inserted > 0 {
            if let Some(origin) = origin {
                crate::db_runtime::record_lan_receipt(&tx, &origin.origin_device_id, &origin.message_id)?;
            }
        }
        tx.commit()?;
        Ok(id)
    })
}

pub(super) fn db_find_duplicate_item_ids(
    category: i64,
    item: &ClipItem,
    signature: &str,
) -> Vec<i64> {
    // Explicit phrases are user-owned entries, even when their bodies match.
    if category == 1 { return Vec::new(); }
    if !signature.trim().is_empty() {
        let found = with_db(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? AND signature=? ORDER BY pinned DESC, id DESC",
            )?;
            let rows = stmt.query_map(params![category, signature], |row| row.get::<_, i64>(0))?;
            Ok(rows.filter_map(|row| row.ok()).collect::<Vec<i64>>())
        })
        .unwrap_or_default();
        if !found.is_empty() {
            return found;
        }
    }

    match item.kind {
        ClipKind::Text | ClipKind::Phrase => item
            .text
            .as_ref()
            .map(|text| {
                with_db(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT id FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? AND kind IN ('text','phrase') AND COALESCE(text_data, '')=? AND COALESCE(rich_text_html,'')=? ORDER BY pinned DESC, id DESC",
                    )?;
                    let rows =
                        stmt.query_map(params![category, text, item.rich_text_html.as_deref().unwrap_or("")], |row| row.get::<_, i64>(0))?;
                    Ok(rows.filter_map(|row| row.ok()).collect::<Vec<i64>>())
                })
                .unwrap_or_default()
            })
            .unwrap_or_default(),
        ClipKind::Files => item
            .file_paths
            .as_ref()
            .map(|paths| {
                let joined = paths.join("\n");
                with_db(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT id FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? AND kind='files' AND COALESCE(file_paths, '')=? ORDER BY pinned DESC, id DESC",
                    )?;
                    let rows =
                        stmt.query_map(params![category, joined], |row| row.get::<_, i64>(0))?;
                    Ok(rows.filter_map(|row| row.ok()).collect::<Vec<i64>>())
                })
                .unwrap_or_default()
            })
            .unwrap_or_default(),
        ClipKind::Image => Vec::new(),
    }
}

pub(super) fn db_item_is_pinned(item_id: i64) -> bool {
    with_db(|conn| {
        conn.query_row(
            "SELECT pinned FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
            params![item_id],
            |row| row.get::<_, i64>(0),
        )
    })
    .map(|value| value == 1)
    .unwrap_or(false)
}

pub(super) fn db_latest_item_signature(category: i64) -> Option<String> {
    with_db(|conn| {
        conn.query_row(
            "SELECT COALESCE(signature, '') FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? ORDER BY id DESC LIMIT 1",
            params![category],
            |row| row.get::<_, String>(0),
        )
    })
    .ok()
    .map(|value| value.trim().to_string())
    .filter(|value| !value.is_empty())
}

pub(super) fn db_reconcile_dedupe_signatures(
    category: i64,
    keep_duplicates: bool,
) -> rusqlite::Result<usize> {
    db_reconcile_dedupe_signatures_impl(category, keep_duplicates)
}

fn db_reconcile_dedupe_signatures_impl(
    category: i64,
    keep_duplicates: bool,
) -> rusqlite::Result<usize> {
    if category == 1 { return Ok(0); }
    let deleted = with_db_mut(|conn| {
        let rows = {
            let mut stmt = conn.prepare(
                "SELECT id, kind, preview, \
                 CASE WHEN COALESCE(signature, '')='' THEN text_data ELSE NULL END as text_data, \
                 COALESCE(source_app, '') as source_app, \
                 CASE WHEN COALESCE(signature, '')='' THEN file_paths ELSE NULL END as file_paths, \
                 CASE WHEN COALESCE(signature, '')='' THEN image_data ELSE NULL END as image_data, \
                 CASE WHEN COALESCE(signature, '')='' THEN image_path ELSE NULL END as image_path, \
                 image_width, image_height, pinned, group_id, \
                 COALESCE(created_at, '') as created_at, COALESCE(signature, '') as signature, phrase_title, rich_text_html \
                 FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? ORDER BY id DESC",
            )?;
            let mapped = stmt.query_map(params![category], |row| {
                let item = row_to_clip_item(DbItem {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    preview: row.get(2)?,
                    text: row.get(3)?,
                    rich_text_html: row.get(15)?,
                    source_app: row.get(4)?,
                    file_paths: row.get(5)?,
                    image_bytes: row.get(6)?,
                    image_path: row.get(7)?,
                    image_width: row.get(8)?,
                    image_height: row.get(9)?,
                    pinned: row.get(10)?,
                    group_id: row.get(11)?,
                    created_at: row.get(12)?,
                    phrase_title: row.get(14)?,
                });
                Ok((item.id, item.pinned, row.get::<_, String>(13)?, item))
            })?;
            mapped.filter_map(Result::ok).collect::<Vec<_>>()
        };
        let mut updates = Vec::<(i64, String)>::new();
        let mut groups = HashMap::<String, (Vec<i64>, Vec<i64>)>::new();
        for (id, pinned, stored_signature, item) in rows {
            let signature = dedupe_signature_for_item(&item, &stored_signature);
            if signature.trim().is_empty() {
                continue;
            }
            let stored = stored_signature.trim();
            if stored != signature {
                updates.push((id, signature.clone()));
            }
            let entry = groups.entry(signature).or_default();
            if pinned {
                entry.0.push(id);
            } else {
                entry.1.push(id);
            }
        }

        let mut delete_ids = Vec::<i64>::new();
        if !keep_duplicates {
            for (_signature, (pinned_ids, nonpinned_ids)) in groups {
                if !pinned_ids.is_empty() {
                    delete_ids.extend(nonpinned_ids);
                } else if nonpinned_ids.len() > 1 {
                    delete_ids.extend(nonpinned_ids.into_iter().skip(1));
                }
            }
        }

        let mut deleted_image_paths = Vec::<String>::new();
        let tx = conn.unchecked_transaction()?;
        for (id, signature) in &updates {
            tx.execute(
                "UPDATE items SET signature=? WHERE id=?",
                params![signature, id],
            )?;
        }
        for id in &delete_ids {
            let mut stmt = tx.prepare(
                "SELECT image_path FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=? AND image_path IS NOT NULL AND TRIM(image_path)<>''",
            )?;
            let rows = stmt.query_map(params![id], |row| row.get::<_, Option<String>>(0))?;
            deleted_image_paths.extend(rows.filter_map(|row| row.ok().flatten()));
            tx.execute("DELETE FROM items WHERE id=?", params![id])?;
        }
        tx.commit()?;
        remove_stored_image_files(conn, deleted_image_paths);
        Ok(delete_ids.len())
    })?;

    schedule_storage_maintenance();
    Ok(deleted)
}

pub(super) fn db_promote_item_to_top(item_id: i64) -> rusqlite::Result<i64> {
    with_db_mut(|conn| {
        let tx = conn.unchecked_transaction()?;
        let (
            category,
            kind,
            preview,
            signature,
            text_data,
            rich_text_html,
            source_app,
            file_paths,
            image_data,
            image_path,
            image_width,
            image_height,
            pinned,
            group_id,
            created_at,
        ) = tx.query_row(
            "SELECT category, kind, preview, COALESCE(signature, ''), text_data, rich_text_html, COALESCE(source_app, ''), file_paths, image_data, image_path, image_width, image_height, pinned, group_id, COALESCE(created_at, CURRENT_TIMESTAMP)
             FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
            params![item_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<Vec<u8>>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, i64>(11)?,
                    row.get::<_, i64>(12)?,
                    row.get::<_, i64>(13)?,
                    row.get::<_, String>(14)?,
                ))
            },
        )?;

        tx.execute(
            "INSERT INTO items(category, kind, preview, signature, text_data, rich_text_html, source_app, file_paths, image_data, image_path, image_width, image_height, pinned, group_id, created_at)
             VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                category,
                kind,
                preview,
                signature,
                text_data,
                rich_text_html,
                source_app,
                file_paths,
                image_data,
                image_path,
                image_width,
                image_height,
                pinned,
                group_id,
                created_at,
            ],
        )?;
        let new_id = tx.last_insert_rowid();
        tx.execute("UPDATE items SET phrase_title=(SELECT phrase_title FROM items WHERE id=?1) WHERE id=?2", params![item_id,new_id])?;
        tx.execute("UPDATE items SET lan_origin_message_id=(SELECT lan_origin_message_id FROM items WHERE id=?1),lan_origin_device_id=(SELECT lan_origin_device_id FROM items WHERE id=?1),lan_origin_seq=(SELECT lan_origin_seq FROM items WHERE id=?1),lan_origin_hash=(SELECT lan_origin_hash FROM items WHERE id=?1) WHERE id=?2",params![item_id,new_id])?;
        crate::clip_tags::transfer(&tx, &[item_id], new_id)?;
        tx.execute("DELETE FROM items WHERE id=?", params![item_id])?;
        tx.commit()?;
        Ok(new_id)
    })
}

pub(super) fn db_update_item_pinned(id: i64, pinned: bool) -> rusqlite::Result<()> {
    with_db(|conn| {
        conn.execute(
            "UPDATE items SET pinned=? WHERE id=?",
            params![if pinned { 1 } else { 0 }, id],
        )?;
        Ok(())
    })
}

const HISTORY_PAYLOAD_BUDGET: u64 = 512 * 1024 * 1024;

fn history_row_should_prune(index: usize, max_items: usize, total_bytes: u64) -> bool {
    max_items > 0 && (index >= max_items || (index > 0 && total_bytes > HISTORY_PAYLOAD_BUDGET))
}

pub(super) fn db_prune_items(category: i64, max_items: usize) {
    if max_items > 0 {
        let _ = with_db(|conn| {
            let mut stmt = conn.prepare("SELECT id, image_path,
                COALESCE(length(CAST(text_data AS BLOB)),0) + COALESCE(length(CAST(rich_text_html AS BLOB)),0) + COALESCE(length(image_data),0)
                FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? AND pinned=0 ORDER BY id DESC")?;
            let rows = stmt
                .query_map([category], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(stmt);
            let mut total = 0u64;
            let mut paths = Vec::new();
            for (index, (id, path, bytes)) in rows.into_iter().enumerate() {
                let file_bytes = path
                    .as_ref()
                    .and_then(|p| fs::metadata(p).ok())
                    .map(|m| m.len())
                    .unwrap_or(0);
                total = total
                    .saturating_add(bytes.max(0) as u64)
                    .saturating_add(file_bytes);
                if history_row_should_prune(index, max_items, total) {
                    conn.execute("DELETE FROM items WHERE id=? AND pinned=0", [id])?;
                    if let Some(path) = path {
                        paths.push(path);
                    }
                }
            }
            remove_stored_image_files(conn, paths);
            Ok(())
        });
    }
    schedule_storage_maintenance();
}

fn schedule_storage_maintenance() {
    if cfg!(test) {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 60
        || LAST
            .compare_exchange(last, now, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    let generation = crate::db_runtime::current_app_data_generation();
    std::thread::spawn(move || {
        crate::db_runtime::with_shared_app_data_generation(generation, || {
            let _ = db_cleanup_orphan_image_files();
            let _ = with_db(|conn| {
                // PASSIVE never waits for readers; completed WAL frames can be reused.
                conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);")
            });
        });
    });
}

pub(super) fn db_delete_item(id: i64) -> rusqlite::Result<()> {
    with_db(|conn| {
        let paths = collect_image_paths_for_delete(
            conn,
            "SELECT image_path FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
            &[&id],
        )?;
        conn.execute("DELETE FROM items WHERE id=?", params![id])?;
        remove_stored_image_files(conn, paths);
        Ok(())
    })
}

pub(super) fn db_delete_unpinned_items(category: i64) -> rusqlite::Result<usize> {
    with_db(|conn| {
        let paths = collect_image_paths_for_delete(
            conn,
            "SELECT image_path FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND category=? AND pinned=0",
            &[&category],
        )?;
        let affected = conn.execute(
            "DELETE FROM items WHERE category=? AND pinned=0",
            params![category],
        )?;
        remove_stored_image_files(conn, paths);
        Ok(affected)
    })
}

pub(super) fn db_load_groups(category: i64) -> Vec<ClipGroup> {
    with_db(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, category, name FROM clip_groups WHERE category=? ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = stmt.query_map([category], |row| {
            Ok(ClipGroup {
                id: row.get(0)?,
                category: row.get(1)?,
                name: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|row| row.ok()).collect())
    })
    .unwrap_or_default()
}

pub(super) fn db_delete_group(group_id: i64) -> rusqlite::Result<()> {
    with_db_mut(|conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE items SET group_id=0 WHERE group_id=?",
            params![group_id],
        )?;
        tx.execute("DELETE FROM clip_groups WHERE id=?", params![group_id])?;
        tx.commit()?;
        Ok(())
    })
}

pub(super) fn db_set_groups_order(category: i64, group_ids: &[i64]) -> rusqlite::Result<()> {
    with_db_mut(|conn| {
        let tx = conn.unchecked_transaction()?;
        for (idx, gid) in group_ids.iter().enumerate() {
            tx.execute(
                "UPDATE clip_groups SET sort_order=? WHERE id=? AND category=?",
                params![idx as i64 + 1, *gid, category],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

pub(super) fn db_assign_group(item_ids: &[i64], group_id: i64) -> rusqlite::Result<()> {
    with_db_mut(|conn| {
        let tx = conn.unchecked_transaction()?;
        for item_id in item_ids {
            tx.execute(
                "UPDATE items SET group_id=? WHERE id=?",
                params![group_id, item_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

pub(super) fn db_rename_group(
    category: i64,
    group_id: i64,
    new_name: &str,
) -> rusqlite::Result<()> {
    with_db(|conn| {
        conn.execute(
            "UPDATE clip_groups SET name=? WHERE id=? AND category=?",
            params![new_name, group_id, category],
        )?;
        Ok(())
    })
}

pub(super) fn db_create_named_group(category: i64, name: &str, item_ids: &[i64]) -> rusqlite::Result<ClipGroup> {
    with_db_mut(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO clip_groups(category, name, sort_order)
             SELECT ?1, ?2, COALESCE(MAX(sort_order), 0) + 1 FROM clip_groups WHERE category=?1",
            params![category, name],
        )?;
        let id = tx.last_insert_rowid();
        for item_id in item_ids {
            if tx.execute("UPDATE items SET group_id=?1 WHERE id=?2 AND category=?3",
                          params![id, item_id, category])? != 1 {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        tx.commit()?;
        Ok(ClipGroup {
            id,
            category,
            name: name.to_string(),
        })
    })
}

pub(super) fn db_update_item_text(item_id: i64, new_text: &str) -> rusqlite::Result<()> {
    if crate::db_runtime::text_is_protected(new_text) { return Err(rusqlite::Error::InvalidQuery); }
    let preview: String = new_text.chars().take(120).collect();
    with_db(|conn| {
        conn.execute(
            "UPDATE items SET text_data=?1, preview=?2, rich_text_html=NULL, signature='', lan_origin_message_id='', lan_origin_device_id='', lan_origin_seq=0, lan_origin_hash='' WHERE id=?3 AND NOT zsclip_is_protected(?1)",
            params![new_text, preview, item_id],
        )?;
        Ok(())
    })
}

pub(super) fn db_item_text(item_id: i64) -> rusqlite::Result<String> {
    with_db(|conn| {
        conn.query_row(
            "SELECT COALESCE(text_data,'') FROM items WHERE (kind NOT IN ('text','phrase') OR (zsclip_is_protected(COALESCE(NULLIF(text_data, ''), preview, ''))=0 AND zsclip_is_protected_html(rich_text_html)=0 AND zsclip_is_protected(phrase_title)=0)) AND id=?",
            [item_id],
            |row| row.get(0),
        )
    })
}

pub(super) fn db_create_phrase(group: i64, title: &str, body: &str) -> Result<i64, String> {
    let title = crate::app_core::normalize_phrase_title(title)?;
    if body.trim().is_empty() {
        return Err("请输入短语正文".into());
    }
    with_db(|db| {
        let changed = db.execute(
            "INSERT INTO items(category,kind,preview,text_data,phrase_title,group_id)
             SELECT 1,'phrase',substr(?1,1,120),?1,?2,?3
             WHERE NOT zsclip_is_protected(?1) AND NOT zsclip_is_protected(?2)
             AND (?3=0 OR EXISTS(SELECT 1 FROM clip_groups WHERE id=?3 AND category=1))",
            params![body, title, group],
        )?;
        if changed == 0 { return Err(rusqlite::Error::QueryReturnedNoRows); }
        Ok(db.last_insert_rowid())
    }).map_err(|_| "短语受保护、分组已变更或保存失败".to_string())
}

/// Rotate existing positions, never record IDs. An old page, a move across
/// pin boundaries, or a concurrent group change cancels the entire operation.
pub(super) fn db_move_phrase(ids: &[i64], down: bool, group: i64, pinned: bool) -> rusqlite::Result<()> {
    if ids.len() < 2 { return Err(rusqlite::Error::InvalidQuery); }
    with_db_mut(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut keys = Vec::with_capacity(ids.len());
        {
            let mut read = tx.prepare("SELECT COALESCE(phrase_order,id) FROM items
                WHERE id=?1 AND category=1 AND group_id=?2 AND pinned=?3")?;
            for id in ids {
                let key: i64 = read.query_row(params![id, group, pinned], |row| row.get(0))?;
                if keys.last().is_some_and(|previous| *previous <= key) {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                keys.push(key);
            }
        }
        if down { keys.rotate_right(1); } else { keys.rotate_left(1); }
        {
            let mut write = tx.prepare("UPDATE items SET phrase_order=?1 WHERE id=?2 AND category=1")?;
            for (id, key) in ids.iter().zip(keys) {
                write.execute(params![key, id])?;
            }
        }
        tx.commit()
    })
}

pub(super) fn db_save_phrase(item_id: i64, title: &str, body: &str) -> Result<(), String> {
    let title = crate::app_core::normalize_phrase_title(title)?.to_string();
    if crate::db_runtime::text_is_protected(&title) || crate::db_runtime::text_is_protected(body) {
        return Err("受保护内容不能保存到常用短语".into());
    }
    with_db(|conn| {
        let changed = conn.execute(
            "UPDATE items SET phrase_title=?1, preview=substr(?2,1,120),
             rich_text_html=CASE WHEN COALESCE(text_data,'')=?2 THEN rich_text_html ELSE NULL END,
             signature=CASE WHEN COALESCE(text_data,'')=?2 THEN signature ELSE '' END,
             text_data=?2 WHERE id=?3 AND category=1 AND kind='phrase'
             AND NOT zsclip_is_protected(COALESCE(text_data,'')) AND NOT zsclip_is_protected_html(rich_text_html)",
            params![title, body, item_id],
        )?;
        if changed == 0 { return Err(rusqlite::Error::QueryReturnedNoRows); }
        Ok(())
    }).map_err(|_| "短语不存在、已受保护或保存失败，请重新打开后重试".to_string())
}

fn insert_text_phrase(conn: &rusqlite::Connection, item: &ClipItem) -> rusqlite::Result<i64> {
    let title = crate::app_core::normalize_phrase_title(&item.phrase_title)
        .map_err(|reason| rusqlite::Error::InvalidParameterName(reason.into()))?;
    let body = item.text.as_deref().unwrap_or(&item.preview);
    let html = item.rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html);
    let group = if item.kind == ClipKind::Phrase { item.group_id } else { 0 };
    let inserted = conn.execute(
        "INSERT INTO items(category,kind,preview,text_data,rich_text_html,phrase_title,source_app,pinned,group_id)
         SELECT 1,'phrase',?1,?2,?3,?4,?5,?6,?7 WHERE NOT zsclip_is_protected(?4)
           AND NOT zsclip_is_protected(COALESCE(NULLIF(?2,''),?1,''))",
        params![item.preview, body, html, title, item.source_app, item.pinned, group],
    )?;
    Ok(if inserted == 0 { 0 } else { conn.last_insert_rowid() })
}

pub(super) fn db_add_phrase_from_item(item: &ClipItem) -> rusqlite::Result<i64> {
    with_db(|conn| match item.kind {
        ClipKind::Image => crate::db_runtime::copy_image_to_phrases(conn, item.id),
        _ => insert_text_phrase(conn, item),
    })
}

pub(super) fn db_add_selected_phrases(items: &[ClipItem]) -> rusqlite::Result<()> {
    with_db_mut(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for item in items {
            if item.kind == ClipKind::Image {
                crate::db_runtime::copy_image_to_phrases(&tx, item.id)?;
            } else {
                let full = load_item_full(&tx, item.id)?;
                if insert_text_phrase(&tx, &full)? == 0 {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
            }
        }
        tx.commit()
    })
}

pub(super) fn reload_state_from_db(state: &mut AppState) -> bool {
    let expected_generation = state.app_data_generation;
    crate::db_runtime::with_shared_app_data_generation(expected_generation, || {
        reload_state_from_db_locked(state)
    })
    .unwrap_or(false)
}

fn reload_state_from_db_locked(state: &mut AppState) -> bool {
    ensure_db();
    let mut settings_changed = false;
    state.clear_payload_cache();
    state.record_groups = db_load_groups(0);
    state.phrase_groups = db_load_groups(1);
    if state.settings.vv_source_tab > 1 {
        state.settings.vv_source_tab = 0;
        settings_changed = true;
    }
    let vv_groups = state.groups_for_tab(state.settings.vv_source_tab);
    if state.settings.vv_group_id > 0
        && !vv_groups
            .iter()
            .any(|group| group.id == state.settings.vv_group_id)
    {
        state.settings.vv_group_id = 0;
        settings_changed = true;
    }
    for idx in 0..state.tab_group_filters.len() {
        let gid = state.tab_group_filters[idx];
        if gid > 0
            && !state
                .groups_for_tab(idx)
                .iter()
                .any(|group| group.id == gid)
        {
            state.tab_group_filters[idx] = 0;
        }
    }
    if state.tab_index < state.tab_group_filters.len() {
        state.current_group_filter = state.tab_group_filters[state.tab_index];
    }
    state.clear_selection();
    state.scroll_y = 0;
    state.invalidate_all_queries();
    state.refilter();
    settings_changed
}

#[cfg(test)]
#[path = "search_phrase_tests.rs"]
mod search_phrase_tests;

#[cfg(test)]
mod tests {
    use super::*;
    fn receipt_origin(message: &str) -> LanOriginMetadata {
        LanOriginMetadata { message_id: message.into(), origin_device_id: "receipt-phone".into(), origin_seq: 1, hash: "crc:12345678".into() }
    }

    #[test]
    fn lan_receipts_keep_same_text_messages_after_reopen_and_reject_changed_replay() {
        let root = std::env::var_os("ZSCLIP_TEST_TEMP_ROOT").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = root.join(format!("zsclip-lan-receipts-{nonce}.db"));
        let first = receipt_origin("receipt-a");
        let second = receipt_origin("receipt-b");
        let id = crate::db_runtime::with_test_db_path(&path, || {
            let base = insert_item(0,"text","receipt synthetic text",0,"2026-09-26 10:00:00")?;
            let item = db_load_item_full(base).unwrap();
            let id = db_insert_item_with_lan_origin(0,&item,Some("receipt-signature"),Some(&first))?;
            db_save_lan_origin_metadata(id,&second)?;
            assert_eq!(db_load_lan_origin_metadata(id),Some(second.clone()));
            Ok(id)
        }).unwrap();
        crate::db_runtime::with_test_db_path(&path, || {
            assert!(crate::db_runtime::has_lan_receipt(&first.origin_device_id,&first.message_id)?);
            assert!(crate::db_runtime::has_lan_receipt(&second.origin_device_id,&second.message_id)?);
            let mut changed = db_load_item_full(id).unwrap();
            changed.text = Some("different synthetic replay text".into());
            assert!(db_insert_item_with_lan_origin(0,&changed,None,Some(&first)).is_err());
            assert!(db_save_lan_origin_metadata(id,&first).is_err());
            assert_eq!(db_load_lan_origin_metadata(id),Some(second.clone()));
            assert_eq!(db_load_item_full(id).unwrap().text.as_deref(),Some("receipt synthetic text"));
            Ok(())
        }).unwrap();
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn lan_receipt_storage_failure_rolls_back_new_item_and_existing_origin() {
        crate::db_runtime::with_test_db(|| {
            let base = insert_item(0,"text","receipt rollback synthetic",0,"2026-09-26 10:00:00")?;
            let item = db_load_item_full(base).unwrap();
            let origin = receipt_origin("receipt-storage-failure");
            with_db(|conn| conn.execute_batch("CREATE TRIGGER fail_lan_receipt BEFORE INSERT ON lan_receipts BEGIN SELECT RAISE(ABORT,'synthetic receipt storage failure'); END;"))?;
            assert!(db_insert_item_with_lan_origin(0,&item,None,Some(&origin)).is_err());
            assert!(db_save_lan_origin_metadata(base,&origin).is_err());
            assert!(db_load_lan_origin_metadata(base).is_none());
            assert!(!crate::db_runtime::has_lan_receipt(&origin.origin_device_id,&origin.message_id)?);
            assert_eq!(with_db(|conn|conn.query_row("SELECT COUNT(*) FROM items",[],|row|row.get::<_,i64>(0)))?,1);
            with_db(|conn|conn.execute_batch("DROP TRIGGER fail_lan_receipt;"))?;
            db_save_lan_origin_metadata(base,&origin)?;
            assert!(crate::db_runtime::has_lan_receipt(&origin.origin_device_id,&origin.message_id)?);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn lan_receipts_are_bounded_and_do_not_store_payload_columns() {
        crate::db_runtime::with_test_db(|| {
            with_db_mut(|conn| {
                let tx = conn.transaction()?;
                for n in 0..4097 { crate::db_runtime::record_lan_receipt(&tx,"bounded-phone",&format!("message-{n}"))?; }
                tx.commit()
            })?;
            assert!(!crate::db_runtime::has_lan_receipt("bounded-phone","message-0")?);
            assert!(crate::db_runtime::has_lan_receipt("bounded-phone","message-4096")?);
            assert_eq!(with_db(|conn|conn.query_row("SELECT COUNT(*) FROM lan_receipts",[],|row|row.get::<_,i64>(0)))?,4096);
            let columns = with_db(|conn| {
                let mut statement = conn.prepare("PRAGMA table_info(lan_receipts)")?;
                let rows = statement.query_map([],|row|row.get::<_,String>(1))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })?;
            assert_eq!(columns,["origin_device_id","message_id","received_at_ms"]);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn received_origin_is_atomic_and_survives_history_promotion() {
        crate::db_runtime::with_test_db(|| {
            let base=insert_item(0,"text","origin identity",0,"2026-09-26 10:00:00")?;
            let item=db_load_item_full(base).unwrap();
            let origin=LanOriginMetadata {message_id:"phone-original-message".into(),origin_device_id:"phone-original".into(),origin_seq:555,hash:format!("text:sha256:{}","b".repeat(64))};
            let id=db_insert_item_with_lan_origin(0,&item,Some("origin-synthetic"),Some(&origin))?;
            assert_eq!(db_load_lan_origin_metadata(id),Some(origin.clone()));
            let promoted=db_promote_item_to_top(id)?;
            assert_eq!(db_load_lan_origin_metadata(promoted),Some(origin.clone()));
            let mut settings=AppSettings::default();settings.lan_device_id="pc".into();
            let latest=lan_latest_envelope_from_item(&settings,&db_load_item_full(promoted).unwrap(),"local-crc").unwrap();
            assert_eq!(latest.origin_device_id,origin.origin_device_id);assert_eq!(latest.message_id,origin.message_id);assert_eq!(latest.hash,origin.hash);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn protected_queries_hide_legacy_plaintext_from_summary_search_and_full_load() {
        crate::db_runtime::with_test_protected_texts(&["synthetic-db-secret"], || {
            crate::db_runtime::with_test_db(|| {
                let secret = insert_item(0, "text", "synthetic-db-secret", 0, "2026-09-26 10:00:00")?;
                insert_item(0, "text", "ordinary", 0, "2026-09-26 10:00:00")?;
                assert!(db_load_item_full(secret).is_none());
                for search in ["", "synthetic-db-secret"] {
                    let query = ItemsQuery { manual_tab_id: None, category: 0, group_id: 0, search_text: search.into(), kind_filter: ClipKindFilter::All, near_query: None };
                    let (items, _, _) = db_load_items_page(&query, None, 20)?;
                    assert!(items.iter().all(|item| item.id != secret));
                }
                let ordinary = db_load_latest_item_with_signature(0).unwrap().0;
                let mut candidate = ordinary.clone(); candidate.text = Some("synthetic-db-secret".into());
                assert_eq!(db_insert_item(1, &candidate, None)?, 0);
                let origin = receipt_origin("protected-message");
                assert_eq!(db_insert_item_with_lan_origin(0,&candidate,None,Some(&origin))?,0);
                assert!(db_save_lan_origin_metadata(secret,&origin).is_err());
                assert!(!crate::db_runtime::has_lan_receipt(&origin.origin_device_id,&origin.message_id)?);
                assert!(db_update_item_text(ordinary.id, "synthetic-db-secret").is_err());
                Ok(())
            }).unwrap();
        });
    }

    #[test]
    fn history_budget_keeps_latest_and_respects_unlimited() {
        assert!(!history_row_should_prune(
            0,
            200,
            HISTORY_PAYLOAD_BUDGET + 1
        ));
        assert!(history_row_should_prune(1, 200, HISTORY_PAYLOAD_BUDGET + 1));
        assert!(!history_row_should_prune(199, 200, 100));
        assert!(history_row_should_prune(200, 200, 100));
        assert!(!history_row_should_prune(999, 0, u64::MAX));
    }

    #[test]
    fn history_prune_preserves_pinned_and_phrases() {
        crate::db_runtime::with_test_db(|| {
            let old = insert_item(0, "text", "old", 0, "2026-09-12 10:00:00")?;
            let pinned = insert_item(0, "text", "pinned", 0, "2026-09-12 10:01:00")?;
            db_update_item_pinned(pinned, true)?;
            let phrase = insert_item(1, "phrase", "phrase", 0, "2026-09-12 10:02:00")?;
            let latest = insert_item(0, "text", "latest", 0, "2026-09-12 10:03:00")?;
            db_prune_items(0, 1);
            assert!(db_load_item_full(old).is_none());
            assert!(db_load_item_full(pinned).is_some());
            assert!(db_load_item_full(phrase).is_some());
            assert!(db_load_item_full(latest).is_some());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn deleting_history_keeps_image_referenced_by_phrase() {
        crate::db_runtime::with_test_db(|| {
            let path = data_dir().join("images").join("shared-retention-test.bmp");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"shared-image-fixture").unwrap();
            let history = insert_item(0, "image", "shared", 0, "2026-09-12 11:00:00")?;
            let phrase = insert_item(1, "image", "saved", 0, "2026-09-12 11:01:00")?;
            with_db(|conn| {
                conn.execute(
                    "UPDATE items SET image_path=? WHERE id IN (?,?)",
                    params![path.to_string_lossy().as_ref(), history, phrase],
                )?;
                Ok(())
            })?;
            db_delete_item(history)?;
            assert!(path.exists());
            db_delete_item(phrase)?;
            assert!(!path.exists());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn sized_preview_uses_shared_pixels_and_keeps_full_resolution_for_paste() {
        let path = std::env::temp_dir().join(format!("zsclip-sized-{}.png", std::process::id()));
        let source = [80, 40, 20, 128].repeat(512 * 256);
        write_image_bytes_to_path(&path, &source, 512, 256).unwrap();
        let name = path.to_str().unwrap();
        let frame = load_preview_frame(71, Some(name), PreviewBounds::new(256, 32)).unwrap();
        assert_eq!((frame.width(), frame.height()), (64, 32));
        assert_eq!(frame.decoded_bytes(), 64 * 32 * 4);
        assert_eq!(&frame.premultiplied_bgra8()[..4], &[10, 20, 40, 128]);
        let mut cache = super::super::state::ImageThumbnailCache::default();
        cache.put(71, frame.clone());
        let hit = cache.get(71).unwrap();
        assert!(std::ptr::eq(frame.premultiplied_bgra8(), hit.premultiplied_bgra8()));
        assert_eq!(&crate::ui::preview_pixels(&frame, 0xffffff)[..4], &[137, 147, 167, 255]);
        assert_eq!(load_image_bytes_from_path(name).unwrap(), (source, 512, 256));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn malformed_image_dimensions_do_not_panic_thumbnail_worker() {
        assert!(build_image_thumbnail_rgba(&[0; 4], 100, 100, PreviewBounds::new(96, 96)).is_none());
        assert!(build_image_thumbnail_rgba(&[0; 4], usize::MAX, 2, PreviewBounds::new(96, 96)).is_none());
    }

    fn page_load_task(hwnd: isize, tab: usize, request_seq: u64) -> ItemsPageLoadTask {
        ItemsPageLoadTask {
            hwnd,
            tab,
            request_seq,
            app_data_generation: crate::db_runtime::current_app_data_generation(),
            query: ItemsQuery {
                manual_tab_id: None, category: tab as i64,
                group_id: 0,
                search_text: format!("request-{request_seq}"),
                kind_filter: ClipKindFilter::All,
                near_query: None,
            },
            cursor: None,
            reset: true,
        }
    }

    fn insert_item(
        category: i64,
        kind: &str,
        preview: &str,
        group_id: i64,
        created_at: &str,
    ) -> rusqlite::Result<i64> {
        with_db_mut(|conn| {
            conn.execute(
                "INSERT INTO items(category, kind, preview, signature, text_data, source_app, group_id, created_at) VALUES(?, ?, ?, ?, ?, '', ?, ?)",
                rusqlite::params![
                    category,
                    kind,
                    preview,
                    format!("{kind}:{preview}:{created_at}"),
                    preview,
                    group_id,
                    created_at
                ],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    #[test]
    fn db_load_items_page_filters_by_virtual_clip_kind() {
        crate::db_runtime::with_test_db(|| {
            insert_item(0, "text", "alpha", 0, "2026-07-01 10:00:00")?;
            let image_id = insert_item(0, "image", "beta image", 0, "2026-07-01 10:01:00")?;
            insert_item(0, "files", "gamma file", 0, "2026-07-01 10:02:00")?;

            let query = ItemsQuery {
                manual_tab_id: None, category: 0,
                group_id: 0,
                search_text: String::new(),
                kind_filter: ClipKindFilter::Image,
                near_query: None,
            };
            let (items, _, _) = db_load_items_page(&query, None, 20)?;
            assert_eq!(
                items.iter().map(|item| item.id).collect::<Vec<_>>(),
                vec![image_id]
            );
            assert_eq!(items[0].kind, ClipKind::Image);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn db_load_items_page_near_query_returns_time_neighbors() {
        crate::db_runtime::with_test_db(|| {
            let mut ids = Vec::new();
            for index in 0..8 {
                let label = if index == 4 {
                    "target invoice"
                } else {
                    "plain row"
                };
                ids.push(insert_item(
                    0,
                    "text",
                    &format!("{label} {index}"),
                    0,
                    &format!("2026-07-01 10:0{index}:00"),
                )?);
            }

            let query = ItemsQuery {
                manual_tab_id: None, category: 0,
                group_id: 0,
                search_text: "附近:invoice".to_string(),
                kind_filter: ClipKindFilter::All,
                near_query: Some("invoice".to_string()),
            };
            let (items, _, _) = db_load_items_page(&query, None, 20)?;
            let returned = items.iter().map(|item| item.id).collect::<Vec<_>>();
            assert_eq!(
                returned,
                ids[1..=7].iter().rev().copied().collect::<Vec<_>>()
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn item_page_load_queue_coalesces_pending_requests_and_stops_when_empty() {
        let mut queue = ItemsPageLoadQueue::default();

        assert!(queue.enqueue(page_load_task(10, 0, 1)));
        assert!(!queue.enqueue(page_load_task(20, 0, 1)));
        assert!(!queue.enqueue(page_load_task(10, 0, 2)));
        assert_eq!(queue.pending.len(), 2);

        let other_window = queue.pop_next().expect("other window remains queued");
        assert_eq!((other_window.hwnd, other_window.request_seq), (20, 1));
        let replacement = queue.pop_next().expect("latest replacement remains queued");
        assert_eq!((replacement.hwnd, replacement.request_seq), (10, 2));
        assert!(queue.worker_running);
        assert!(queue.pop_next().is_none());
        assert!(!queue.worker_running);
    }

    #[test]
    fn stale_page_request_is_skipped_after_database_access_is_acquired() {
        crate::db_runtime::with_test_db(|| {
            let item_id = insert_item(0, "text", "latest", 0, "2026-07-01 10:00:00")?;
            let query = ItemsQuery {
                manual_tab_id: None, category: 0,
                group_id: 0,
                search_text: String::new(),
                kind_filter: ClipKindFilter::All,
                near_query: None,
            };
            let hwnd = 9_991_337;
            mark_latest_page_request(hwnd, 0, 2);

            assert!(db_load_items_page_if_latest(hwnd, 0, 1, &query, None, 20)?.is_none());
            let (items, _, _) = db_load_items_page_if_latest(hwnd, 0, 2, &query, None, 20)?
                .expect("latest request executes its SQL query");
            assert_eq!(
                items.iter().map(|item| item.id).collect::<Vec<_>>(),
                vec![item_id]
            );
            Ok(())
        })
        .unwrap();
    }
}
