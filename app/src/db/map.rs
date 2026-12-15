//! Map view: rows placed by their place property (query2.map_by).
//!
//! Rotion cannot draw map tiles, so the card shows an honest schematic instead: a quiet
//! hairline grid with pins positioned by projecting the rows' coordinates into it (fit
//! bounds with padding), beside a compact list of the rows with places. Rows without a
//! place are counted in the "No place (N)" header line like Notion's toolbar does.

use super::chrome::{self, CELL_PX, CARD_INSET, ROW_H, ViewCtx};
use crate::state::AppState;
use notion_model::RecordMap;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, col, row, text};
use serde_json::{Map, Value};

/// Height of the map card (Notion's map area).
pub const MAP_H: f32 = 400.0;
/// Width of the compact place list beside the schematic.
const LIST_W: f32 = 280.0;
/// Size of one pin button.
const PIN_SIZE: f32 = 26.0;
/// Space kept between projected points and the map canvas edge, pin included.
const MAP_PAD: f32 = 24.0;
/// Pin layer inset that makes flex-placed pin centres land exactly where [`project`]
/// with [`MAP_PAD`] puts them.
const PIN_LAYER_INSET: f32 = MAP_PAD - PIN_SIZE / 2.0;

/// A parsed place value: coordinates and/or a name or address.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub name: String,
    pub address: String,
    /// `(latitude, longitude)` in degrees.
    pub coords: Option<(f64, f64)>,
}

impl Place {
    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty() && self.address.trim().is_empty() && self.coords.is_none()
    }
}

/// The place property of a map view (`query2.map_by`).
pub fn map_property(records: &RecordMap, view_id: &str) -> Option<String> {
    let view = records.get("collection_view", view_id)?;
    let by = &view.value["query2"]["map_by"];
    by.as_str()
        .or_else(|| by["property"].as_str())
        .or_else(|| view.value["format"]["map_by"].as_str())
        .map(str::trim)
        .filter(|property| !property.is_empty())
        .map(str::to_owned)
}

/// One row's place value, when its place property holds anything.
pub fn row_place(records: &RecordMap, row_id: &str, property: &str) -> Option<Place> {
    let row = records.get("block", row_id)?;
    parse_place(&row.value["properties"][property])
}

/// Parse a place property value defensively: any annotation carrying coordinates
/// (lat/lon, latitude/longitude, nested coords) and/or a name or address string counts.
/// The plain property text is the fallback name.
pub fn parse_place(value: &Value) -> Option<Place> {
    let mut place = Place::default();
    match value {
        Value::Array(items) if is_annotation(value) => {
            if let Some(payload) = items.get(1) {
                scan(payload, &mut place, 0);
            }
        }
        Value::Array(segments) => {
            let mut plain = String::new();
            for segment in segments {
                let Some(parts) = segment.as_array() else {
                    if let Some(text) = segment.as_str() {
                        plain.push_str(text);
                    } else if segment.is_object() {
                        scan(segment, &mut place, 0);
                    }
                    continue;
                };
                if let Some(text) = parts.first().and_then(Value::as_str) {
                    if parts.len() == 2
                        && matches!(parts.get(1), Some(Value::Object(_) | Value::String(_)))
                    {
                        // ["tag", {..}] without the usual text wrapper.
                        if let Some(payload) = parts.get(1) {
                            scan(payload, &mut place, 0);
                        }
                    } else {
                        plain.push_str(text);
                        if let Some(annotations) = parts.get(1) {
                            scan(annotations, &mut place, 0);
                        }
                    }
                } else if let Some(payload) = parts.get(1) {
                    scan(payload, &mut place, 0);
                }
            }
            if place.name.is_empty() {
                let trimmed = plain.trim();
                if !trimmed.is_empty() {
                    place.name = trimmed.to_owned();
                }
            }
        }
        Value::Object(_) => scan(value, &mut place, 0),
        Value::String(text) => scan_string(text, &mut place, 0),
        _ => {}
    }
    (!place.is_empty()).then_some(place)
}

