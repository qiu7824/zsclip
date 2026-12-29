use super::prelude::*;

pub(super) const WM_CLIPBOARD_CAPTURE_READ_READY: u32 =
    windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 42;
const CLIPBOARD_READ_HELPER_ARG: &str = "--zsclip-read-clipboard-helper";
const CLIPBOARD_READ_HELPER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const MAX_CLIPBOARD_HELPER_RESULT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
enum ClipboardCaptureWirePayload {
    None,
    Protected,
    Files {
        paths: Vec<String>,
    },
    Text {
        normalized: String,
        rich_text_html: Option<String>,
    },
    Image {
        width: usize,
        height: usize,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ClipboardCaptureWireResult {
    sequence: u32,
    source_app: String,
    payload: ClipboardCaptureWirePayload,
}

// The helper owns decoded pixels. The desktop process only needs the open
// temporary file and its signature until the record has been committed.
enum ClipboardCaptureReadPayload<ImageData = Vec<u8>> {
    None,
    Protected,
    Files {
        paths: Vec<String>,
    },
    Text {
        normalized: String,
        rich_text_html: Option<String>,
    },
    Image {
        bytes: ImageData,
        width: usize,
        height: usize,
    },
}

struct ClipboardCaptureReadResult<ImageData = Vec<u8>> {
    sequence: u32,
    source_app: String,
    payload: ClipboardCaptureReadPayload<ImageData>,
}

struct ClipboardCaptureReadRequest {
    hwnd: isize,
    app_data_generation: u64,
    sequence: u32,
    rich_text_clipboard_enabled: bool,
}

struct ClipboardCaptureReadReady {
    app_data_generation: u64,
    result: ClipboardCaptureReadResult<CaptureImageTicket>,
}

// Only the reader waits for capacity. Limit pending image files independently
// of the 64 small clipboard records allowed in the database queue.
static IMAGES_IN_FLIGHT: Mutex<usize> = Mutex::new(0);
static IMAGE_CAPACITY: std::sync::Condvar = std::sync::Condvar::new();

struct CaptureImageTicket {
    signature: String,
    file: fs::File,
}

impl CaptureImageTicket {
    fn open(path: &Path, width: usize, height: usize) -> Option<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_SEQUENTIAL_SCAN,
        };
        let expected = width.checked_mul(height)?.checked_mul(4)?;
        if expected == 0 || expected as u64 > MAX_CLIPBOARD_HELPER_RESULT_BYTES
            || width > MAX_CAPTURE_SIDE || height > MAX_CAPTURE_SIDE
        {
            return None;
        }
        // Do not reopen the path after validation. The last handle removes
        // the raw pixels on success, rejected messages and early termination.
        let mut file = fs::OpenOptions::new().read(true).share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path).ok()?;
        if file.metadata().ok()?.len() != expected as u64 {
            return None;
        }
        let signature = image_file_signature(&mut file, width, height)?;
        let count = IMAGES_IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = IMAGE_CAPACITY.wait_while(count, |n| *n >= 2)
            .unwrap_or_else(|e| e.into_inner());
        *count += 1;
        Some(Self { signature, file })
    }
}

impl Drop for CaptureImageTicket {
    fn drop(&mut self) {
        *IMAGES_IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        IMAGE_CAPACITY.notify_one();
    }
}

struct ClipboardReadQueue {
    worker: Option<std::thread::JoinHandle<()>>,
    pending: Option<ClipboardCaptureReadRequest>,
}

static CLIPBOARD_READ_QUEUE: Mutex<ClipboardReadQueue> = Mutex::new(ClipboardReadQueue {
    worker: None,
    pending: None,
});
static CLIPBOARD_READ_WAKE: std::sync::Condvar = std::sync::Condvar::new();
static PROGRAMMATIC_CLIPBOARD_WRITE: Mutex<Option<(u32, String)>> = Mutex::new(None);
static CLIPBOARD_HELPER_TEMP_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

unsafe fn clipboard_owner_app_name() -> String {
    let owner = platform_clipboard::owner();
    let identity_host = WindowsWindowIdentityHost::new();
    let owner_root = identity_host.root_handle(owner);
    if owner_root.is_null() {
        return String::new();
    }
    identity_host.process_name(owner_root)
}

unsafe fn foreground_source_app_name() -> String {
    let identity_host = WindowsWindowIdentityHost::new();
    let foreground = identity_host.foreground_handle();
    if foreground.is_null() || is_app_window(foreground) {
        return String::new();
    }
    identity_host.process_name(foreground)
}

fn is_self_clipboard_source_app(source_app: &str) -> bool {
    let source = source_app.trim().to_ascii_lowercase();
    if source.is_empty() {
        return false;
    }
    if matches!(source.as_str(), "zsclip.exe" | "剪贴板.exe") {
        return true;
    }
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .map(|name| name.trim().to_ascii_lowercase() == source)
        .unwrap_or(false)
}

pub(super) fn source_app_is_browser(source_app: &str) -> bool {
    let source = source_app.trim().to_ascii_lowercase();
    [
        "chrome",
        "msedge",
        "firefox",
        "brave",
        "vivaldi",
        "opera",
        "iexplore",
        "qqbrowser",
        "catsxp",
        "360se",
        "360chrome",
    ]
    .iter()
    .any(|name| source.contains(name))
}

fn source_app_is_clipboard_proxy(source_app: &str) -> bool {
    let source = source_app.trim().to_ascii_lowercase();
    source.contains("doubao") || source.contains("豆包")
}

fn source_app_uses_fragile_delayed_clipboard_rendering(source_app: &str) -> bool {
    let source = source_app.trim().to_ascii_lowercase();
    [
        "cnext",
        "catstart",
        "3dxmlplayer",
        "catia",
        "3dexperience",
        "3dexperience launcher",
        "3dswym",
        "enovia",
        "delmia",
        "simulia",
        "netvibes",
    ]
    .iter()
    .any(|name| source.contains(name))
}

fn text_line_is_url(line: &str) -> bool {
    let value = line.trim();
    value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("ftp://")
        || value.starts_with("file://")
}

pub(super) fn browser_download_selection_should_skip(
    source_app: &str,
    foreground_app: &str,
    text: &str,
    url_payloads: &[String],
) -> bool {
    if !source_app_is_browser(source_app)
        && !source_app_is_browser(foreground_app)
        && !source_app_is_clipboard_proxy(source_app)
    {
        return false;
    }
    let text = text.trim();
    if text.is_empty() || text.len() > 4096 {
        return false;
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() || lines.iter().all(|line| text_line_is_url(line)) {
        return false;
    }
    let url_payload_present = url_payloads.iter().any(|payload| {
        payload
            .lines()
            .map(str::trim)
            .any(|line| text_line_is_url(line))
    });
    if url_payload_present {
        return true;
    }
    // A plain-text download selection is a bare filename followed by its URL.
    // In URL-first text even a single ASCII word can be a user's caption.
    let [name, url] = lines.as_slice() else { return false };
    text_line_is_url(url)
        && name.len() <= 260
        && !name.contains(['\\', '/'])
        && name.is_ascii()
        && !name.chars().any(char::is_whitespace)
}

fn clipboard_has_image_payload_format(
    snapshot: &platform_clipboard::ClipboardFormatSnapshot,
) -> bool {
    snapshot.has_image
}

fn path_has_image_extension(path: &str) -> bool {
    let Some(ext) = Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.trim().to_ascii_lowercase())
    else {
        return false;
    };
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "bmp"
            | "gif"
            | "webp"
            | "tif"
            | "tiff"
            | "ico"
            | "heic"
            | "heif"
            | "avif"
    )
}

fn path_looks_like_windows_screen_clip(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    (normalized.contains("/packages/") && normalized.contains("/tempstate/screenclip"))
        || normalized.contains("microsoft.screensketch")
        || normalized.contains("/snippingtool/")
}

pub(super) fn paths_look_like_windows_screen_clip(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|path| path_has_image_extension(path))
        && paths
            .iter()
            .any(|path| path_looks_like_windows_screen_clip(path))
}

