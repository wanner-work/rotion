//! Reading queryCollection answers. Every view type names its reducer differently:
//! plain lists come back as `{"type":"results","blockIds":[..]}` under
//! `collection_group_results`, `calendar_results`, `timeline_results`, `feed_results`,
//! `form_editor_results`; grouped views (board columns, grouped tables, charts) come back as
//! `{"type":"groups","results":[{value}],"blockResults":{key:{blockIds}},"aggregationResults":..}`
//! under `board_columns`, `table_groups` or `grouped_chart_results`.

use super::DbGroup;
use serde_json::Value;

/// The rows and groups of one view query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    /// Rows in server order; for grouped views all groups' rows, group after group.
    pub rows: Vec<String>,
    pub groups: Vec<DbGroup>,
    /// The answer came from a groups reducer.
    pub grouped: bool,
    pub has_more: bool,
    /// The reducer the rows came from (`collection_group_results`, `board_columns`, ...).
    pub reducer: String,
    /// That reducer's row limit in the compiled request (the "Load more" step), 0 if none.
    pub limit: u32,
}

/// Parse a whole queryCollection response (`{"result":{"reducerResults":..},"compiledRequest":..}`).
pub fn parse(response: &Value) -> Parsed {
    let mut parsed = Parsed::default();
    let Some(reducers) = response["result"]["reducerResults"].as_object() else { return parsed };
    // A results reducer wins over a groups one (a grouped view's extra reducers stay aside).
    let mut entries: Vec<(&String, &Value)> = reducers.iter().collect();
    entries.sort_by_key(|(_, reducer)| match reducer["type"].as_str() {
        Some("results") => 0,
        Some("groups") => 1,
        _ => 2,
    });
    let Some((key, reducer)) = entries.into_iter().find(|(_, r)| matches!(r["type"].as_str(), Some("results" | "groups"))) else {
        return parsed;
    };
    parsed.reducer = key.clone();
    parsed.limit = response["compiledRequest"]["loader"]["reducers"][key.as_str()]["limit"].as_u64().unwrap_or(0) as u32;
    if reducer["type"] == "results" {
        parsed.rows = ids(&reducer["blockIds"]);
        parsed.has_more = reducer["hasMore"].as_bool().unwrap_or(false);
        return parsed;
    }
    parsed.grouped = true;
    parsed.has_more = reducer["hasMore"].as_bool().unwrap_or(false);
    let blocks = &reducer["blockResults"];
    let counts = &reducer["aggregationResults"];
    let aggregations = &reducer["propertyAggregationResults"];
    for result in reducer["results"].as_array().into_iter().flatten() {
        let value = result["value"].clone();
        let mut group_key = super::group_key(&value);
        // Unknown key shapes: fall back to the block result whose key names the same value.
        if blocks.get(&group_key).is_none() && counts.get(&group_key).is_none() {
            if let Some(found) = fallback_key(blocks, &value).or_else(|| fallback_key(counts, &value)) {
                group_key = found;
            }
        }
        let block = &blocks[group_key.as_str()];
        let rows = ids(&block["blockIds"]);
        let count = counts[group_key.as_str()]["aggregationResult"]["value"].as_f64();
        parsed.rows.extend(rows.iter().filter(|id| !parsed.rows.contains(id)).cloned().collect::<Vec<_>>());
        parsed.groups.push(DbGroup {
            key: group_key.clone(),
            visible: result["visible"].as_bool().unwrap_or(true),
            has_more: block["hasMore"].as_bool().unwrap_or(false),
            count,
            aggregations: aggregations[group_key.as_str()].clone(),
            value,
            rows,
        });
    }
    parsed
}

fn ids(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_owned)).collect()
}

fn fallback_key(map: &Value, value: &Value) -> Option<String> {
    let map = map.as_object()?;
    let kind = value["type"].as_str().unwrap_or_default();
    let detail = match &value["value"] {
        Value::Null => "uncategorized".to_owned(),
        Value::String(text) => text.clone(),
        Value::Object(inner) => inner
            .get("option")
            .or_else(|| inner.get("value"))
            .map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))
            .unwrap_or_default(),
        other => other.to_string(),
    };
    map.keys().find(|key| key.starts_with(&format!("{kind}:")) && key.ends_with(&detail)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(view: &str) -> Value {
        let all: Value = serde_json::from_str(include_str!("fixtures/project_tracker_queries.json")).unwrap();
        all[view].clone()
    }

    #[test]
    fn plain_results_of_every_list_reducer() {
        for (view, reducer, count) in [
            ("v-table", "collection_group_results", 10),
            ("v-gallery", "collection_group_results", 10),
            ("v-calendar", "calendar_results", 6),
            ("v-timeline", "timeline_results", 10),
            ("v-feed", "feed_results", 10),
            ("v-form_editor", "form_editor_results", 1),
        ] {
            let parsed = parse(&fixture(view));
            assert_eq!(parsed.reducer, reducer, "{view}");
            assert_eq!(parsed.rows.len(), count, "{view}");
            assert!(!parsed.grouped, "{view}");
        }
        assert_eq!(parse(&fixture("v-calendar")).limit, 5000);
        assert_eq!(parse(&fixture("v-feed")).limit, 10);
    }

    #[test]
    fn board_columns_by_status_and_select() {
        let parsed = parse(&fixture("v-board"));
        assert!(parsed.grouped);
        assert_eq!(parsed.reducer, "board_columns");
        let keys: Vec<_> = parsed.groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["status:by_option-Not started", "status:by_option-In progress", "status:by_option-Done"]);
        assert_eq!(parsed.groups.iter().map(|g| g.rows.len()).collect::<Vec<_>>(), [5, 3, 2]);
        assert_eq!(parsed.groups[0].count, Some(5.0));
        assert_eq!(parsed.rows.len(), 10);

        let parsed = parse(&fixture("v-board-priority"));
        let keys: Vec<_> = parsed.groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["select:High", "select:Low", "select:Medium", "select:uncategorized"]);
        assert_eq!(parsed.groups[3].rows.len(), 3);
    }

    #[test]
    fn grouped_table_and_chart() {
        let parsed = parse(&fixture("v-table-grouped"));
        assert_eq!(parsed.reducer, "table_groups");
        assert_eq!(parsed.groups.len(), 3);
        assert_eq!(parsed.groups[0].aggregations["est~"]["value"], json!(19));
        let chart = parse(&fixture("v-chart"));
        assert_eq!(chart.reducer, "grouped_chart_results");
        assert_eq!(chart.groups.iter().map(|g| g.count).collect::<Vec<_>>(), [Some(5.0), Some(3.0), Some(2.0)]);
        assert!(chart.rows.is_empty(), "charts only count");
    }

    #[test]
    fn unknown_group_keys_fall_back_to_a_matching_block_result() {
        let response = json!({"result": {"reducerResults": {"board_columns": {"type": "groups",
            "results": [{"value": {"type": "date", "value": {"range": "week", "value": "2026-12-14"}}}],
            "blockResults": {"date:week-2026-12-14": {"blockIds": ["a"]}}}}}});
        let parsed = parse(&response);
        assert_eq!(parsed.groups[0].rows, ["a"]);
    }

    #[test]
    fn errors_and_empty_answers_parse_to_nothing() {
        assert_eq!(parse(&json!({})), Parsed::default());
        assert_eq!(parse(&json!({"result": {"reducerResults": {}}})), Parsed::default());
    }
}
