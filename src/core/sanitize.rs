//! Centralized display and report sanitization against `BiDi` Trojan-Source spoofing,
//! ANSI/OSC/VT100 terminal escape injection, and unsafe C0/C1 control characters.
//!
//! These helpers are strictly for **presentation** (GUI labels, CLI tables, HTML/Markdown
//! reports, and error messages). Real filesystem [`Path`](std::path::Path) / [`PathBuf`](std::path::PathBuf)
//! values used for OS I/O are never altered.

use std::path::Path;

/// Returns `true` if `ch` is a Unicode Bidirectional control character capable of
/// spoofing filename/path order (Trojan Source / CVE-2021-42574).
///
/// Covers LRE..=RLO (`U+202A..=U+202E`), LRI..=PDI (`U+2066..=U+2069`),
/// LRM/RLM (`U+200E..=U+200F`), and Arabic Letter Mark (`U+061C`).
pub const fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
    )
}

/// Returns `true` if `ch` is a C0 control, DEL (`0x7F`), or C1 control character.
pub const fn is_control_char(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}')
}

/// Strips ANSI / VT100 / xterm escape sequences (CSI, OSC, DCS, SOS, PM, APC, and
/// 2-byte/nF `ESC` sequences, as well as 8-bit C1 equivalents) from `raw`.
pub fn strip_ansi_sequences(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            // 7-bit ESC introducer
            '\x1b' => {
                match chars.peek().copied() {
                    // CSI: ESC [ params(0x30..=0x3F)* intermediates(0x20..=0x2F)* final(0x40..=0x7E)
                    Some('[') => {
                        chars.next();
                        skip_csi(&mut chars);
                    }
                    // OSC: ESC ] ... (BEL | ST)
                    Some(']') => {
                        chars.next();
                        skip_string_sequence(&mut chars, true);
                    }
                    // DCS (P), SOS (X), PM (^), APC (_): ESC <ch> ... ST
                    Some('P' | 'X' | '^' | '_') => {
                        chars.next();
                        skip_string_sequence(&mut chars, false);
                    }
                    // nF / 2-byte ESC sequence: intermediate bytes (0x20..=0x2F)* + final (0x30..=0x7E)
                    Some(next) if ('\x20'..='\x7E').contains(&next) => {
                        while let Some(&c) = chars.peek() {
                            if ('\x20'..='\x2F').contains(&c) {
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        if let Some(&c) = chars.peek()
                            && ('\x30'..='\x7E').contains(&c)
                        {
                            chars.next();
                        }
                    }
                    // Lone ESC or ESC followed by non-sequence char: drop the ESC itself.
                    _ => {}
                }
            }
            // 8-bit C1 CSI
            '\u{009B}' => {
                skip_csi(&mut chars);
            }
            // 8-bit C1 OSC
            '\u{009D}' => {
                skip_string_sequence(&mut chars, true);
            }
            // 8-bit C1 DCS / SOS / PM / APC
            '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                skip_string_sequence(&mut chars, false);
            }
            other => out.push(other),
        }
    }

    out
}

fn skip_csi(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&c) = chars.peek() {
        if ('\x30'..='\x3F').contains(&c) {
            chars.next();
        } else {
            break;
        }
    }
    while let Some(&c) = chars.peek() {
        if ('\x20'..='\x2F').contains(&c) {
            chars.next();
        } else {
            break;
        }
    }
    if let Some(&c) = chars.peek()
        && ('\x40'..='\x7E').contains(&c)
    {
        chars.next();
    }
}

fn skip_string_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, stop_on_bel: bool) {
    while let Some(c) = chars.next() {
        if stop_on_bel && c == '\x07' {
            break;
        }
        // C1 String Terminator (ST)
        if c == '\u{009C}' {
            break;
        }
        // 7-bit String Terminator: ESC \
        if c == '\x1b' && chars.peek() == Some(&'\\') {
            chars.next();
            break;
        }
        // Do not consume across hard line breaks on unterminated sequences.
        if c == '\n' || c == '\r' {
            break;
        }
    }
}

/// Sanitizes untrusted text for single-line display across GUI labels, CLI tables,
/// HTML text, and Markdown cells.
///
/// - Strips ANSI/VT100/OSC/CSI/DCS escape sequences completely (including parameters).
/// - Strips Unicode `BiDi` Trojan-Source overrides, isolates, and directional marks.
/// - Converts line breaks (`\r`, `\n`, `U+2028`, `U+2029`) and `\t` to ASCII spaces.
/// - Strips NUL and all other C0/C1/DEL control characters.
/// - Preserves legitimate Arabic, Latin, CJK, emoji, ZWJ, and Windows `\\?\` paths.
pub fn sanitize_display_text(raw: &str) -> String {
    let stripped = strip_ansi_sequences(raw);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_was_cr = false;

    for ch in stripped.chars() {
        if ch == '\r' {
            out.push(' ');
            prev_was_cr = true;
            continue;
        }
        if ch == '\n' {
            if !prev_was_cr {
                out.push(' ');
            }
            prev_was_cr = false;
            continue;
        }
        prev_was_cr = false;

        if ch == '\t' || ch == '\u{2028}' || ch == '\u{2029}' {
            out.push(' ');
            continue;
        }
        if is_bidi_control(ch) || is_control_char(ch) {
            continue;
        }
        out.push(ch);
    }

    out
}

