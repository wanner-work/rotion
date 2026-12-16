//! Pure display formatting for database property values (number formats, URLs, files).

use serde_json::Value;

/// A formatted number for a Notion number property. Unknown/malformed input stays
/// readable as written rather than disappearing.
pub fn format_number(raw: &str, format: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let cleaned = raw.replace(',', "");
    let Ok(value) = cleaned.parse::<f64>() else {
        return raw.to_owned();
    };
    if !value.is_finite() {
        return raw.to_owned();
    }
    format_number_value(value, format)
}

/// Format a computed numeric value (table aggregations, formula results) with a schema
/// number format.
pub fn format_number_value(value: f64, format: &str) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let format = format.trim();
    match format {
        "percent" => format!("{}%", grouped_trimmed(value * 100.0, 2)),
        _ if currency(format).is_some() => {
            let (prefix, suffix, decimals) = currency(format).unwrap();
            let rounded = round_to(value, decimals);
            let sign = if rounded < 0.0 { "-" } else { "" };
            format!("{sign}{prefix}{}{suffix}", grouped_fixed(rounded.abs(), decimals))
        }
        "number_with_commas" | "number_with_comma" | "comma" => grouped_trimmed(value, 2),
        _ => plain_trimmed(value, 2),
    }
}

/// Currency symbol/prefix and suffix with fixed decimal places, by Notion schema name.
fn currency(format: &str) -> Option<(&'static str, &'static str, usize)> {
    Some(match format.to_ascii_lowercase().as_str() {
        "dollar" | "us_dollar" | "usd" => ("$", "", 2),
        "euro" | "eur" => ("€", "", 2),
        "pound" | "gbp" => ("£", "", 2),
        "yen" | "jpy" => ("¥", "", 0),
        "franc" | "swiss_franc" | "chf" | "sfr" => ("CHF ", "", 2),
        "ruble" | "rub" => ("₽", "", 2),
        "rupee" | "inr" => ("₹", "", 2),
        "won" | "krw" => ("₩", "", 0),
        "yuan" | "cny" => ("¥", "", 2),
        "real" | "brl" | "brazilian_real" => ("R$", "", 2),
        "lira" | "try" | "turkish_lira" => ("₺", "", 2),
        "rand" | "zar" => ("R", "", 2),
        "hong_kong_dollar" => ("HK$", "", 2),
        "new_zealand_dollar" => ("NZ$", "", 2),
        "australian_dollar" => ("A$", "", 2),
        "canadian_dollar" => ("C$", "", 2),
        "singapore_dollar" => ("S$", "", 2),
        "mexican_peso" => ("MX$", "", 2),
        "krona" | "swedish_krona" | "sek" => ("kr ", "", 2),
        "norwegian_krone" | "nok" => ("kr ", "", 2),
        "danish_krone" | "dkk" => ("kr ", "", 2),
        "czech_koruna" | "czk" => ("", " Kč", 2),
        "taiwan_dollar" => ("NT$", "", 2),
        "philippine_peso" => ("₱", "", 2),
        "baht" | "thai_baht" => ("฿", "", 2),
        "rupiah" | "indonesian_rupiah" => ("Rp", "", 2),
        "ringgit" | "malaysian_ringgit" => ("RM", "", 2),
        "shekel" | "ils" => ("₪", "", 2),
        "dirham" | "aed" => ("AED ", "", 2),
        "chilean_peso" => ("CLP$", "", 0),
        "colombian_peso" => ("COP$", "", 2),
        "argentine_peso" => ("ARS$", "", 2),
        "vietnamese_dong" => ("₫", "", 0),
        _ => return None,
    })
}

fn round_to(value: f64, decimals: usize) -> f64 {
    let factor = 10f64.powi(decimals as i32);
    (value * factor).round() / factor
}

fn trim_decimals(mut text: String) -> String {
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" { "0".into() } else { text }
}

fn plain_trimmed(value: f64, max_decimals: usize) -> String {
    let rounded = round_to(value, max_decimals);
    if rounded.abs() < 1e-12 {
        return "0".into();
    }
    let sign = if rounded < 0.0 { "-" } else { "" };
    let text = format!("{:.*}", max_decimals, rounded.abs());
    format!("{sign}{}", trim_decimals(text))
}