fn clipboard_file_paths_should_yield_to_image(
    paths: &[String],
    pixpin_format: bool,
    snapshot: &platform_clipboard::ClipboardFormatSnapshot,
) -> bool {
    if paths.is_empty() {
        return false;
    }
    let all_image_paths = paths.iter().all(|path| path_has_image_extension(path));
    if pixpin_format && all_image_paths {
        return true;
    }
    clipboard_has_image_payload_format(snapshot) && (pixpin_format || all_image_paths)
}

fn normalized_image_payload_from_paths(paths: &[String]) -> Option<(Vec<u8>, usize, usize)> {
    for path in paths {
        if !path_has_image_extension(path) {
            continue;
        }
        let Some((bytes, width, height)) = load_image_bytes_from_path(path) else {
            continue;
        };
        if let Some(normalized) = normalize_captured_image_rgba(bytes, width, height) {
            return Some(normalized);
        }
    }
    None
}

fn prefer_screenshot_bitmap(source_app: &str, paths: &[String], has_image: bool) -> bool {
    has_image
        && source_app.eq_ignore_ascii_case("FSCapture.exe")
        && matches!(paths, [path] if path_has_image_extension(path))
}

fn decode_clipboard_png(bytes: &[u8]) -> Option<ClipboardCaptureReadPayload> {
    let (bytes, width, height) = crate::png_pixels::decode(bytes, MAX_CAPTURE_SIDE, MAX_CAPTURE_PIXELS)?;
    Some(ClipboardCaptureReadPayload::Image {
        bytes, width: width as usize, height: height as usize,
    })
}

fn read_current_clipboard_image(sequence: u32) -> Option<ClipboardCaptureReadPayload> {
    for read in [guarded_read_clipboard_image_rgba, guarded_read_windows_clipboard_bitmap_rgba] {
        if !clipboard_sequence_is_current(sequence) {
            return None;
        }
        if let Some((bytes, width, height)) = read() {
            if !clipboard_sequence_is_current(sequence) {
                return None;
            }
            if let Some((bytes, width, height)) = normalize_captured_image_rgba(bytes, width, height) {
                return Some(ClipboardCaptureReadPayload::Image { bytes, width, height });
            }
        }
    }
    None
}

fn empty_clipboard_capture_result(sequence: u32, source_app: String) -> ClipboardCaptureReadResult {
    ClipboardCaptureReadResult {
        sequence,
        source_app,
        payload: ClipboardCaptureReadPayload::None,
    }
}

fn read_clipboard_capture_result(
    mut sequence: u32,
    rich_text_enabled: bool,
) -> ClipboardCaptureReadResult {
    if !clipboard_sequence_is_current(sequence) {
        return empty_clipboard_capture_result(sequence, String::new());
    }

    // Some CAD applications defer rendering. Even opening the clipboard
    // during their handoff can interfere with their own paste operation.
    let owner_app = unsafe { clipboard_owner_app_name() };
    let foreground_app = unsafe { foreground_source_app_name() };
    let own_clipboard = is_self_clipboard_source_app(&owner_app);
    let source_app = if owner_app.is_empty() { foreground_app.clone() } else { owner_app };
    if source_app_uses_fragile_delayed_clipboard_rendering(&source_app)
        || source_app_uses_fragile_delayed_clipboard_rendering(&foreground_app)
        || own_clipboard
    {
        return empty_clipboard_capture_result(sequence, source_app);
    }
    let snapshot = platform_clipboard::snapshot_formats();
    if sequence != 0 && snapshot.sequence != 0 && snapshot.sequence != sequence {
        return empty_clipboard_capture_result(sequence, String::new());
    }
    if sequence == 0 && snapshot.sequence != 0 {
        sequence = snapshot.sequence;
    }

    if snapshot.open_failed || !clipboard_sequence_is_current(sequence) {
        return empty_clipboard_capture_result(sequence, source_app);
    }
    if snapshot.has_ignore_capture_format
        || snapshot.has_only_custom_formats
        || platform_clipboard::should_ignore_capture_by_snapshot(&snapshot)
    {
        return empty_clipboard_capture_result(sequence, source_app);
    }

    let pixpin_format = snapshot.has_named_format("PixPinData")
        || source_app.eq_ignore_ascii_case("PixPin.exe");
    if snapshot.has_image && (pixpin_format || (!snapshot.has_files && !snapshot.has_text)) {
        if let Some(payload) = platform_clipboard::png_payload_from_snapshot(&snapshot)
            .and_then(|bytes| decode_clipboard_png(&bytes))
        {
            return ClipboardCaptureReadResult { sequence, source_app, payload };
        }
    }
    let file_paths = if snapshot.has_files {
        platform_clipboard::WindowsClipboardHost::read_file_paths()
    } else {
        None
    };
    if !clipboard_sequence_is_current(sequence) {
        return empty_clipboard_capture_result(sequence, source_app);
    }

    let windows_screenshot_image_paths = file_paths
        .as_ref()
        .map(|paths| {
            paths_look_like_windows_screen_clip(paths)
                || (source_app_is_windows_screenshot_tool(&source_app)
                    && !paths.is_empty()
                    && paths.iter().all(|path| path_has_image_extension(path)))
        })
        .unwrap_or(false);
    let file_paths_yield_to_image = file_paths
        .as_ref()
        .map(|paths| {
            windows_screenshot_image_paths
                || clipboard_file_paths_should_yield_to_image(paths, pixpin_format, &snapshot)
        })
        .unwrap_or(false);
    // A screenshot's accompanying file can be a lossy export of the bitmap.
    let bitmap_first = (pixpin_format && snapshot.has_image) || file_paths.as_deref().is_some_and(|paths| {
        prefer_screenshot_bitmap(&source_app, paths, snapshot.has_image)
    });
    if bitmap_first {
        if let Some(payload) = read_current_clipboard_image(sequence) {
            return ClipboardCaptureReadResult { sequence, source_app, payload };
        }
        if !clipboard_sequence_is_current(sequence) {
            return empty_clipboard_capture_result(sequence, source_app);
        }
    }
    if file_paths_yield_to_image {
        if let Some(paths) = file_paths.as_ref() {
            if let Some((bytes, width, height)) = normalized_image_payload_from_paths(paths) {
                return ClipboardCaptureReadResult {
                    sequence,
                    source_app,
                    payload: ClipboardCaptureReadPayload::Image {
                        bytes,
                        width,
                        height,
                    },
                };
            }
            if (windows_screenshot_image_paths
                || source_app_is_windows_screenshot_tool(&source_app))
                && !clipboard_has_image_payload_format(&snapshot)
            {
                return empty_clipboard_capture_result(sequence, source_app);
            }
        }
    }
    if let Some(paths) = file_paths.filter(|_| !file_paths_yield_to_image) {
        return ClipboardCaptureReadResult {
            sequence,
            source_app,
            payload: ClipboardCaptureReadPayload::Files { paths },
        };
    }

    if snapshot.has_text {
        if let Some(text) = platform_clipboard::read_text_for_sequence(sequence) {
            let rich_text_html = if rich_text_enabled {
                platform_clipboard::html_format_payload_from_snapshot(&snapshot)
                    .and_then(|html| crate::db_runtime::sanitize_rich_text_html(&html))
            } else { None };
            // Rich Office text is a parallel clipboard format, not a search
            // normalization input: retain tabs, blank cells and Unicode joiners.
            let normalized = captured_text_with_rich_format(&text, rich_text_html.is_some());
            if crate::db_runtime::text_is_protected(&text) || crate::db_runtime::text_is_protected(&normalized) {
                return ClipboardCaptureReadResult {
                    sequence, source_app,
                    payload: if crate::db_runtime::text_is_registered(&text)
                        || crate::db_runtime::text_is_registered(&normalized)
                    {
                        ClipboardCaptureReadPayload::Protected
                    } else {
                        ClipboardCaptureReadPayload::None
                    },
                };
            }
            if !normalized.is_empty() || rich_text_html.is_some() {
                let url_payloads = if source_app_is_browser(&source_app)
                    || source_app_is_browser(&foreground_app)
                    || source_app_is_clipboard_proxy(&source_app)
                {
                    platform_clipboard::url_format_payloads_from_snapshot(&snapshot)
                } else {
                    Vec::new()
                };
                if browser_download_selection_should_skip(
                    &source_app,
                    &foreground_app,
                    &normalized,
                    &url_payloads,
                ) {
                    return empty_clipboard_capture_result(sequence, source_app);
                }
                if !clipboard_sequence_is_current(sequence) {
                    return empty_clipboard_capture_result(sequence, source_app);
                }
                return ClipboardCaptureReadResult {
                    sequence,
                    source_app,
                    payload: ClipboardCaptureReadPayload::Text {
                        normalized,
                        rich_text_html,
                    },
                };
            }
        }
    }

    if snapshot.has_image && !bitmap_first {
        if let Some(payload) = read_current_clipboard_image(sequence) {
            return ClipboardCaptureReadResult { sequence, source_app, payload };
        }
    }

    empty_clipboard_capture_result(sequence, source_app)
}

