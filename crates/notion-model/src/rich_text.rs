use std::ops::Range;

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Code,
    Link(String),
    Color(String),
    Page { id: String, space_id: Option<String> },
    User(String),
    Date(Value),
    Equation(String),
    Unknown(Value),
}

impl Mark {
    pub fn from_wire(value: &Value) -> Self {
        let argument = value[1].as_str();
        match (value[0].as_str(), argument) {
            (Some("b"), _) => Self::Bold,
            (Some("i"), _) => Self::Italic,
            (Some("_"), _) => Self::Underline,
            (Some("s"), _) => Self::Strikethrough,
            (Some("c"), _) => Self::Code,
            (Some("a"), Some(url)) => Self::Link(url.into()),
            (Some("h"), Some(color)) => Self::Color(color.into()),
            (Some("p"), Some(id)) => Self::Page { id: id.into(), space_id: value[2].as_str().map(str::to_owned) },
            (Some("u"), Some(id)) => Self::User(id.into()),
            (Some("d"), _) if value[1].is_object() => Self::Date(value[1].clone()),
            (Some("e"), Some(equation)) => Self::Equation(equation.into()),
            _ => Self::Unknown(value.clone()),
        }
    }

    pub fn to_wire(&self) -> Value {
        match self {
            Self::Bold => json!(["b"]),
            Self::Italic => json!(["i"]),
            Self::Underline => json!(["_"]),
            Self::Strikethrough => json!(["s"]),
            Self::Code => json!(["c"]),
            Self::Link(url) => json!(["a", url]),
            Self::Color(color) => json!(["h", color]),
            Self::Page { id, space_id: Some(space_id) } => json!(["p", id, space_id]),
            Self::Page { id, space_id: None } => json!(["p", id]),
            Self::User(id) => json!(["u", id]),
            Self::Date(date) => json!(["d", date]),
            Self::Equation(equation) => json!(["e", equation]),
            Self::Unknown(value) => value.clone(),
        }
    }

    pub fn is_mention(&self) -> bool {
        matches!(self, Self::Page { .. } | Self::User(_) | Self::Date(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub marks: Vec<Mark>,
}

impl Segment {
    pub fn to_wire(&self) -> Value {
        if self.marks.is_empty() {
            json!([self.text])
        } else {
            json!([self.text, self.marks.iter().map(Mark::to_wire).collect::<Vec<_>>()])
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub mark: Mark,
}

pub fn parse_segments(title: &Value) -> Vec<Segment> {
    title.as_array().into_iter().flatten().filter_map(|segment| {
        Some(Segment {
            text: segment[0].as_str()?.into(),
            marks: segment[1].as_array().into_iter().flatten().map(Mark::from_wire).collect(),
        })
    }).collect()
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

fn date_part(date: &str) -> String {
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return date.to_owned();
    };
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<i32>(),
        month.parse::<usize>(),
        day.parse::<u32>(),
    ) else {
        return date.to_owned();
    };
    let Some(name) = month.checked_sub(1).and_then(|index| MONTHS.get(index)) else {
        return date.to_owned();
    };
    if !(1..=31).contains(&day) {
        return date.to_owned();
    }
    format!("{name} {day}, {year}")
}

fn time_part(raw: &str) -> String {
    let mut parts = raw.split(':');
    let (Some(hour), Some(minute)) = (parts.next(), parts.next()) else {
        return raw.to_owned();
    };
    let (Ok(hour), Ok(minute)) = (hour.parse::<u32>(), minute.parse::<u32>()) else {
        return raw.to_owned();
    };
    if hour > 23 || minute > 59 {
        return raw.to_owned();
    }
    let suffix = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour}:{minute:02} {suffix}")
}

/// Notion's inline date mention text (without the leading `@`): month names, optional
/// 12-hour time, a range with an arrow and an alarm indicator when a reminder is set.
pub fn format_date_mention(value: &Value) -> String {
    let Some(start) = value["start_date"].as_str().filter(|date| !date.is_empty()) else {
        return String::new();
    };
    let mut result = date_part(start);
    if let Some(time) = value["start_time"].as_str().filter(|time| !time.is_empty()) {
        result.push(' ');
        result.push_str(&time_part(time));
    }
    if let Some(end) = value["end_date"].as_str().filter(|date| !date.is_empty()) {
        result.push_str(" → ");
        result.push_str(&date_part(end));
        if let Some(time) = value["end_time"].as_str().filter(|time| !time.is_empty()) {
            result.push(' ');
            result.push_str(&time_part(time));
        }
    }
    let reminder = ["reminder", "reminders"]
        .into_iter()
        .filter_map(|key| value.get(key))
        .any(|reminder| {
            !matches!(reminder, Value::Null | Value::Bool(false))
                && reminder.as_str() != Some("")
                && reminder.as_array().is_none_or(|items| !items.is_empty())
        });
    if reminder {
        result.push_str(" ⏰");
    }
    result
}
