//! Unified image paste, local image path interception, clipboard reading,
//! inline `[Image #N]` chips, and slash-command path disambiguation.

use angus_wire::InputImage;
use std::path::{Path, PathBuf};

pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftImage {
    pub id: usize,
    pub name: String,
    pub bytes: usize,
    pub image: InputImage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardImageData {
    pub name: String,
    pub bytes: usize,
    pub image: InputImage,
}

pub fn format_image_chip(id: usize) -> String {
    format!("[Image #{id}]")
}

pub fn format_image_badges(count: usize) -> String {
    (1..=count)
        .map(format_image_chip)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns true only when `line` is a single-line slash command rather than a
/// filesystem path like `/var/folders/.../rex-clipboard-*.png`.
pub fn is_slash_command_input(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.contains('\n') {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix('/') else {
        return false;
    };
    let cmd = rest.split_whitespace().next().unwrap_or("");
    if cmd.is_empty() || cmd == "." || cmd == ".." {
        return false;
    }
    !cmd.contains('/') && !cmd.contains('\\')
}

/// Parse an `[Image #N]` token starting at `s[0..]` and return `(token_byte_len, id)`.
pub fn parse_chip_prefix(s: &str) -> Option<(usize, usize)> {
    let after = s.strip_prefix("[Image #")?;
    let close = after.find(']')?;
    let digits = &after[..close];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id: usize = digits.parse().ok()?;
    if id == 0 {
        return None;
    }
    Some(("[Image #".len() + close + 1, id))
}

/// If an `[Image #N]` chip (optionally followed by one trailing space) ends at
/// `cursor`, return `(start_byte, id)`.
pub fn chip_ending_at(text: &str, cursor: usize) -> Option<(usize, usize)> {
    let before = text.get(..cursor)?;
    let trimmed = before.strip_suffix(' ').unwrap_or(before);
    let close = trimmed.len().checked_sub(1)?;
    if trimmed.as_bytes()[close] != b']' {
        return None;
    }
    let open = trimmed[..close].rfind("[Image #")?;
    let (tok_len, id) = parse_chip_prefix(&trimmed[open..])?;
    if open + tok_len == trimmed.len() {
        Some((open, id))
    } else {
        None
    }
}

/// If an `[Image #N]` chip starts at `cursor`, return `(end_byte, id)` including
/// an optional single trailing space.
pub fn chip_starting_at(text: &str, cursor: usize) -> Option<(usize, usize)> {
    let after = text.get(cursor..)?;
    let (tok_len, id) = parse_chip_prefix(after)?;
    let mut end = cursor + tok_len;
    if text.as_bytes().get(end) == Some(&b' ') {
        end += 1;
    }
    Some((end, id))
}

/// Return all `[Image #N]` IDs present in `text`.
pub fn find_image_chip_ids(text: &str) -> Vec<usize> {
    let mut ids = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if let Some((len, id)) = parse_chip_prefix(&text[i..]) {
            ids.push(id);
            i += len;
        } else {
            let step = text[i..].chars().next().map_or(1, char::len_utf8);
            i += step;
        }
    }
    ids
}

/// Return all byte ranges `(start, end)` of `[Image #N]` chips in `text`.
pub fn image_chip_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if let Some((len, _)) = parse_chip_prefix(&text[i..]) {
            out.push((i, i + len));
            i += len;
        } else {
            let step = text[i..].chars().next().map_or(1, char::len_utf8);
            i += step;
        }
    }
    out
}

/// Strip all `[Image #N]` tokens from `text`.
pub fn strip_image_chips(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some((len, _)) = parse_chip_prefix(&text[i..]) {
            i += len;
            if text.as_bytes().get(i) == Some(&b' ') {
                i += 1;
            }
        } else if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.trim().to_string()
}

#[derive(Debug)]
pub struct ExtractedPaste {
    pub rewritten: String,
    pub attached: Vec<ClipboardImageData>,
    pub warnings: Vec<String>,
}