fn write_clipboard_helper_result(
    result: ClipboardCaptureReadResult,
    result_path: &Path,
    rgba_path: &Path,
) -> Result<(), String> {
    let payload = match result.payload {
        ClipboardCaptureReadPayload::None => ClipboardCaptureWirePayload::None,
        ClipboardCaptureReadPayload::Protected => ClipboardCaptureWirePayload::Protected,
        ClipboardCaptureReadPayload::Files { paths } => {
            ClipboardCaptureWirePayload::Files { paths }
        }
        ClipboardCaptureReadPayload::Text {
            normalized,
            rich_text_html,
        } => if crate::db_runtime::text_is_protected(&normalized) {
            if crate::db_runtime::text_is_registered(&normalized) {
                ClipboardCaptureWirePayload::Protected
            } else {
                ClipboardCaptureWirePayload::None
            }
        } else { ClipboardCaptureWirePayload::Text { normalized,
            rich_text_html: rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html) } },
        ClipboardCaptureReadPayload::Image {
            bytes,
            width,
            height,
        } => {
            let expected = width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| "clipboard image dimensions overflow".to_string())?;
            if expected != bytes.len() {
                return Err("clipboard image payload length mismatch".to_string());
            }
            std::fs::write(rgba_path, bytes).map_err(|err| err.to_string())?;
            ClipboardCaptureWirePayload::Image { width, height }
        }
    };
    let wire = ClipboardCaptureWireResult {
        sequence: result.sequence,
        source_app: result.source_app,
        payload,
    };
    let json = serde_json::to_vec(&wire).map_err(|err| err.to_string())?;
    if json.len() as u64 > MAX_CLIPBOARD_HELPER_RESULT_BYTES {
        return Err("clipboard helper result is too large".to_string());
    }
    std::fs::write(result_path, json).map_err(|err| err.to_string())
}

pub(crate) fn maybe_run_clipboard_read_helper_from_args() -> Option<i32> {
    let mut args = std::env::args_os();
    let _ = args.next();
    if args.next().as_deref() != Some(std::ffi::OsStr::new(CLIPBOARD_READ_HELPER_ARG)) {
        return None;
    }
    let Some(sequence) = args
        .next()
        .and_then(|value| value.to_string_lossy().parse::<u32>().ok())
    else {
        return Some(2);
    };
    let Some(rich_text_enabled) =
        args.next()
            .and_then(|value| match value.to_string_lossy().as_ref() {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            })
    else {
        return Some(2);
    };
    let Some(result_path) = args.next().map(PathBuf::from) else {
        return Some(2);
    };
    let Some(rgba_path) = args.next().map(PathBuf::from) else {
        return Some(2);
    };

    let result =
        std::panic::catch_unwind(|| read_clipboard_capture_result(sequence, rich_text_enabled))
            .map_err(|_| "clipboard helper panicked".to_string())
            .and_then(|result| write_clipboard_helper_result(result, &result_path, &rgba_path));
    Some(if result.is_ok() { 0 } else { 1 })
}

fn clipboard_helper_temp_paths() -> (PathBuf, PathBuf) {
    let id = CLIPBOARD_HELPER_TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let base = format!(
        "zsclip-clipboard-{}-{id}",
        platform_process::current_process_id()
    );
    let temp_dir = std::env::temp_dir();
    (
        temp_dir.join(format!("{base}.json")),
        temp_dir.join(format!("{base}.rgba")),
    )
}

fn decode_clipboard_helper_result(
    result_path: &Path,
    rgba_path: &Path,
) -> Option<ClipboardCaptureReadResult<CaptureImageTicket>> {
    let metadata = std::fs::metadata(result_path).ok()?;
    if metadata.len() == 0 || metadata.len() > MAX_CLIPBOARD_HELPER_RESULT_BYTES {
        return None;
    }
    let wire: ClipboardCaptureWireResult =
        serde_json::from_slice(&std::fs::read(result_path).ok()?).ok()?;
    let payload = match wire.payload {
        ClipboardCaptureWirePayload::None => ClipboardCaptureReadPayload::None,
        ClipboardCaptureWirePayload::Protected => ClipboardCaptureReadPayload::Protected,
        ClipboardCaptureWirePayload::Files { paths } => {
            ClipboardCaptureReadPayload::Files { paths }
        }
        ClipboardCaptureWirePayload::Text {
            normalized,
            rich_text_html,
        } => ClipboardCaptureReadPayload::Text {
            normalized,
            rich_text_html,
        },
        ClipboardCaptureWirePayload::Image { width, height } => {
            ClipboardCaptureReadPayload::Image {
                bytes: CaptureImageTicket::open(rgba_path, width, height)?,
                width,
                height,
            }
        }
    };
    Some(ClipboardCaptureReadResult {
        sequence: wire.sequence,
        source_app: wire.source_app,
        payload,
    })
}

fn run_clipboard_read_helper(
    request: &ClipboardCaptureReadRequest,
) -> Option<ClipboardCaptureReadResult<CaptureImageTicket>> {
    use std::os::windows::process::CommandExt;

    if !clipboard_sequence_is_current(request.sequence) {
        return None;
    }
    let executable = std::env::current_exe().ok()?;
    let (result_path, rgba_path) = clipboard_helper_temp_paths();
    let result = (|| {
        let mut child = std::process::Command::new(executable)
            .arg(CLIPBOARD_READ_HELPER_ARG)
            .arg(request.sequence.to_string())
            .arg(if request.rich_text_clipboard_enabled {
                "1"
            } else {
                "0"
            })
            .arg(&result_path)
            .arg(&rgba_path)
            .creation_flags(0x0800_0000)
            .spawn()
            .ok()?;
        let deadline = Instant::now() + CLIPBOARD_READ_HELPER_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return None;
                    }
                    return decode_clipboard_helper_result(&result_path, &rgba_path);
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    return None;
                }
            }
        }
    })();
    let _ = std::fs::remove_file(&result_path);
    let _ = std::fs::remove_file(&rgba_path);
    result
}

fn clipboard_read_worker() {
    loop {
        let request = {
            let Ok(queue) = CLIPBOARD_READ_QUEUE.lock() else { return; };
            let Ok(mut queue) = CLIPBOARD_READ_WAKE.wait_while(queue, |queue| queue.pending.is_none()) else {
                return;
            };
            queue.pending.take().expect("clipboard read request was signaled")
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_clipboard_read_helper(&request)
        }))
        .ok()
        .flatten();
        if let Some(result) = result {
            let ready = ClipboardCaptureReadReady { app_data_generation: request.app_data_generation, result };
            unsafe {
                let _ = post_boxed_message(request.hwnd, WM_CLIPBOARD_CAPTURE_READ_READY, 0, Box::new(ready));
            }
        }
    }
}

enum CaptureSignature {
    Content(String),
    Image(CaptureImageTicket),
}

