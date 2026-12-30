// SPDX-License-Identifier: GPL-3.0-only
//! Text for songs and lists: clocks, lengths, sizes, dates, counts (Ui.kt helpers).

use gtk::glib;

use crate::i18n::{f, p};

/// "1:02:03" or "2:03".
pub fn clock(ms: i64) -> String {
    let total = (ms / 1000).max(0);
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "1.4 GB".
pub fn bytes(b: i64) -> String {
    if b < 1024 {
        return format!("{b} B");
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut v = b as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    decimal(&format!("{v:.1} {}", units[i]))
}

/// Uses the phone's decimal separator (a comma in Dutch, French and German).
pub fn decimal(s: &str) -> String {
    if crate::i18n::language() == "en" { s.to_string() } else { s.replace('.', ",") }
}

/// The server's dates ("2024-05-01T20:00:00.0000000Z", sometimes without a zone) as a date-time.
pub fn parse_iso(iso: &str) -> Option<glib::DateTime> {
    let mut s = iso.trim().to_string();
    if s.is_empty() {
        return None;
    }
    let has_zone = s.ends_with('Z') || {
        let tail = &s[s.len().saturating_sub(6)..];
        tail.len() == 6 && (tail.starts_with('+') || tail.starts_with('-')) && tail.as_bytes()[3] == b':'
    };
    if !has_zone {
        s.push('Z');
    }
    // GLib takes at most 6 fractional digits.
    if let Some(dot) = s.find('.') {
        let end = s[dot + 1..].find(|c: char| !c.is_ascii_digit()).map(|e| dot + 1 + e).unwrap_or(s.len());
        if end - dot - 1 > 6 {
            s.replace_range(dot + 7..end, "");
        }
    }
    glib::DateTime::from_iso8601(&s, None).ok()
}

pub fn iso_to_epoch_ms(iso: Option<&str>) -> Option<i64> {
    let d = parse_iso(iso?)?;
    Some(d.to_unix() * 1000 + (d.microsecond() / 1000) as i64)
}

fn local(iso: Option<&str>) -> Option<glib::DateTime> {
    parse_iso(iso?)?.to_local().ok()
}

/// "1 May 2024".
pub fn date(iso: Option<&str>) -> Option<String> {
    local(iso).map(|d| crate::i18n::format_date(&d, "%-d %b %Y"))
}

/// Initials for a profile picture placeholder ("Jane Doe" → "JD").
pub fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    let s: String = match parts.len() {
        0 => "?".into(),
        1 => parts[0].chars().take(2).collect(),
        _ => parts.iter().take(2).filter_map(|p| p.chars().next()).collect(),
    };
    s.to_uppercase()
}

/// An album's or playlist's length: "1 hr 12 min" or "48 min" (None when unknown).
pub fn length(seconds: i64) -> Option<String> {
    if seconds <= 0 {
        return None;
    }
    let min = (seconds + 30) / 60;
    let (h, m) = (min / 60, min % 60);
    Some(if h > 0 { f("{a0} hr {a1} min", &[("a0", &h), ("a1", &m)]) } else { f("{a0} min", &[("a0", &m.max(1))]) })
}

/// "12 songs".
pub fn songs(n: i64) -> String {
    p("{n} song", "{n} songs", n, &[])
}

/// "3 albums".
pub fn albums(n: i64) -> String {
    p("{n} album", "{n} albums", n, &[])
}

/// The letter a list jumps to: "A".."Z", or "#" for anything else.
pub fn sort_letter(s: Option<&str>) -> String {
    let l = s.unwrap_or("").trim().to_lowercase();
    let l = l.strip_prefix("the ").unwrap_or(&l);
    match l.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().to_string(),
        _ => "#".into(),
    }
}

/// "12,345" in the phone's way of writing numbers (spaces or dots in some languages).
pub fn count(n: i64) -> String {
    let sep = match crate::i18n::language() {
        "nl" | "de" => ".",
        "fr" => "\u{202f}",
        _ => ",",
    };
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    #[test]
    fn helpers() {
        assert_eq!(super::clock(61_000), "1:01");
        assert_eq!(super::sort_letter(Some("The Beatles")), "B");
        assert_eq!(super::sort_letter(Some("2Pac")), "#");
    }
}
