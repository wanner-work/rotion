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