struct CapturedItemDbRequest {
    hwnd: isize,
    app_data_generation: u64,
    item: ClipItem,
    signature: CaptureSignature,
    lan_device_id: Option<String>,
    full_dedupe: bool,
    max_items: usize,
}

static CAPTURED_ITEM_DB_SENDER: OnceLock<std::sync::mpsc::SyncSender<CapturedItemDbRequest>> =
    OnceLock::new();

fn process_captured_item_db_request_locked(
    mut item: ClipItem,
    signature: &str,
    pixels: Option<&mut fs::File>,
    full_dedupe: bool,
    max_items: usize,
    removed_ids: &mut Vec<i64>,
) -> CapturedItemDbAction {
    item.rich_text_html = item.rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html);
    if matches!(item.kind, ClipKind::Text | ClipKind::Phrase) && item.text.as_deref().is_some_and(crate::db_runtime::text_is_protected) {
        return CapturedItemDbAction::Duplicate;
    }
    if !signature.is_empty()
        && db_latest_item_signature(0)
            .as_deref()
            .is_some_and(|latest| latest == signature)
    {
        remove_uninserted_image_file(&item);
        return CapturedItemDbAction::Duplicate;
    }

    if full_dedupe && !signature.is_empty() {
        let duplicate_ids = db_find_duplicate_item_ids(0, &item, signature);
        if let Some(existing_id) = duplicate_ids.first().copied() {
            let existing_pinned = db_item_is_pinned(existing_id);
            *removed_ids = if existing_pinned {
                duplicate_ids
                    .iter()
                    .copied()
                    .filter(|id| *id != existing_id && !db_item_is_pinned(*id))
                    .collect()
            } else {
                duplicate_ids.into_iter().skip(1).collect()
            };
            for id in removed_ids.iter().copied() {
                let _ = db_delete_item(id);
            }
            if existing_pinned {
                remove_uninserted_image_file(&item);
                return CapturedItemDbAction::Duplicate;
            }
            match db_promote_item_to_top(existing_id) {
                Ok(new_id) => {
                    remove_uninserted_image_file(&item);
                    return CapturedItemDbAction::Promoted {
                        old_id: existing_id,
                        new_id,
                    };
                }
                Err(_) => {
                    remove_uninserted_image_file(&item);
                    return CapturedItemDbAction::RetryableFailure;
                }
            }
        }
    }

    // Only materialize a full frame if the PNG output directory is unwritable
    // and SQLite has to store the original RGBA payload.
    if item.kind == ClipKind::Image && item.image_path.is_none() {
        use std::io::{Read, Seek};
        let Some(file) = pixels else {
            return CapturedItemDbAction::RetryableFailure;
        };
        if let Some(path) = write_new_image_file(
            PngSource::Capture(file), item.image_width as u32, item.image_height as u32,
        ) {
            item.image_path = Some(path.to_string_lossy().into_owned());
        } else {
            let expected = item.image_width * item.image_height * 4;
            let mut bytes = vec![0; expected];
            if file.rewind().is_err() || file.read_exact(&mut bytes).is_err() {
                return CapturedItemDbAction::RetryableFailure;
            }
            item.image_bytes = Some(bytes);
        }
    }
    item.id = db_insert_item(0, &item, Some(signature)).unwrap_or(0);
    if item.id <= 0 {
        remove_uninserted_image_file(&item);
        return if matches!(item.kind, ClipKind::Text | ClipKind::Phrase) && item.text.as_deref().is_some_and(crate::db_runtime::text_is_protected) {
            CapturedItemDbAction::Duplicate
        } else { CapturedItemDbAction::RetryableFailure };
    }
    if item.created_at.is_empty() {
        item.created_at = now_utc_sqlite();
    }
    db_prune_items(0, max_items);
    CapturedItemDbAction::Inserted { item }
}

fn process_captured_item_db_request(mut request: CapturedItemDbRequest) -> CapturedItemDbReadyResult {
    // Raw captures already carry the signature of the normalized pixels. Do
    // not re-open and decode the just-written PNG to compute it a second time.
    let (signature, pixels) = match &mut request.signature {
        CaptureSignature::Image(ticket) => (std::mem::take(&mut ticket.signature), Some(&mut ticket.file)),
        CaptureSignature::Content(fallback) => (dedupe_signature_for_item(&request.item, fallback), None),
    };
    let mut removed_ids = Vec::new();
    let mut lan_image = None;
    let action =
        crate::db_runtime::with_shared_app_data_generation(request.app_data_generation, || {
            let mut action = process_captured_item_db_request_locked(
                request.item,
                &signature,
                pixels,
                request.full_dedupe,
                request.max_items,
                &mut removed_ids,
            );
            if let CapturedItemDbAction::Inserted { item } = &mut action {
                if item.kind == ClipKind::Image {
                    if let Some(device) = request.lan_device_id.as_deref() {
                        lan_image = lan_envelope_with_signature(device, item, &signature).map(Box::new);
                    }
                    // Even on BLOB fallback the UI only needs the row ID.
                    item.image_bytes = None;
                }
            }
            action
        })
        // No file has been created if the generation gate rejected this job.
        .unwrap_or(CapturedItemDbAction::RetryableFailure);
    CapturedItemDbReadyResult {
        app_data_generation: request.app_data_generation,
        action,
        removed_ids,
        signature,
        lan_image,
    }
}

fn captured_item_db_sender() -> &'static std::sync::mpsc::SyncSender<CapturedItemDbRequest> {
    CAPTURED_ITEM_DB_SENDER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<CapturedItemDbRequest>(64);
        let _ = std::thread::Builder::new()
            .name("zsclip-capture-db".to_string())
            .spawn(move || {
                while let Ok(request) = receiver.recv() {
                    let hwnd = request.hwnd;
                    let result = process_captured_item_db_request(request);
                    unsafe {
                        let _ = post_boxed_message(
                            hwnd,
                            WM_CAPTURED_ITEM_DB_READY,
                            0,
                            Box::new(result),
                        );
                    }
                }
            });
        sender
    })
}

fn queue_captured_item_add(
    hwnd: HWND,
    state: &AppState,
    item: ClipItem,
    signature: CaptureSignature,
) -> bool {
    let request = CapturedItemDbRequest {
        hwnd: hwnd as isize,
        app_data_generation: state.app_data_generation,
        item,
        signature,
        lan_device_id: state.settings.lan_sync_enabled.then(|| state.settings.lan_device_id.clone()),
        full_dedupe: state.settings.dedupe_filter_enabled,
        max_items: state.settings.max_items,
    };
    match captured_item_db_sender().try_send(request) {
        Ok(()) => true,
        Err(std::sync::mpsc::TrySendError::Full(request))
        | Err(std::sync::mpsc::TrySendError::Disconnected(request)) => {
            remove_uninserted_image_file(&request.item);
            false
        }
    }
}