fn grouped_trimmed(value: f64, max_decimals: usize) -> String {
    group_integer(&plain_trimmed(value, max_decimals))
}

fn grouped_fixed(value_abs: f64, decimals: usize) -> String {
    group_integer(&format!("{:.*}", decimals, value_abs))
}

fn group_integer(number: &str) -> String {
    let (sign, rest) = match number.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", number),
    };
    let (integer, fraction) = match rest.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (rest, None),
    };
    let mut out = String::new();
    for (index, ch) in integer.chars().enumerate() {
        if index > 0 && (integer.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    format!("{sign}{out}")
}

/// Scheme-less URL split into host and path for Notion's shortened URL display. Long URLs
/// keep the host and first path segment plus the last few characters of the final segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortUrl {
    pub host: String,
    pub path: String,
}

const SHORT_URL_MAX: usize = 30;
const SHORT_URL_TAIL: usize = 6;

pub fn shorten_url(raw: &str) -> ShortUrl {
    let trimmed = raw.trim();
    let no_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .or_else(|| trimmed.strip_prefix("HTTP://"))
        .unwrap_or(trimmed);
    if no_scheme.is_empty() {
        return ShortUrl { host: String::new(), path: String::new() };
    }
    let (host, rest) = match no_scheme.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (no_scheme, String::new()),
    };
    let host = host.strip_prefix("www.").unwrap_or(host).to_owned();
    if rest.is_empty() || host.chars().count() + rest.chars().count() <= SHORT_URL_MAX {
        return ShortUrl { host, path: rest };
    }
    let segments: Vec<&str> = rest
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let Some(last) = segments.last().copied() else {
        return ShortUrl { host, path: rest };
    };
    let tail: String = last
        .chars()
        .rev()
        .take(SHORT_URL_TAIL)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let path = if segments.len() >= 2 {
        format!("/{}/…{tail}", segments[0])
    } else {
        format!("/…{tail}")
    };
    ShortUrl { host, path }
}

/// One entry of a Notion files property: the display name and where the file lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileValue {
    pub name: String,
    pub source: String,
}

/// Read Notion's files property segments into chips. Notion stores each file as a rich-text
/// segment (its name or attachment URL, optionally with an `a` annotation) separated by commas.
pub fn parse_files(raw: &Value) -> Vec<FileValue> {
    let mut items = Vec::new();
    let Some(segments) = raw.as_array() else {
        return items;
    };
    for segment in segments {
        let text = segment.get(0).and_then(Value::as_str).unwrap_or_default().trim();
        let annotation = segment
            .get(1)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|annotation| annotation.get(0).and_then(Value::as_str) == Some("a"))
            .and_then(|annotation| annotation.get(1).and_then(Value::as_str))
            .filter(|url| !url.is_empty())
            .map(str::to_owned);
        let separator = !text.is_empty() && text.chars().all(|ch| ch == ',' || ch.is_whitespace());
        if separator {
            continue;
        }
        let placeholder = text.is_empty() || text == "‣" || text == "•";
        if let Some(source) = annotation {
            let name = if !placeholder && !text.starts_with("http://") && !text.starts_with("https://") {
                if text.starts_with("attachment:") {
                    clean_file_name(&notion_editor::file_name_of(text))
                } else {
                    clean_file_name(text)
                }
            } else {
                clean_file_name(&notion_editor::file_name_of(&source))
            };
            if !name.is_empty() || !source.is_empty() {
                items.push(FileValue { name, source });
            }
        } else if !text.is_empty() {
            if text.starts_with("attachment:") || text.starts_with("http://") || text.starts_with("https://") {
                let name = clean_file_name(&notion_editor::file_name_of(text));
                items.push(FileValue { name, source: text.to_owned() });
            } else if text.contains(',') {
                for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
                    items.push(FileValue { name: part.to_owned(), source: part.to_owned() });
                }
            } else {
                let name = clean_file_name(text.trim_matches(',').trim());
                items.push(FileValue { name: name.clone(), source: name });
            }
        }
    }
    items
}

