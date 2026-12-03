//! Rotion's own clipboard form: the copied block tree as JSON, base64 in a `data-rotion-blocks`
//! attribute of the HTML (Rune keeps `data-*` attributes and offers no custom pasteboard type).
use notion_model::actions::PasteBlock;
use notion_model::{Mark, Span};
use serde_json::{Map, Value, json};

pub(super) const ATTRIBUTE: &str = "data-rotion-blocks";

pub(super) struct Payload {
    /// Text selected inside one block: pastes merge it inline.
    pub inline: bool,
    pub blocks: Vec<PasteBlock>,
}

pub(super) fn encode(payload: &Payload) -> String {
    let value = json!({
        "v": 1,
        "inline": payload.inline,
        "blocks": payload.blocks.iter().map(block_json).collect::<Vec<_>>(),
    });
    base64_encode(value.to_string().as_bytes())
}

/// The payload inside clipboard HTML, if Rotion wrote it.
pub(super) fn find(html: &str) -> Option<Payload> {
    let start = html.find(ATTRIBUTE)? + ATTRIBUTE.len();
    let rest = html[start..].trim_start().strip_prefix('=')?.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let rest = &rest[1..];
    let value = &rest[..rest.find(quote)?];
    let bytes = base64_decode(value)?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    if value["v"].as_u64() != Some(1) {
        return None;
    }
    let blocks = value["blocks"]
        .as_array()?
        .iter()
        .filter_map(block_from)
        .collect::<Vec<_>>();
    (!blocks.is_empty()).then_some(Payload {
        inline: value["inline"].as_bool().unwrap_or(false),
        blocks,
    })
}

fn block_json(block: &PasteBlock) -> Value {
    json!({
        "type": block.kind,
        "text": block.text,
        "spans": block.spans.iter().map(|span| json!([span.range.start, span.range.end, span.mark.to_wire()])).collect::<Vec<_>>(),
        "properties": block.properties,
        "format": block.format,
        "children": block.children.iter().map(block_json).collect::<Vec<_>>(),
    })
}

fn block_from(value: &Value) -> Option<PasteBlock> {
    let text = value["text"].as_str().unwrap_or_default().to_owned();
    let spans = value["spans"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|span| {
            let start = span[0].as_u64()? as usize;
            let end = span[1].as_u64()? as usize;
            (start < end && end <= text.len()).then(|| Span { range: start..end, mark: Mark::from_wire(&span[2]) })
        })
        .collect();
    let object = |key: &str| value[key].as_object().cloned().unwrap_or_else(Map::new);
    Some(PasteBlock {
        kind: value["type"].as_str()?.to_owned(),
        text,
        spans,
        properties: object("properties"),
        format: object("format"),
        children: value["children"].as_array().into_iter().flatten().filter_map(block_from).collect(),
    })
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut bits = 0u32;
    let mut count = 0;
    for c in text.bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let v = ALPHABET.iter().position(|a| *a == c)? as u32;
        bits = bits << 6 | v;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for text in ["", "a", "ab", "abc", "abcd", "Grüsse ‣ \"quoted\""] {
            assert_eq!(base64_decode(&base64_encode(text.as_bytes())).unwrap(), text.as_bytes());
        }
    }
}