pub(super) unsafe fn apply_captured_item_db_ready(hwnd: HWND, payload: CapturedItemDbReadyResult) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if payload.app_data_generation != state.app_data_generation
        || state.app_data_generation != crate::db_runtime::current_app_data_generation()
    {
        return;
    }
    if !payload.action.completed() {
        return;
    }

    let applied = payload.action.applied();
    let database_changed = applied || !payload.removed_ids.is_empty();
    let inserted_image = matches!(&payload.action,
        CapturedItemDbAction::Inserted { item } if item.kind == ClipKind::Image);
    let anchor = state.current_scroll_anchor();
    for id in &payload.removed_ids {
        state.remove_cached_item(*id);
    }
    state.remove_duplicate_history_items(&payload.removed_ids);

    match payload.action {
        CapturedItemDbAction::Duplicate => {
            if !payload.removed_ids.is_empty() {
                state.reload_state_from_db_preserve_scroll(anchor);
            }
        }
        CapturedItemDbAction::Promoted { old_id, new_id } => {
            state.remove_cached_item(old_id);
            state.remove_cached_item(new_id);
            if state.promote_loaded_item_to_top(old_id, new_id).is_none() {
                reload_state_from_db_persisting(state);
            } else {
                state.refilter();
            }
            if state.tab_index == 0 {
                state.sel_idx = state
                    .records
                    .iter()
                    .position(|item| item.id == new_id)
                    .unwrap_or(0) as i32;
                state.scroll_y = 0;
            }
        }
        CapturedItemDbAction::Inserted { item } => {
            if matches!(item.kind, ClipKind::Text | ClipKind::Phrase) && item.text.as_deref().is_some_and(crate::db_runtime::text_is_protected) {
                let _ = with_db(crate::db_runtime::purge_protected_items);
                reload_state_from_db_persisting(state);
                refresh_lan_latest_from_db(&state.settings);
                return;
            }
            if item.kind != ClipKind::Image || item.image_path.is_some() {
                state.cache_full_item(&item);
            }
            let summary = clip_item_to_summary(&item);
            let visible_query = state.load_state_for_tab(0).query.as_ref();
            let inserted_index = if visible_query.is_some_and(ItemsQuery::is_unfiltered_history) {
                let index = state.insert_loaded_record_at_sorted_front(summary);
                if state.tab_index == 0 {
                    state.list.apply_visible_len(state.records.len());
                }
                Some(index)
            } else {
                state.invalidate_tab_query(0, state.tab_index == 0);
                None
            };
            if state.settings.max_items > 0 {
                state.invalidate_tab_query(0, state.tab_index == 0);
            }
            if state.tab_index == 0 {
                state.sel_idx = inserted_index.unwrap_or(0) as i32;
            }
            state.refilter();
            if !inserted_image {
                maybe_broadcast_lan_clip_item(state, &item, &payload.signature);
            }
        }
        CapturedItemDbAction::RetryableFailure => return,
    }

    if database_changed {
        sync_peer_windows_from_db(state.hwnd);
        if inserted_image {
            // A new local capture has no remote origin. Recheck the current
            // device and sync mode before exposing the worker's prepared data.
            let latest = payload.lan_image.map(|env| *env).filter(|env| {
                state.settings.lan_sync_enabled && env.origin_device_id == state.settings.lan_device_id
            });
            if let Some(image) = &latest {
                if state.role == WindowRole::Main
                    && crate::lan_sync_core::LanSyncMode::from_key(&state.settings.lan_sync_mode).send_automatic()
                {
                    lan_sync::broadcast_clip(&state.settings, image.clone());
                }
            }
            lan_sync::set_latest_clip(latest);
        } else {
            refresh_lan_latest_from_db(&state.settings);
        }
    }
    repaint_main_window(hwnd, true);
    play_copy_success_sound_if_enabled(state, applied);
}

fn source_app_is_windows_screenshot_tool(source_app: &str) -> bool {
    let source = source_app.trim().to_ascii_lowercase();
    source.contains("snippingtool")
        || source.contains("screenclippinghost")
        || source.contains("snipandsketch")
        || source.contains("screenclip")
}

fn captured_text_with_rich_format(raw: &str, rich: bool) -> String {
    if rich { raw.to_string() } else { normalize_captured_text(raw) }
}

pub(super) fn normalize_captured_text(raw: &str) -> String {
    let mut normalized = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|ch| !matches!(*ch, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}'))
        .collect::<String>();
    normalized = normalized
        .lines()
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    if normalized.contains('\n') {
        return normalized;
    }
    if normalized.starts_with("http://")
        || normalized.starts_with("https://")
        || normalized.starts_with("www.")
    {
        return normalized
            .split_whitespace()
            .next()
            .unwrap_or(&normalized)
            .to_string();
    }
    normalized
}

pub(super) fn normalize_captured_image_rgba(
    mut bytes: Vec<u8>,
    width: usize,
    height: usize,
) -> Option<(Vec<u8>, usize, usize)> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = width.checked_mul(height)?.checked_mul(4)?;
    if bytes.len() < expected {
        return None;
    }
    if bytes.len() > expected {
        bytes.truncate(expected);
    }
    normalize_clipboard_rgba_alpha(&mut bytes);
    if width <= MAX_CAPTURE_SIDE
        && height <= MAX_CAPTURE_SIDE
        && width.saturating_mul(height) <= MAX_CAPTURE_PIXELS
    {
        return Some((bytes, width, height));
    }

    let scale_by_pixels = ((MAX_CAPTURE_PIXELS as f64) / ((width as f64) * (height as f64))).sqrt();
    let scale_by_side =
        (MAX_CAPTURE_SIDE as f64 / width as f64).min(MAX_CAPTURE_SIDE as f64 / height as f64);
    let scale = scale_by_pixels.min(scale_by_side).min(1.0);
    let out_w = ((width as f64 * scale).round() as usize).max(1);
    let out_h = ((height as f64 * scale).round() as usize).max(1);
    let mut out = vec![0u8; out_w.checked_mul(out_h)?.checked_mul(4)?];
    for y in 0..out_h {
        let src_y = y * height / out_h;
        for x in 0..out_w {
            let src_x = x * width / out_w;
            let src_idx = (src_y * width + src_x) * 4;
            let dst_idx = (y * out_w + x) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&bytes[src_idx..src_idx + 4]);
        }
    }
    Some((out, out_w, out_h))
}

fn normalize_clipboard_rgba_alpha(bytes: &mut [u8]) {
    if bytes.len() < 4 {
        return;
    }
    let all_zero_alpha = bytes.chunks_exact(4).all(|pixel| pixel[3] == 0);
    if all_zero_alpha {
        for pixel in bytes.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
}

fn read_windows_clipboard_bitmap_rgba() -> Option<(Vec<u8>, usize, usize)> {
    let bitmap_bytes: Vec<u8> =
        clipboard_win::get_clipboard(clipboard_win::formats::Bitmap).ok()?;
    let (declared_width, declared_height) = clipboard_bitmap_dimensions(&bitmap_bytes)?;
    let declared_pixels = declared_width.checked_mul(declared_height)?;
    if declared_width > MAX_CAPTURE_SIDE
        || declared_height > MAX_CAPTURE_SIDE
        || declared_pixels > MAX_CLIPBOARD_BITMAP_DECODE_PIXELS
    {
        return None;
    }
    let image = image::load_from_memory_with_format(&bitmap_bytes, ImageFormat::Bmp).ok()?;
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((rgba.into_raw(), width as usize, height as usize))
}

fn guarded_read_clipboard_image_rgba() -> Option<(Vec<u8>, usize, usize)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        platform_clipboard::WindowsClipboardHost::read_image_rgba()
    }))
    .ok()
    .flatten()
}

fn guarded_read_windows_clipboard_bitmap_rgba() -> Option<(Vec<u8>, usize, usize)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        read_windows_clipboard_bitmap_rgba,
    ))
    .ok()
    .flatten()
}

fn clipboard_bitmap_dimensions(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < 16 {
        return None;
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        let width = i32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
        let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?);
        return bitmap_dimension_pair(width, height);
    }
    let header_size = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?);
    match header_size {
        12 if bytes.len() >= 8 => {
            let width = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?) as i32;
            let height = u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?) as i32;
            bitmap_dimension_pair(width, height)
        }
        40..=124 if bytes.len() >= 12 => {
            let width = i32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
            let height = i32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?);
            bitmap_dimension_pair(width, height)
        }
        _ => None,
    }
}

fn bitmap_dimension_pair(width: i32, height: i32) -> Option<(usize, usize)> {
    if width == 0 || height == 0 {
        return None;
    }
    Some((
        width.unsigned_abs() as usize,
        height.unsigned_abs() as usize,
    ))
}

fn queue_captured_image(
    hwnd: HWND,
    state: &mut AppState,
    source_app: String,
    sequence: u32,
    ticket: CaptureImageTicket,
    width: usize,
    height: usize,
) {
    if consume_programmatic_clipboard_write(sequence, &ticket.signature)
        || state.should_skip_transient_duplicate_capture(&ticket.signature, &source_app, sequence)
    {
        return;
    }
    let item = ClipItem {
        phrase_title: String::new(),
        id: 0,
        kind: ClipKind::Image,
        preview: format_local_time_for_image_preview(),
        text: None,
        rich_text_html: None,
        source_app,
        file_paths: None,
        image_bytes: None,
        image_path: None,
        image_width: width,
        image_height: height,
        pinned: false,
        group_id: 0,
        created_at: String::new(),
    };
    let _ = queue_captured_item_add(hwnd, state, item, CaptureSignature::Image(ticket));
}