/// Sanitizes untrusted text while preserving explicit `\n` line breaks (for multi-line
/// error messages or diagnostics output).
pub fn sanitize_multiline_text(raw: &str) -> String {
    let stripped = strip_ansi_sequences(raw);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_was_cr = false;

    for ch in stripped.chars() {
        if ch == '\r' {
            out.push('\n');
            prev_was_cr = true;
            continue;
        }
        if ch == '\n' {
            if !prev_was_cr {
                out.push('\n');
            }
            prev_was_cr = false;
            continue;
        }
        prev_was_cr = false;

        if ch == '\t' {
            out.push(' ');
            continue;
        }
        if ch == '\u{2028}' || ch == '\u{2029}' {
            out.push('\n');
            continue;
        }
        if is_bidi_control(ch) || is_control_char(ch) {
            continue;
        }
        out.push(ch);
    }

    out
}

/// Convenience helper sanitizing a filesystem [`Path`] strictly for display.
pub fn sanitize_display_path(path: &Path) -> String {
    sanitize_display_text(&path.to_string_lossy())
}

/// Truncates `text` cleanly in the middle by Unicode scalar count (never panicking on
/// multi-byte UTF-8 boundaries) so long filesystem paths keep their root and filename visible.
pub fn truncate_display_middle(text: &str, max_chars: usize) -> String {
    let sanitized = sanitize_display_text(text);
    let total_chars = sanitized.chars().count();
    if total_chars <= max_chars || max_chars < 5 {
        return sanitized;
    }

    // Reserve 1 char for '…', biasing slightly toward the trailing filename.
    let keep = max_chars - 1;
    let head_len = keep / 3;
    let tail_len = keep - head_len;

    let head: String = sanitized.chars().take(head_len).collect();
    let tail: String = sanitized
        .chars()
        .skip(total_chars.saturating_sub(tail_len))
        .collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_all_bidi_trojan_source_controls_while_preserving_arabic() {
        let spoofed = "report\u{202E}4pm.exe";
        assert_eq!(sanitize_display_text(spoofed), "report4pm.exe");

        let all_bidi = concat!(
            "A\u{202A}",
            "B\u{202B}",
            "C\u{202C}",
            "D\u{202D}",
            "E\u{202E}",
            "F\u{2066}",
            "G\u{2067}",
            "H\u{2068}",
            "I\u{2069}",
            "J\u{200E}",
            "K\u{200F}",
            "L\u{061C}",
            "M"
        );
        assert_eq!(sanitize_display_text(all_bidi), "ABCDEFGHIJKLM");

        // Real Arabic letters, tashkeel, and mixed Latin paths stay 100% intact.
        let arabic = r"\\?\D:\المونتاج\مشهد_رئيسي_01.mov";
        assert_eq!(sanitize_display_text(arabic), arabic);
    }

    #[test]
    fn strips_ansi_csi_osc_dcs_and_c1_escape_sequences() {
        // SGR color + cursor clear
        assert_eq!(
            sanitize_display_text("\x1b[31mERROR\x1b[0m \x1b[2Jclean"),
            "ERROR clean"
        );
        // OSC 8 hyperlink and OSC 52 clipboard exfiltration
        assert_eq!(
            sanitize_display_text("\x1b]8;;https://evil.example\x07click\x1b]8;;\x07"),
            "click"
        );
        assert_eq!(
            sanitize_display_text("safe\x1b]52;c;cHduZWQ=\x07.mp4"),
            "safe.mp4"
        );
        // OSC with ST terminator (ESC \)
        assert_eq!(
            sanitize_display_text("clip\x1b]0;pwned title\x1b\\_01.mov"),
            "clip_01.mov"
        );
        // DCS sequence and 8-bit C1 CSI
        assert_eq!(
            sanitize_display_text("a\x1bP1$r0m\x1b\\b\u{009B}31mc"),
            "abc"
        );
        // C0 controls including NUL, BEL, BS, CR/LF
        assert_eq!(
            sanitize_display_text("clip\0name\x07\x08\r\nnext\tline\x7F"),
            "clipname next line"
        );
    }

    #[test]
    fn truncate_display_middle_is_utf8_safe_on_arabic_and_emoji() {
        let long_ar = r"D:\مشاريع_الفيديو\الفيلم_الوثائقي_الكبير\مشهد_المقابلة_النهائية_🎬_01.mov";
        let truncated = truncate_display_middle(long_ar, 30);
        assert!(truncated.chars().count() <= 30);
        assert!(truncated.contains('…'));
        assert!(
            Path::new(&truncated)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mov"))
        );

        let short = "clip.mp4";
        assert_eq!(truncate_display_middle(short, 30), short);
    }

    #[test]
    fn multiline_preserves_newlines_while_stripping_escapes_and_bidi() {
        let raw = "line1\x1b[31m\u{202E}\r\nline2\0\x07\nline3";
        assert_eq!(sanitize_multiline_text(raw), "line1\nline2\nline3");
    }
}