/// A Notion annotation pair `[tag, payload]` as opposed to a text segment.
fn is_annotation(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() >= 2
            && items[0].is_string()
            && matches!(items.get(1), Some(Value::Object(_) | Value::String(_)))
    })
}

fn scan(value: &Value, place: &mut Place, depth: usize) {
    if depth > 6 {
        return;
    }
    match value {
        Value::Array(_) if is_annotation(value) => {
            if let Some(payload) = value.as_array().and_then(|items| items.get(1)) {
                scan(payload, place, depth + 1);
            }
        }
        Value::Array(items) => {
            for item in items {
                scan(item, place, depth + 1);
            }
        }
        Value::Object(map) => scan_object(map, place, depth),
        Value::String(text) => scan_string(text, place, depth),
        _ => {}
    }
}

fn scan_object(map: &Map<String, Value>, place: &mut Place, depth: usize) {
    if place.coords.is_none() {
        if let (Some(lat), Some(lon)) = (
            number_field(map, &["lat", "latitude"]),
            number_field(map, &["lon", "lng", "long", "longitude"]),
        ) {
            set_coords(place, lat, lon);
        }
    }
    if place.coords.is_none() {
        // GeoJSON-style coordinate arrays are [longitude, latitude].
        if let Some(arr) = map
            .get("coordinates")
            .or_else(|| map.get("coord"))
            .and_then(Value::as_array)
            .filter(|arr| arr.len() >= 2)
        {
            if let (Some(a), Some(b)) = (as_number(&arr[0]), as_number(&arr[1])) {
                set_coords(place, b, a);
            }
        }
    }
    if place.name.is_empty() {
        for key in ["name", "title", "place_name", "display_name", "label"] {
            if let Some(text) = map.get(key).and_then(Value::as_str).map(str::trim) {
                if !text.is_empty() && !is_url(text) {
                    place.name = text.to_owned();
                    break;
                }
            }
        }
    }
    if place.address.is_empty() {
        for key in [
            "address",
            "formatted_address",
            "full_address",
            "location_name",
            "description",
        ] {
            if let Some(text) = map.get(key).and_then(Value::as_str).map(str::trim) {
                if !text.is_empty() && !is_url(text) {
                    place.address = text.to_owned();
                    break;
                }
            }
        }
    }
    if place.address.is_empty() {
        if let Some(text) = map.get("location").and_then(Value::as_str).map(str::trim) {
            if !text.is_empty() && !is_url(text) {
                place.address = text.to_owned();
            }
        }
    }
    for nested in map.values() {
        if nested.is_object() || nested.is_array() {
            scan(nested, place, depth + 1);
        }
    }
}

fn scan_string(text: &str, place: &mut Place, depth: usize) {
    let trimmed = text.trim();
    if trimmed.is_empty() || is_url(trimmed) {
        return;
    }
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
    {
        scan(&parsed, place, depth + 1);
        return;
    }
    if place.address.is_empty() && looks_like_address(trimmed) {
        place.address = trimmed.to_owned();
    } else if place.name.is_empty() {
        place.name = trimmed.to_owned();
    } else if place.address.is_empty() {
        place.address = trimmed.to_owned();
    }
}

fn is_url(text: &str) -> bool {
    text.starts_with("http://")
        || text.starts_with("https://")
        || text.starts_with("mailto:")
        || text.starts_with("www.")
}

fn looks_like_address(text: &str) -> bool {
    text.contains(',') || text.chars().any(|c| c.is_ascii_digit())
}

fn number_field(map: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(as_number))
}

fn as_number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

fn set_coords(place: &mut Place, lat: f64, lon: f64) {
    if lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
    {
        place.coords = Some((lat, lon));
    }
}