pub(super) fn clipboard_capture_allowed(settings: &AppSettings) -> bool {
    settings.clipboard_capture_enabled
}

fn remember_clipboard_sequence(state: &mut AppState, sequence: u32) {
    if sequence != 0 {
        state.last_clipboard_seq = sequence;
    }
}

pub(super) fn begin_clipboard_sequence_capture(terminal_sequence: &mut u32, sequence: u32) -> bool {
    if sequence == 0 {
        return true;
    }
    if *terminal_sequence == sequence {
        return false;
    }
    *terminal_sequence = sequence;
    true
}

fn clipboard_sequence_is_current(sequence: u32) -> bool {
    sequence == 0 || platform_clipboard::WindowsClipboardHost::sequence_number() == sequence
}

pub(super) fn note_programmatic_clipboard_write(signature: String) {
    let sequence = platform_clipboard::sequence_number();
    if let Ok(mut write) = PROGRAMMATIC_CLIPBOARD_WRITE.lock() {
        *write = (sequence != 0 && !signature.is_empty()).then_some((sequence, signature));
    }
}

fn consume_programmatic_clipboard_write(sequence: u32, signature: &str) -> bool {
    PROGRAMMATIC_CLIPBOARD_WRITE
        .lock()
        .ok()
        .and_then(|mut write| write.take())
        .is_some_and(|(written_sequence, written_signature)| {
            sequence == written_sequence && signature == written_signature
        })
}

fn queue_clipboard_capture_read(hwnd: HWND, state: &AppState, sequence: u32) -> bool {
    let Ok(mut queue) = CLIPBOARD_READ_QUEUE.lock() else { return false; };
    if queue.worker.as_ref().is_none_or(std::thread::JoinHandle::is_finished) {
        let Ok(worker) = std::thread::Builder::new()
            .name("zsclip-clipboard-read".to_string())
            .spawn(clipboard_read_worker)
        else {
            return false;
        };
        queue.worker = Some(worker);
    }
    // The system exposes only the current clipboard. Keep the most recent
    // copy pending while a previous clipboard owner is slow to render.
    queue.pending = Some(ClipboardCaptureReadRequest {
        hwnd: hwnd as isize,
        app_data_generation: state.app_data_generation,
        sequence,
        rich_text_clipboard_enabled: state.settings.rich_text_clipboard_enabled,
    });
    CLIPBOARD_READ_WAKE.notify_one();
    true
}

pub(super) unsafe fn apply_clipboard_capture_read_ready(hwnd: HWND, lparam: LPARAM) {
    if lparam == 0 {
        return;
    }
    let ready = *Box::from_raw(lparam as *mut ClipboardCaptureReadReady);
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if ready.app_data_generation != state.app_data_generation
        || state.app_data_generation != crate::db_runtime::current_app_data_generation()
        || !clipboard_capture_allowed(&state.settings)
        || !clipboard_sequence_is_current(ready.result.sequence)
    {
        return;
    }

    let sequence = ready.result.sequence;
    let source_app = ready.result.source_app;
    match ready.result.payload {
        ClipboardCaptureReadPayload::None => {
            remember_clipboard_sequence(state, sequence);
        }
        ClipboardCaptureReadPayload::Protected => {
            remember_clipboard_sequence(state, sequence);
            super::protected_clipboard::notify_protected_capture(hwnd);
        }
        ClipboardCaptureReadPayload::Files { paths } => {
            let preview = build_files_preview(&paths);
            let signature = file_paths_signature(&paths);
            if consume_programmatic_clipboard_write(sequence, &signature)
                || state.should_skip_transient_duplicate_capture(
                    &signature,
                    source_app.as_str(),
                    sequence,
                )
            {
                return;
            }
            let candidate = ClipItem {
                phrase_title: String::new(),
                id: 0,
                kind: ClipKind::Files,
                preview,
                text: Some(paths.join("\n")),
                rich_text_html: None,
                source_app,
                file_paths: Some(paths),
                image_bytes: None,
                image_path: None,
                image_width: 0,
                image_height: 0,
                pinned: false,
                group_id: 0,
                created_at: String::new(),
            };
            let _ = queue_captured_item_add(hwnd, state, candidate, CaptureSignature::Content(signature));
        }
        ClipboardCaptureReadPayload::Text {
            normalized,
            rich_text_html,
        } => {
            let rich_text_html = rich_text_html.as_deref().and_then(crate::db_runtime::sanitize_rich_text_html);
            if crate::db_runtime::text_is_protected(&normalized) {
                remember_clipboard_sequence(state, sequence);
                if crate::db_runtime::text_is_registered(&normalized) {
                    super::protected_clipboard::notify_protected_capture(hwnd);
                }
                return;
            }
            let preview = rich_text_html
                .as_deref()
                .map(|html| build_rich_text_preview(html, &normalized))
                .unwrap_or_else(|| build_preview(&normalized));
            let signature = rich_text_html
                .as_deref()
                .map(|html| rich_text_content_signature(&normalized, html))
                .unwrap_or_else(|| text_content_signature(&normalized));
            // Clipboard owners sometimes publish plain text, then the same
            // text with HTML. Keep the full signature for persistent storage.
            let text_key = text_content_signature(&normalized);
            let transient_key = if text_key.is_empty() { &signature } else { &text_key };
            if consume_programmatic_clipboard_write(sequence, &signature)
                || state.should_skip_transient_duplicate_capture(
                    transient_key,
                    source_app.as_str(),
                    sequence,
                )
            {
                return;
            }
            let candidate = ClipItem {
                phrase_title: String::new(),
                id: 0,
                kind: ClipKind::Text,
                preview,
                text: Some(normalized),
                rich_text_html,
                source_app,
                file_paths: None,
                image_bytes: None,
                image_path: None,
                image_width: 0,
                image_height: 0,
                pinned: false,
                group_id: 0,
                created_at: String::new(),
            };
            let _ = queue_captured_item_add(hwnd, state, candidate, CaptureSignature::Content(signature));
        }
        ClipboardCaptureReadPayload::Image {
            bytes,
            width,
            height,
        } => {
            queue_captured_image(hwnd, state, source_app, sequence, bytes, width, height);
        }
    }
}

pub(super) unsafe fn capture_clipboard(hwnd: HWND) {
    let ptr = get_state_ptr(hwnd);
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    let sequence = platform_clipboard::WindowsClipboardHost::sequence_number();
    if !begin_clipboard_sequence_capture(&mut state.clipboard_terminal_sequence, sequence) {
        return;
    }
    if state.app_data_generation != crate::db_runtime::current_app_data_generation() {
        return;
    }
    if !clipboard_capture_allowed(&state.settings) {
        remember_clipboard_sequence(state, sequence);
        return;
    }
    if !queue_clipboard_capture_read(hwnd, state, sequence) {
        remember_clipboard_sequence(state, sequence);
    }
}
pub(super) unsafe fn capture_clipboard_guarded(hwnd: HWND) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        capture_clipboard(hwnd);
    }));
}

#[cfg(test)]
mod clipboard_helper_tests {
    use super::*;