/// Inspect pasted text for local image paths (including Rex `Cmd+V` temporary
/// screenshots, Finder drag-and-drop, quoted/escaped paths, and `file://` URIs).
/// Returns `None` when the paste contains no local image paths.
pub fn extract_pasted_images(
    text: &str,
    existing_input_ends_with_space_or_empty: bool,
    mut alloc_chip: impl FnMut(&ClipboardImageData) -> String,
) -> Option<ExtractedPaste> {
    let trimmed = text.trim();
    if let Some(candidate) = normalize_local_image_candidate(trimmed) {
        match read_local_image_file(&candidate) {
            Ok(img) => {
                let chip = alloc_chip(&img);
                let prefix = if existing_input_ends_with_space_or_empty {
                    ""
                } else {
                    " "
                };
                return Some(ExtractedPaste {
                    rewritten: format!("{prefix}{chip} "),
                    attached: vec![img],
                    warnings: Vec::new(),
                });
            }
            Err(ImageReadError::Rejected(msg)) => {
                return Some(ExtractedPaste {
                    rewritten: String::new(),
                    attached: Vec::new(),
                    warnings: vec![msg],
                });
            }
            Err(ImageReadError::NotFound) => {}
        }
    }

    let tokens = tokenize_paste_segments(text);
    let mut out = String::new();
    let mut attached = Vec::new();
    let mut warnings = Vec::new();

    for (raw, is_ws) in tokens {
        if is_ws {
            out.push_str(raw);
            continue;
        }
        let Some(candidate) = normalize_local_image_candidate(raw) else {
            out.push_str(raw);
            continue;
        };
        match read_local_image_file(&candidate) {
            Ok(img) => {
                let chip = alloc_chip(&img);
                attached.push(img);
                out.push_str(&chip);
            }
            Err(ImageReadError::Rejected(msg)) => {
                warnings.push(msg);
            }
            Err(ImageReadError::NotFound) => {
                out.push_str(raw);
            }
        }
    }

    if attached.is_empty() && warnings.is_empty() {
        return None;
    }
    if !attached.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
        out.push(' ');
    }
    Some(ExtractedPaste {
        rewritten: out,
        attached,
        warnings,
    })
}

fn tokenize_paste_segments(s: &str) -> Vec<(&str, bool)> {
    let bytes = s.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b' ' | b'\t' | b'\n') {
            let start = i;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n') {
                i += 1;
            }
            tokens.push((&s[start..i], true));
            continue;
        }
        let start = i;
        let mut quote: u8 = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                    i += 1;
                } else if b == b'\\' && quote == b'"' && i + 1 < bytes.len() {
                    i += 1;
                    i += s[i..].chars().next().map_or(1, char::len_utf8);
                } else {
                    i += s[i..].chars().next().map_or(1, char::len_utf8);
                }
                continue;
            }
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                i += s[i..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            if b == b'\'' || b == b'"' {
                quote = b;
                i += 1;
                continue;
            }
            if matches!(b, b' ' | b'\t' | b'\n') {
                break;
            }
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
        tokens.push((&s[start..i], false));
    }
    tokens
}

fn normalize_local_image_candidate(raw: &str) -> Option<PathBuf> {
    let mut s = raw.trim().to_string();
    if s.is_empty() || s.contains('\0') {
        return None;
    }
    if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\'')) || (s.starts_with('"') && s.ends_with('"')))
    {
        s = s[1..s.len() - 1].to_string();
    } else {
        s = unescape_shell_path(&s);
    }
    if s.len() >= 7 && s.as_bytes()[..7].eq_ignore_ascii_case(b"file://") {
        let rest = &s[7..];
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        s = percent_decode(path_part);
    }
    if !is_absolute_image_path(&s) {
        return None;
    }
    detect_image_mime_by_ext(Path::new(&s))?;
    Some(PathBuf::from(s))
}