fn clean_file_name(name: &str) -> String {
    name.trim().trim_matches(',').trim().to_owned()
}

/// Whether a file name has an image extension that can be shown as a thumbnail.
pub fn is_image_file(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(
        extension.as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp" | "tif" | "tiff" | "svg")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_formats_match_notion() {
        assert_eq!(format_number("1000000", "number_with_commas"), "1,000,000");
        assert_eq!(format_number("1234.5", "number_with_commas"), "1,234.5");
        assert_eq!(format_number("1234.5", "number"), "1234.5");
        assert_eq!(format_number("1000000", "number"), "1000000");
        assert_eq!(format_number("1.5", "percent"), "150%");
        assert_eq!(format_number("0.42", "percent"), "42%");
        assert_eq!(format_number("0.998", "percent"), "99.8%");
        assert_eq!(format_number("0.7", "percent"), "70%");
        assert_eq!(format_number("1000000", "swiss_franc"), "CHF 1,000,000.00");
        assert_eq!(format_number("99.9", "franc"), "CHF 99.90");
        assert_eq!(format_number("45000", "swiss_franc"), "CHF 45,000.00");
        assert_eq!(format_number("0", "swiss_franc"), "CHF 0.00");
        assert_eq!(format_number("1234.5", "dollar"), "$1,234.50");
        assert_eq!(format_number("1234.5", "euro"), "€1,234.50");
        assert_eq!(format_number("1234.5", "pound"), "£1,234.50");
        assert_eq!(format_number("1234", "yen"), "¥1,234");
        assert_eq!(format_number("-1234.5", "dollar"), "-$1,234.50");
        assert_eq!(format_number("-0.5", "percent"), "-50%");
        assert_eq!(format_number("", "percent"), "");
        assert_eq!(format_number("not a number", "percent"), "not a number");
    }

    #[test]
    fn urls_shorten_without_scheme_and_keep_a_dimmed_path() {
        assert_eq!(
            shorten_url("https://example.com/0"),
            ShortUrl { host: "example.com".into(), path: "/0".into() }
        );
        assert_eq!(
            shorten_url("https://www.linkedin.com/in/jonas-wanner-glow-9"),
            ShortUrl { host: "linkedin.com".into(), path: "/in/…glow-9".into() }
        );
        assert_eq!(
            shorten_url("https://apps.apple.com/ch/app/very-long-name/id000000"),
            ShortUrl { host: "apps.apple.com".into(), path: "/ch/…000000".into() }
        );
        assert_eq!(
            shorten_url("http://example.com"),
            ShortUrl { host: "example.com".into(), path: String::new() }
        );
    }

    #[test]
    fn files_parse_names_urls_attachments_and_separators() {
        let files = parse_files(&json!([
            ["notion-cover.jpg", [["a", "https://files.example/notion-cover.jpg"]]],
            [","],
            ["handbuch.pdf", [["a", "attachment:file-1:handbuch.pdf"]]]
        ]));
        assert_eq!(
            files,
            vec![
                FileValue { name: "notion-cover.jpg".into(), source: "https://files.example/notion-cover.jpg".into() },
                FileValue { name: "handbuch.pdf".into(), source: "attachment:file-1:handbuch.pdf".into() }
            ]
        );
        assert_eq!(
            parse_files(&json!([["notion-cover.jpg,handbuch.pdf"]])),
            vec![
                FileValue { name: "notion-cover.jpg".into(), source: "notion-cover.jpg".into() },
                FileValue { name: "handbuch.pdf".into(), source: "handbuch.pdf".into() }
            ]
        );
        assert_eq!(
            parse_files(&json!([["attachment:file-2:photo.png", [["a", "https://files.example/photo.png"]]]])),
            vec![FileValue { name: "photo.png".into(), source: "https://files.example/photo.png".into() }]
        );
        assert_eq!(
            parse_files(&json!([["‣", [["a", "attachment:file-3:Sketch%201.pdf"]]]])),
            vec![FileValue { name: "Sketch 1.pdf".into(), source: "attachment:file-3:Sketch%201.pdf".into() }]
        );
    }
}