    #[test]
    #[ignore = "Synthetic 1080p/4K capture through the native message queue and isolated on-disk database"]
    fn image_capture_ui_latency_and_png_round_trip() {
        use crate::platform::string::to_wide;
        use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE};
        let root = PathBuf::from(std::env::var_os("ZSCLIP_TEST_TEMP_ROOT").unwrap());
        let profile = PathBuf::from(std::env::var_os("ZSCLIP_DATA_DIR").unwrap());
        assert!(profile.is_absolute() && profile.starts_with(&root) && !profile.exists());
        assert_eq!(data_dir(), profile);
        ensure_db();
        unsafe {
            let hwnd = platform_window::create_window_ex(
                0, to_wide("STATIC").as_ptr(), to_wide("Capture test").as_ptr(),
                WS_POPUP, 0, 0, 100, 100, null_mut(), null_mut(), platform_window::module_handle(), null(),
            );
            assert!(!hwnd.is_null());
            let mut state = Box::new(AppState::new(WindowRole::Main, hwnd, null_mut(), Icons::default(), None));
            state.settings.copy_success_sound_enabled = false;
            state.settings.lan_sync_mode = "manual".into();
            state.settings.lan_device_id = "capture-test".into();
            platform_window::set_user_data(hwnd, (&mut *state as *mut AppState) as isize);
            for (index, (width, height)) in [(1920, 1080), (3840, 2160), (3840, 2160)].into_iter().enumerate() {
                state.settings.lan_sync_enabled = index == 2 && cfg!(feature = "lan-sync");
                let mut pixels = vec![0u8; width * height * 4];
                for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i % width, i / width);
                    pixel.copy_from_slice(&[(x / 4) as u8, (y / 3) as u8, (x ^ y ^ index) as u8, 255]);
                }
                let signature = image_content_signature(&pixels, width, height);
                let result = ClipboardCaptureReadResult {
                    sequence: 0, source_app: "SyntheticCapture.exe".into(),
                    payload: ClipboardCaptureReadPayload::Image { bytes: pixels, width, height },
                };
                let (json, rgba) = clipboard_helper_temp_paths();
                write_clipboard_helper_result(result, &json, &rgba).unwrap();
                let started = Instant::now();
                let result = decode_clipboard_helper_result(&json, &rgba).unwrap();
                fs::remove_file(&json).unwrap();
                let ready = ClipboardCaptureReadReady { app_data_generation: state.app_data_generation, result };
                let prepared = started.elapsed();
                let raw = Box::into_raw(Box::new(ready)) as isize;
                let dispatch = Instant::now();
                apply_clipboard_capture_read_ready(hwnd, raw);
                let dispatch = dispatch.elapsed();
                let mut message: MSG = zeroed();
                while PeekMessageW(&mut message, hwnd, WM_CAPTURED_ITEM_DB_READY, WM_CAPTURED_ITEM_DB_READY, PM_REMOVE) == 0 {
                    assert!(started.elapsed().as_secs() < 15, "capture worker did not finish");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                let payload = *Box::from_raw(message.lParam as *mut CapturedItemDbReadyResult);
                let stored = started.elapsed();
                assert!(!rgba.exists(), "temporary pixels outlived the database job");
                assert_eq!(payload.signature, signature);
                if state.settings.lan_sync_enabled {
                    let envelope = payload.lan_image.as_ref().expect("prepared LAN image");
                    assert_eq!(envelope.hash, signature);
                    assert_eq!(envelope.origin_device_id, "capture-test");
                    assert!(!envelope.image_png_base64.as_deref().unwrap().is_empty());
                } else {
                    assert!(payload.lan_image.is_none());
                }
                let CapturedItemDbAction::Inserted { item } = &payload.action else { panic!("missing insert") };
                let id = item.id;
                let path = item.image_path.clone().expect("PNG file");
                assert!(item.image_bytes.is_none());
                let done = Instant::now();
                apply_captured_item_db_ready(hwnd, payload);
                let done = done.elapsed();
                eprintln!("capture {width}x{height} lan={} prepare_us={} ui_dispatch_us={} stored_us={} ui_finish_us={}",
                    state.settings.lan_sync_enabled, prepared.as_micros(), dispatch.as_micros(), stored.as_micros(), done.as_micros());
                assert!(dispatch.as_millis() < 50 && done.as_millis() < 50,
                    "image processing stalled the window thread: dispatch={dispatch:?}, finish={done:?}");
                let db_item = db_load_item_full(id).expect("committed image");
                assert_eq!(db_item.image_path.as_ref(), Some(&path));
                let (decoded, w, h) = load_image_bytes_from_path(&path).unwrap();
                assert_eq!((w, h), (width, height));
                assert_eq!(image_content_signature(&decoded, w, h), signature);
            }
            platform_window::set_user_data(hwnd, 0);
            platform_window::destroy(hwnd);
        }
        crate::db_runtime::close_db();
    }

    #[test]
    #[ignore = "Uses a fresh synthetic profile to force the database image fallback"]
    fn image_capture_fallback_dedupe_and_stale_generation() {
        let root = PathBuf::from(std::env::var_os("ZSCLIP_TEST_TEMP_ROOT").unwrap());
        let profile = PathBuf::from(std::env::var_os("ZSCLIP_DATA_DIR").unwrap());
        assert!(profile.is_absolute() && profile.starts_with(&root) && !profile.exists());
        assert_eq!(data_dir(), profile);
        let pixels = [1, 2, 3, 4, 5, 6, 7, 255];
        let make_request = |generation| CapturedItemDbRequest {
            hwnd: 0,
            app_data_generation: generation,
            item: ClipItem {
                id: 0, kind: ClipKind::Image, phrase_title: String::new(), preview: "test".into(),
                text: None, rich_text_html: None, source_app: "test.exe".into(), file_paths: None,
                image_bytes: None, image_path: None, image_width: 2, image_height: 1,
                pinned: false, group_id: 0, created_at: String::new(),
            },
            signature: CaptureSignature::Image({
                let (_, path) = clipboard_helper_temp_paths();
                fs::write(&path, pixels).unwrap();
                CaptureImageTicket::open(&path, 2, 1).unwrap()
            }),
            lan_device_id: None, full_dedupe: true, max_items: 500,
        };
        let generation = crate::db_runtime::current_app_data_generation();
        let images = profile.join("images");
        let stale = process_captured_item_db_request(make_request(generation.wrapping_add(2)));
        assert!(matches!(stale.action, CapturedItemDbAction::RetryableFailure));
        assert!(!images.exists());
        // A file at the directory location makes PNG creation fail deterministically.
        fs::File::create_new(&images).unwrap();
        let saved = process_captured_item_db_request(make_request(generation));
        let CapturedItemDbAction::Inserted { item } = saved.action else { panic!("BLOB not saved") };
        assert!(item.image_path.is_none() && item.image_bytes.is_none());
        let loaded = db_load_item_full(item.id).unwrap();
        assert_eq!(loaded.image_bytes.as_deref(), Some(pixels.as_slice()));
        fs::remove_file(&images).unwrap();
        let duplicate = process_captured_item_db_request(make_request(generation));
        assert!(matches!(duplicate.action, CapturedItemDbAction::Duplicate));
        assert!(!images.exists(), "a duplicate was unnecessarily encoded");
        assert_eq!(*IMAGES_IN_FLIGHT.lock().unwrap(), 0);
        crate::db_runtime::close_db();
    }

    #[test]
    fn release_1014_registered_png_decodes_without_a_bitmap_and_preserves_alpha() {
        let mut encoded = Vec::new();
        let pixels = [12, 34, 56, 0, 111, 99, 77, 210];
        {
            let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        let Some(ClipboardCaptureReadPayload::Image { bytes, width, height }) = decode_clipboard_png(&encoded)
            else {panic!("PNG-only clipboard payload was ignored")};
        assert_eq!((width, height), (2, 1));
        assert_eq!(bytes, pixels);
        assert!(decode_clipboard_png(&encoded[..12]).is_none());
        assert!(source_app_uses_fragile_delayed_clipboard_rendering("CNEXT.exe"));
        assert!(source_app_uses_fragile_delayed_clipboard_rendering("CATSTART.exe"));
        assert!(!source_app_uses_fragile_delayed_clipboard_rendering("PixPin.exe"));
    }

    #[test]
    fn mixed_faststone_image_prefers_pixels_only_for_a_single_image_file() {
        let jpg = vec!["capture.jpg".to_string()];
        assert!(prefer_screenshot_bitmap("FSCapture.exe", &jpg, true));
        assert!(!prefer_screenshot_bitmap("FSCapture.exe", &jpg, false));
        assert!(!prefer_screenshot_bitmap("explorer.exe", &jpg, true));
        assert!(!prefer_screenshot_bitmap("", &jpg, true));
        assert!(!prefer_screenshot_bitmap("FSCapture.exe", &["a.jpg".into(), "b.jpg".into()], true));
        assert!(!prefer_screenshot_bitmap("FSCapture.exe", &["document.txt".into()], true));
    }

    #[test]
    fn programmatic_write_skips_its_own_payload_but_keeps_the_next_copy() {
        let signature = text_content_signature("programmatic text");
        *PROGRAMMATIC_CLIPBOARD_WRITE.lock().unwrap() = Some((41, signature.clone()));
        assert!(consume_programmatic_clipboard_write(41, &signature));

        *PROGRAMMATIC_CLIPBOARD_WRITE.lock().unwrap() = Some((41, signature.clone()));
        assert!(!consume_programmatic_clipboard_write(42, &signature));

        // Another process may replace the clipboard before we sample its
        // sequence after a programmatic write.
        *PROGRAMMATIC_CLIPBOARD_WRITE.lock().unwrap() = Some((42, signature));
        assert!(!consume_programmatic_clipboard_write(42, &text_content_signature("ordinary copy")));
    }

    #[test]
    fn office_unicode_format_keeps_blank_cells_tabs_joiners_and_display_values() {
        for text in ["\tE2\t\r\n", "\r\n", "", "👩‍💻\t中文\r\n", "0012", "¥1,234.50", "2026-11-03", "2", "a\r\nb"] {
            assert_eq!(captured_text_with_rich_format(text, true), text);
        }
        assert_eq!(captured_text_with_rich_format(" plain \r\n", false), "plain");
    }

    #[test]
    fn protected_capture_wire_never_serializes_secret_or_rich_text() {
        crate::db_runtime::with_test_protected_texts(&["synthetic-wire-secret"], || {
            let (result_path, rgba_path) = clipboard_helper_temp_paths();
            write_clipboard_helper_result(ClipboardCaptureReadResult {
                sequence: 7, source_app: "test".into(),
                payload: ClipboardCaptureReadPayload::Text { normalized: "synthetic-wire-secret".into(),
                    rich_text_html: Some("<b>synthetic-wire-secret</b>".into()) },
            }, &result_path, &rgba_path).unwrap();
            let wire = std::fs::read_to_string(&result_path).unwrap();
            assert!(!wire.contains("synthetic-wire-secret"));
            assert!(matches!(serde_json::from_str::<ClipboardCaptureWireResult>(&wire).unwrap().payload, ClipboardCaptureWirePayload::Protected));
            remove_helper_test_files(&result_path, &rgba_path);
        });
    }

    #[test]
    fn unavailable_protection_wire_discards_content_without_registered_notice() {
        crate::db_runtime::with_test_protection_unavailable(|| {
            let (result_path, rgba_path) = clipboard_helper_temp_paths();
            write_clipboard_helper_result(ClipboardCaptureReadResult {
                sequence: 8, source_app: "test".into(),
                payload: ClipboardCaptureReadPayload::Text { normalized: "synthetic-unregistered-content".into(),
                    rich_text_html: Some("<b>synthetic-unregistered-content</b>".into()) },
            }, &result_path, &rgba_path).unwrap();
            let wire = std::fs::read_to_string(&result_path).unwrap();
            assert!(!wire.contains("synthetic-unregistered-content"));
            assert!(matches!(serde_json::from_str::<ClipboardCaptureWireResult>(&wire).unwrap().payload, ClipboardCaptureWirePayload::None));
            assert!(matches!(decode_clipboard_helper_result(&result_path, &rgba_path).unwrap().payload, ClipboardCaptureReadPayload::None));
            remove_helper_test_files(&result_path, &rgba_path);
        });
    }

    #[test]
    fn protected_capture_db_work_is_discarded_without_retry() {
        crate::db_runtime::with_test_protected_texts(&["synthetic-capture-secret"], || {
            let item = ClipItem { phrase_title: String::new(), id: 0, kind: ClipKind::Text, preview: "synthetic-capture-secret".into(),
                text: Some("synthetic-capture-secret".into()), rich_text_html: None, source_app: "test".into(),
                file_paths: None, image_bytes: None, image_path: None, image_width: 0, image_height: 0,
                pinned: false, group_id: 0, created_at: String::new() };
            let action = process_captured_item_db_request_locked(item, "synthetic-signature", None, false, 100, &mut Vec::new());
            assert!(matches!(action, CapturedItemDbAction::Duplicate));
        });
    }

    fn remove_helper_test_files(result_path: &Path, rgba_path: &Path) {
        let _ = std::fs::remove_file(result_path);
        let _ = std::fs::remove_file(rgba_path);
    }

    #[test]
    fn clipboard_helper_wire_round_trips_text() {
        let (result_path, rgba_path) = clipboard_helper_temp_paths();
        let result = ClipboardCaptureReadResult {
            sequence: 42,
            source_app: "source.exe".to_string(),
            payload: ClipboardCaptureReadPayload::Text {
                normalized: "clipboard text".to_string(),
                rich_text_html: Some("<b>clipboard text</b>".to_string()),
            },
        };

        write_clipboard_helper_result(result, &result_path, &rgba_path).unwrap();
        let decoded = decode_clipboard_helper_result(&result_path, &rgba_path).unwrap();
        remove_helper_test_files(&result_path, &rgba_path);

        assert_eq!(decoded.sequence, 42);
        assert_eq!(decoded.source_app, "source.exe");
        match decoded.payload {
            ClipboardCaptureReadPayload::Text {
                normalized,
                rich_text_html,
            } => {
                assert_eq!(normalized, "clipboard text");
                assert_eq!(rich_text_html, crate::app_core::clipboard_html::normalize("<b>clipboard text</b>"));
            }
            _ => panic!("expected text clipboard payload"),
        }
    }

    #[test]
    fn clipboard_helper_wire_round_trips_image_sidecar() {
        let (result_path, rgba_path) = clipboard_helper_temp_paths();
        let image_bytes = vec![1, 2, 3, 4, 5, 6, 7, 8];
        let result = ClipboardCaptureReadResult {
            sequence: 43,
            source_app: "source.exe".to_string(),
            payload: ClipboardCaptureReadPayload::Image {
                bytes: image_bytes.clone(),
                width: 2,
                height: 1,
            },
        };

        write_clipboard_helper_result(result, &result_path, &rgba_path).unwrap();
        let decoded = decode_clipboard_helper_result(&result_path, &rgba_path).unwrap();
        remove_helper_test_files(&result_path, &rgba_path);

        match decoded.payload {
            ClipboardCaptureReadPayload::Image {
                bytes,
                width,
                height,
            } => {
                use std::io::Read;
                let mut ticket = bytes;
                assert_eq!(ticket.signature, image_content_signature(&image_bytes, width, height));
                let mut read_back = Vec::new();
                ticket.file.read_to_end(&mut read_back).unwrap();
                assert_eq!(read_back, image_bytes);
                assert_eq!((width, height), (2, 1));
                drop(ticket);
                assert!(!rgba_path.exists());
            }
            _ => panic!("expected image clipboard payload"),
        }
    }

    #[test]
    fn image_sidecar_rejects_mismatched_lengths_and_reclaims_cancelled_frames() {
        let (_, path) = clipboard_helper_temp_paths();
        fs::write(&path, [1, 2, 3]).unwrap();
        assert!(CaptureImageTicket::open(&path, 1, 1).is_none());
        assert!(!path.exists());
        let pixels: Vec<_> = (0..(257 * 65 * 4)).map(|i| i as u8).collect();
        fs::write(&path, &pixels).unwrap();
        let ticket = CaptureImageTicket::open(&path, 257, 65).unwrap();
        assert_eq!(ticket.signature, image_content_signature(&pixels, 257, 65));
        drop(ticket);
        assert!(!path.exists());
    }
}