fn unescape_shell_path(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && matches!(next, ' ' | '(' | ')' | '\'' | '"' | '\\' | '&' | ';')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_absolute_image_path(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with("\\\\") {
        return true;
    }
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

fn detect_image_mime_by_ext(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn is_protected_image_path(path: &Path) -> bool {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    for seg in ["/.ssh/", "/.aws/", "/.gnupg/", "/.config/angus/credentials"] {
        if normalized.contains(seg) {
            return true;
        }
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().starts_with(".env"))
}

enum ImageReadError {
    NotFound,
    Rejected(String),
}

fn read_local_image_file(path: &Path) -> Result<ClipboardImageData, ImageReadError> {
    let mime = detect_image_mime_by_ext(path).ok_or(ImageReadError::NotFound)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image")
        .to_string();
    if is_protected_image_path(path) {
        return Err(ImageReadError::Rejected(format!(
            "protected path {name} cannot be attached"
        )));
    }
    let meta = std::fs::metadata(path).map_err(|_| ImageReadError::NotFound)?;
    if !meta.is_file() {
        return Err(ImageReadError::NotFound);
    }
    let len = meta.len() as usize;
    if len == 0 || len > MAX_IMAGE_BYTES {
        return Err(ImageReadError::Rejected(format!(
            "{name} exceeds {} MiB limit",
            MAX_IMAGE_BYTES / (1024 * 1024)
        )));
    }
    let bytes = std::fs::read(path).map_err(|_| ImageReadError::NotFound)?;
    if !validate_image_magic(mime, &bytes) {
        return Err(ImageReadError::Rejected(format!(
            "invalid {mime} header in {name}"
        )));
    }
    Ok(ClipboardImageData {
        name,
        bytes: bytes.len(),
        image: InputImage::from_bytes(mime, &bytes),
    })
}

fn validate_image_magic(mime: &str, data: &[u8]) -> bool {
    match mime {
        "image/png" => data.starts_with(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']),
        "image/jpeg" => data.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        "image/webp" => data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP",
        _ => false,
    }
}

/// Read a PNG image from the OS clipboard.
pub fn read_clipboard_image() -> Result<ClipboardImageData, String> {
    let bytes = read_clipboard_png_bytes()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "clipboard image exceeds {} MiB limit",
            MAX_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    if !validate_image_magic("image/png", &bytes) {
        return Err("clipboard does not contain a PNG image".into());
    }
    Ok(ClipboardImageData {
        name: "clipboard.png".into(),
        bytes: bytes.len(),
        image: InputImage::from_bytes("image/png", &bytes),
    })
}

#[cfg(target_os = "macos")]
fn read_clipboard_png_bytes() -> Result<Vec<u8>, String> {
    use std::process::Command;
    if let Ok(out) = Command::new("pngpaste").arg("-").output()
        && out.status.success()
        && !out.stdout.is_empty()
    {
        return Ok(out.stdout);
    }
    let tmp = std::env::temp_dir().join(format!(
        "angus-clipboard-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let tmp_str = tmp.to_string_lossy().replace('"', "\\\"");
    let script = format!(
        "set pngData to the clipboard as «class PNGf»\n\
         set outFile to open for access POSIX file \"{tmp_str}\" with write permission\n\
         set eof outFile to 0\n\
         write pngData to outFile\n\
         close access outFile"
    );
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("failed to read macOS clipboard: {e}"))?;
    let data = std::fs::read(&tmp);
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        return Err("no PNG image found on macOS clipboard".into());
    }
    data.map_err(|_| "no PNG image found on macOS clipboard".into())
}

#[cfg(target_os = "linux")]
fn read_clipboard_png_bytes() -> Result<Vec<u8>, String> {
    use std::process::Command;
    if let Ok(out) = Command::new("wl-paste").args(["-t", "image/png"]).output()
        && out.status.success()
        && !out.stdout.is_empty()
    {
        return Ok(out.stdout);
    }
    if let Ok(out) = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png", "-o"])
        .output()
        && out.status.success()
        && !out.stdout.is_empty()
    {
        return Ok(out.stdout);
    }
    Err("no PNG image found; install wl-clipboard (Wayland) or xclip (X11)".into())
}

#[cfg(target_os = "windows")]
fn read_clipboard_png_bytes() -> Result<Vec<u8>, String> {
    use std::process::Command;
    let tmp = std::env::temp_dir().join(format!("angus-clipboard-{}.png", std::process::id()));
    let escaped = tmp.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $img = [System.Windows.Forms.Clipboard]::GetImage(); \
         if ($null -eq $img) {{ exit 1 }}; \
         $img.Save('{escaped}', [System.Drawing.Imaging.ImageFormat]::Png)"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| format!("failed to read Windows clipboard: {e}"))?;
    let data = std::fs::read(&tmp);
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        return Err("no PNG image found on Windows clipboard".into());
    }
    data.map_err(|_| "no PNG image found on Windows clipboard".into())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn read_clipboard_png_bytes() -> Result<Vec<u8>, String> {
    Err("clipboard image paste is not supported on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_HEADER: &[u8] = &[
        0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R',
    ];

    #[test]
    fn slash_command_disambiguation_rejects_paths() {
        assert!(!is_slash_command_input(
            "/var/folders/42/tmp/rex-clipboard-abc.png"
        ));
        assert!(!is_slash_command_input("/Users/test/a.png"));
        assert!(!is_slash_command_input("/"));
        assert!(!is_slash_command_input("/help\nsecond line"));
        assert!(is_slash_command_input("/help"));
        assert!(is_slash_command_input("/paste clear"));
    }

    #[test]
    fn chip_detection_and_strip() {
        assert_eq!(chip_ending_at("hello [Image #1] ", 17), Some((6, 1)));
        assert_eq!(chip_ending_at("hello [Image #2]", 16), Some((6, 2)));
        assert_eq!(chip_starting_at("hello [Image #1] hi", 6), Some((17, 1)));
        assert_eq!(
            find_image_chip_ids("compare [Image #1] and [Image #3]"),
            vec![1, 3]
        );
        assert_eq!(
            strip_image_chips("look at [Image #1] please"),
            "look at please"
        );
    }

    #[test]
    fn extract_pasted_local_png() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rex-clipboard-test.png");
        std::fs::write(&path, PNG_HEADER).unwrap();
        let mut next = 0usize;
        let extracted = extract_pasted_images(&path.to_string_lossy(), false, |_| {
            next += 1;
            format_image_chip(next)
        })
        .expect("should extract local png");
        assert_eq!(extracted.attached.len(), 1);
        assert_eq!(extracted.rewritten, " [Image #1] ");
        assert_eq!(extracted.attached[0].image.media_type, "image/png");
    }

    #[test]
    fn multibyte_utf8_paste_does_not_panic() {
        // Multi-byte UTF-8 where byte index 7 falls inside a CJK character or emoji,
        // plus backslash before CJK inside and outside quotes.
        for sample in [
            "你好世界",
            "测试一下粘贴中文",
            "😀🎉🚀✨",
            r"路径\中文\测试",
            r#""带引号\中文测试""#,
            "先来一段中文 然后再贴一段英文 hello world",
        ] {
            assert!(extract_pasted_images(sample, true, |_| "[Image #1]".into()).is_none());
        }
    }
}