/// Project latitude/longitude points into a `width` x `height` box, fitting the bounds
/// with `pad` free on every side, north up and east right. Both axes are fitted
/// independently so a schematic stays readable at any card width; a degenerate span
/// sits centred on its axis.
pub fn project(points: &[(f64, f64)], width: f32, height: f32, pad: f32) -> Vec<(f32, f32)> {
    if points.is_empty() {
        return Vec::new();
    }
    let pad = pad.max(0.0);
    let inner_w = (width - 2.0 * pad).max(0.0);
    let inner_h = (height - 2.0 * pad).max(0.0);
    let min_lat = points
        .iter()
        .map(|point| point.0)
        .fold(f64::INFINITY, f64::min);
    let max_lat = points
        .iter()
        .map(|point| point.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_lon = points
        .iter()
        .map(|point| point.1)
        .fold(f64::INFINITY, f64::min);
    let max_lon = points
        .iter()
        .map(|point| point.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let span_lat = max_lat - min_lat;
    let span_lon = max_lon - min_lon;
    let eps = 1e-9;
    points
        .iter()
        .map(|&(lat, lon)| {
            let x = if span_lon > eps {
                pad + ((lon - min_lon) / span_lon) as f32 * inner_w
            } else {
                width / 2.0
            };
            let y = if span_lat > eps {
                pad + ((max_lat - lat) / span_lat) as f32 * inner_h
            } else {
                height / 2.0
            };
            (x, y)
        })
        .collect()
}

/// The map view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let state = ctx.state(s).cloned().unwrap_or_default();
    let rows = ctx.rows(s);
    let loading = state.loading && rows.is_empty();
    let property = map_property(&s.records, ctx.view_id);
    let places: Vec<(String, Place)> = rows
        .iter()
        .filter_map(|row_id| {
            let place = property
                .as_deref()
                .and_then(|property| row_place(&s.records, row_id, property))?;
            Some((row_id.clone(), place))
        })
        .collect();
    let unplaced = rows.len().saturating_sub(places.len());

    let card = if loading {
        empty_card(ctx, chrome::loading(pal))
    } else if places.is_empty() {
        empty_card(
            ctx,
            chrome::note(
                &icons::MAP,
                "No places yet",
                "Add a place to a page to see it here",
                pal,
            ),
        )
    } else {
        map_card(s, ctx, &places)
    };

    let mut content = col().w_full().gap(6.0);
    if unplaced > 0 && !loading {
        content = content.child(
            row()
                .key(ctx.key("map-unplaced"))
                .w_full()
                .justify_end()
                .child(
                    text(format!("No place ({unplaced})"))
                        .font(T::CHROME)
                        .color(pal.text_muted),
                ),
        );
    }
    content = content.child(
        chrome::frame(ctx.key("map-frame"), pal)
            .padding(CARD_INSET)
            .child(card),
    );
    chrome::body(ctx, content, false)
}

fn empty_card(ctx: &ViewCtx, content: El) -> El {
    chrome::card(ctx.key("map-card"), ctx.pal)
        .w_full()
        .h(MAP_H)
        .center()
        .justify_center()
        .child(content)
}

fn map_card(s: &AppState, ctx: &ViewCtx, places: &[(String, Place)]) -> El {
    let pal = ctx.pal;
    let content = row()
        .key(ctx.key("map-content"))
        .w_full()
        .h_full()
        .child(schematic(s, ctx, places))
        .child(
            col()
                .key(ctx.key("map-divider"))
                .w(1.0)
                .h_full()
                .fill(pal.table_row_divider),
        )
        .child(place_list(s, ctx, places));
    chrome::card(ctx.key("map-card"), pal)
        .w_full()
        .h(MAP_H)
        .child(content)
}

fn schematic(s: &AppState, ctx: &ViewCtx, places: &[(String, Place)]) -> El {
    let pal = ctx.pal;
    let pinned: Vec<(&str, &Place, (f64, f64))> = places
        .iter()
        .filter_map(|(row_id, place)| {
            place.coords.map(|coords| (row_id.as_str(), place, coords))
        })
        .collect();
    let points: Vec<(f64, f64)> = pinned.iter().map(|(_, _, coords)| *coords).collect();
    let normalized = project(&points, 1.0, 1.0, 0.0);

    let mut canvas = col()
        .key(ctx.key("map-canvas"))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(grid(ctx, pal));
    if pinned.is_empty() {
        canvas = canvas.child(
            row()
                .key(ctx.key("map-no-coords"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .justify_center()
                .child(
                    text("No coordinates to plot")
                        .font(T::CHROME_SMALL)
                        .color(pal.text_faint),
                ),
        );
    }
    for ((row_id, place, _), (nx, ny)) in pinned.into_iter().zip(normalized) {
        canvas = canvas.child(pin_layer(s, ctx, row_id, place, nx, ny));
    }
    canvas
}

fn grid(ctx: &ViewCtx, pal: &'static Pal) -> El {
    let line = pal.table_row_divider;
    col()
        .key(ctx.key("map-grid"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(
            row()
                .w_full()
                .h_full()
                .justify_around()
                .children((0..4).map(|_| col().w(1.0).h_full().fill(line))),
        )
        .child(
            col()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .w_full()
                .h_full()
                .justify_around()
                .children((0..3).map(|_| row().w_full().h(1.0).fill(line))),
        )
}

fn pin_layer(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    place: &Place,
    nx: f32,
    ny: f32,
) -> El {
    let pal = ctx.pal;
    let x = nx.clamp(0.0, 1.0);
    let y = ny.clamp(0.0, 1.0);
    let title = chrome::row_title(s, row_id);
    let label = if place.name.trim().is_empty() {
        title
    } else {
        place.name.clone()
    };
    let button = chrome::opens_row(
        row()
            .key(ctx.key(format!("map-pin-{row_id}")))
            .size(PIN_SIZE, PIN_SIZE)
            .center()
            .justify_center()
            .radius(7.0)
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .label(format!("Open {label}"))
            .child(icons::ic(&icons::MAP_PIN, 18.0, pal.accent)),
        row_id,
        pal,
    );
    let button = chrome::row_menu(button, row_id, ctx.block_id);
    col()
        .key(ctx.key(format!("map-pin-layer-{row_id}")))
        .pin(
            Some(PIN_LAYER_INSET),
            Some(PIN_LAYER_INSET),
            Some(PIN_LAYER_INSET),
            Some(PIN_LAYER_INSET),
        )
        .child(col().w_full().grow(y))
        .child(
            row()
                .w_full()
                .child(row().grow(x))
                .child(button)
                .child(row().grow(1.0 - x)),
        )
        .child(col().w_full().grow(1.0 - y))
}

fn place_list(s: &AppState, ctx: &ViewCtx, places: &[(String, Place)]) -> El {
    let pal = ctx.pal;
    let header = row()
        .key(ctx.key("map-list-header"))
        .w_full()
        .h(34.0)
        .px(CELL_PX)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .child(
            text(format!("Places ({})", places.len()))
                .font(T::CHROME_SMALL)
                .color(pal.text_muted),
        );
    let list = col()
        .key(ctx.key("map-list"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(
            places
                .iter()
                .map(|(row_id, place)| place_row(s, ctx, row_id, place)),
        );
    col()
        .key(ctx.key("map-side"))
        .w(LIST_W)
        .h_full()
        .min_h(0.0)
        .child(header)
        .child(list)
}

fn place_row(s: &AppState, ctx: &ViewCtx, row_id: &str, place: &Place) -> El {
    let pal = ctx.pal;
    let title = chrome::row_title(s, row_id);
    let active = s
        .db_menu
        .as_ref()
        .is_some_and(|menu| menu.page == row_id);
    let mut info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(title)
                .key(ctx.key(format!("map-row-title-{row_id}")))
                .font(T::CHROME)
                .color(pal.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if !place.address.is_empty() {
        info = info.child(
            text(place.address.clone())
                .key(ctx.key(format!("map-row-address-{row_id}")))
                .font(T::CHROME_SMALL)
                .color(pal.text_muted)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    }
    let line = row()
        .key(ctx.key(format!("map-row-{row_id}")))
        .w_full()
        .min_h(ROW_H)
        .px(CELL_PX)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .fill(if active {
            pal.hover
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .child(icons::ic(&icons::MAP_PIN, 14.0, pal.accent))
        .child(info);
    chrome::row_menu(chrome::opens_row(line, row_id, pal), row_id, ctx.block_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;
    use serde_json::json;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "map", inline);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn key(inline: bool, name: &str) -> String {
        if inline {
            format!("db-pt:{name}")
        } else {
            name.to_owned()
        }
    }

    fn set_place(rt: &mut rune::Runtime<AppState>, id: &str, value: Value) {
        rt.update(|s, _| {
            s.records
                .apply_operations(&[notion_model::Operation::update(
                    notion_model::Pointer::new("block", id, None),
                    json!({ "properties": { "fByS": value } }),
                )])
                .unwrap();
        });
        // Two frames: the first commits the new tree, the second settles its flex layout.
        rt.frame(0.1);
        rt.frame(0.1);
    }

    fn text_present(rt: &rune::Runtime<AppState>, wanted: &str) -> bool {
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some(wanted))
    }

    #[test]
    fn map_property_comes_from_query2() {
        let records = notion_model::RecordMap::from_response(
            super::super::views_scene::records(),
        );
        assert_eq!(map_property(&records, "v-map").as_deref(), Some("fByS"));
        assert_eq!(map_property(&records, "v-table"), None);
    }

    #[test]
    fn place_annotations_parse_defensively() {
        let place = parse_place(&json!([
            ["Eiffel Tower", [["p", {
                "lat": 48.8584, "lon": 2.2945,
                "name": "Eiffel Tower", "address": "Champ de Mars, Paris"
            }]]]
        ]))
        .expect("place");
        assert_eq!(place.name, "Eiffel Tower");
        assert_eq!(place.address, "Champ de Mars, Paris");
        assert_eq!(place.coords, Some((48.8584, 2.2945)));

        let strings = parse_place(&json!([
            ["Brandenburg Gate", [["p", {
                "latitude": "52.5163", "longitude": "13.3777",
                "formatted_address": "Pariser Platz, Berlin"
            }]]]
        ]))
        .expect("place");
        assert_eq!(strings.coords, Some((52.5163, 13.3777)));
        assert_eq!(strings.address, "Pariser Platz, Berlin");
        assert_eq!(strings.name, "Brandenburg Gate");

        let nested = parse_place(&json!([
            ["Office", [["p", {
                "geometry": {"location": {"lat": 47.3769, "lng": 8.5417}},
                "label": "Bahnhofstrasse 1, Zürich"
            }]]]
        ]))
        .expect("place");
        assert_eq!(nested.coords, Some((47.3769, 8.5417)));
        assert_eq!(nested.name, "Bahnhofstrasse 1, Zürich");

        let geojson = parse_place(&json!([
            ["Point", [["p", {"coordinates": [8.5417, 47.3769]}]]]
        ]))
        .expect("place");
        assert_eq!(geojson.coords, Some((47.3769, 8.5417)));

        let address_only = parse_place(&json!([
            ["", [["p", "5 Avenue Anatole France, Paris"]]]
        ]))
        .expect("place");
        assert_eq!(address_only.address, "5 Avenue Anatole France, Paris");
        assert_eq!(address_only.coords, None);

        let name_only = parse_place(&json!([["Lake", [["p", "Lake Geneva"]]]]))
            .expect("place");
        assert_eq!(name_only.name, "Lake Geneva");

        // Links and unrelated annotations do not count as a place.
        assert_eq!(
            parse_place(&json!([["", [["a", "https://example.com"]]]])),
            None
        );
        assert_eq!(parse_place(&json!([])), None);
        assert_eq!(parse_place(&Value::Null), None);
        // Invalid coordinates are ignored, keeping the name.
        let invalid = parse_place(&json!([["Nowhere", [["p", {"lat": 200, "lon": 2}]]]]))
            .expect("place");
        assert_eq!(invalid.coords, None);
        assert_eq!(invalid.name, "Nowhere");
    }

    #[test]
    fn projection_fits_bounds_with_padding() {
        assert!(project(&[], 300.0, 200.0, 10.0).is_empty());

        let single = project(&[(47.0, 8.0)], 300.0, 200.0, 10.0);
        assert_eq!(single, vec![(150.0, 100.0)]);

        let points = [(47.0, 8.0), (48.0, 10.0)];
        let projected = project(&points, 300.0, 200.0, 10.0);
        // South-west corner at the padded bottom-left, north-east at the top-right.
        assert_eq!(projected[0], (10.0, 190.0));
        assert_eq!(projected[1], (290.0, 10.0));
        // North is up, east is right.
        assert!(projected[1].0 > projected[0].0);
        assert!(projected[1].1 < projected[0].1);
        // Same longitude stays on one vertical line, same latitude on one horizontal line.
        let vertical = project(&[(46.0, 9.0), (48.0, 9.0)], 100.0, 100.0, 5.0);
        assert!((vertical[0].0 - 50.0).abs() < 0.01);
        assert!((vertical[1].0 - 50.0).abs() < 0.01);
        let horizontal = project(&[(47.0, 8.0), (47.0, 9.0)], 100.0, 100.0, 5.0);
        assert!((horizontal[0].1 - 50.0).abs() < 0.01);
        assert!((horizontal[1].1 - 50.0).abs() < 0.01);
        // An interior point lands proportionally between the bounds.
        let mid = project(&[(47.0, 8.0), (48.0, 10.0), (47.5, 9.5)], 300.0, 200.0, 10.0)[2];
        assert!((mid.0 - 220.0).abs() < 0.01);
        assert!((mid.1 - 100.0).abs() < 0.01);
    }

    #[test]
    fn empty_fixture_shows_no_places_note_and_header() {
        for inline in [false, true] {
            let rt = runtime(inline);
            let frame = rt.presented(&key(inline, "map-frame")).expect("frame");
            let card = rt.presented(&key(inline, "map-card")).expect("card");
            assert!(card.0[2] > 0.0);
            assert!((card.0[3] - MAP_H).abs() < 1.0, "card height {}", card.0[3]);
            assert!(card.0[0] >= frame.0[0] && card.0[0] + card.0[2] <= frame.0[0] + frame.0[2] + 1.0);
            assert!(rt.presented(&key(inline, "map-unplaced")).is_some());
            assert!(text_present(&rt, "No place (10)"));
            assert!(text_present(&rt, "No places yet"));
            assert!(text_present(&rt, "Add a place to a page to see it here"));
            assert!(rt.presented(&key(inline, "map-pin-pt-1")).is_none());
        }
    }

    #[test]
    fn placed_rows_get_pins_list_rows_and_open_pages() {
        let mut rt = runtime(false);
        set_place(
            &mut rt,
            "pt-1",
            json!([["Eiffel Tower", [["p", {
                "lat": 48.8584, "lon": 2.2945,
                "name": "Eiffel Tower", "address": "Champ de Mars, Paris"
            }]]]]),
        );
        set_place(
            &mut rt,
            "pt-2",
            json!([["Brandenburg Gate", [["p", {
                "latitude": 52.5163, "longitude": 13.3777,
                "address": "Pariser Platz, Berlin"
            }]]]]),
        );
        set_place(
            &mut rt,
            "pt-3",
            json!([["Lake", [["p", "Lake Geneva"]]]]),
        );

        let frame = rt.presented("map-frame").expect("frame");
        let card = rt.presented("map-card").expect("card");
        assert!((card.0[3] - MAP_H).abs() < 1.0);
        assert!(card.0[0] >= frame.0[0] && card.0[0] + card.0[2] <= frame.0[0] + frame.0[2] + 1.0);
        assert!(text_present(&rt, "No place (7)"));
        assert!(text_present(&rt, "Places (3)"));

        // Pins only for rows with coordinates; all three places are listed.
        assert!(rt.presented("map-pin-pt-1").is_some());
        assert!(rt.presented("map-pin-pt-2").is_some());
        assert!(rt.presented("map-pin-pt-3").is_none());
        assert!(rt.presented("map-row-pt-1").is_some());
        assert!(rt.presented("map-row-pt-2").is_some());
        assert!(rt.presented("map-row-pt-3").is_some());
        assert!(rt.presented("map-row-title-pt-1").is_some());
        assert!(rt.presented("map-row-address-pt-1").is_some());
        assert!(rt.presented("map-row-address-pt-3").is_none());

        // Pin centres follow the projection of their coordinates into the canvas.
        let canvas = rt.presented("map-canvas").expect("canvas").0;
        let expected = project(&[(48.8584, 2.2945), (52.5163, 13.3777)], canvas[2], canvas[3], MAP_PAD);
        for (id, (ex, ey)) in [("pt-1", expected[0]), ("pt-2", expected[1])] {
            let pin = rt.presented(&format!("map-pin-{id}")).expect("pin").0;
            let cx = pin[0] + pin[2] / 2.0 - canvas[0];
            let cy = pin[1] + pin[3] / 2.0 - canvas[1];
            assert!((cx - ex).abs() < 1.5, "{id}: pin x {cx} vs {ex}");
            assert!((cy - ey).abs() < 1.5, "{id}: pin y {cy} vs {ey}");
            assert!(pin[0] >= canvas[0] - 0.5 && pin[0] + pin[2] <= canvas[0] + canvas[2] + 0.5);
            assert!(pin[1] >= canvas[1] - 0.5 && pin[1] + pin[3] <= canvas[1] + canvas[3] + 0.5);
        }
        // The list sits beside the canvas, not over it.
        let list = rt.presented("map-side").expect("side").0;
        assert!(list[0] >= canvas[0] + canvas[2] - 0.5);

        // List row opens the page.
        let (x, y) = rt.find("map-row-pt-1").expect("row");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt
            .state
            .tabs
            .active_tab()
            .unwrap()
            .current()
            .unwrap()
            .location
            .clone();
        assert_eq!(location, Location::Page("pt-1".into()));

        // Pin opens its page too.
        let mut rt = runtime(false);
        set_place(
            &mut rt,
            "pt-2",
            json!([["Brandenburg Gate", [["p", {"lat": 52.5163, "lon": 13.3777}]]]]),
        );
        let (x, y) = rt.find("map-pin-pt-2").expect("pin");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt
            .state
            .tabs
            .active_tab()
            .unwrap()
            .current()
            .unwrap()
            .location
            .clone();
        assert_eq!(location, Location::Page("pt-2".into()));
    }

    #[test]
    fn places_without_coordinates_skip_pins() {
        let mut rt = runtime(false);
        set_place(
            &mut rt,
            "pt-4",
            json!([["", [["p", "Somewhere with an address, Switzerland"]]]]),
        );
        assert!(rt.presented("map-pin-pt-4").is_none());
        assert!(rt.presented("map-row-pt-4").is_some());
        assert!(rt.presented("map-no-coords").is_some());
    }

    #[test]
    fn inline_placed_layout_uses_prefixed_keys() {
        let mut rt = runtime(true);
        set_place(
            &mut rt,
            "pt-1",
            json!([["Eiffel Tower", [["p", {"lat": 48.8584, "lon": 2.2945}]]]]),
        );
        assert!(rt.presented("db-pt:map-card").is_some());
        assert!(rt.presented("db-pt:map-pin-pt-1").is_some());
        assert!(rt.presented("db-pt:map-row-pt-1").is_some());
        assert!(rt.presented("db-pt:map-unplaced").is_some());
        let canvas = rt.presented("db-pt:map-canvas").expect("canvas").0;
        let pin = rt.presented("db-pt:map-pin-pt-1").expect("pin").0;
        let cx = pin[0] + pin[2] / 2.0 - canvas[0];
        let cy = pin[1] + pin[3] / 2.0 - canvas[1];
        assert!((cx - canvas[2] / 2.0).abs() < 1.5);
        assert!((cy - canvas[3] / 2.0).abs() < 1.5);
    }
}
