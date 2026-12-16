//! Database property values: relations, formulas and rollups computed from the
//! record map. Notion stores formula/rollup results only as expressions in the
//! collection schema, so the client evaluates them from the row records.

use super::Cell;
use crate::state::AppState;
use crate::tabs::Location;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use notion_model::RecordMap;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum FormulaValue {
    Empty,
    Number(f64),
    Bool(bool),
    Text(String),
    Date(DateValue),
    List(Vec<FormulaValue>),
    Page(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DateValue {
    start: NaiveDateTime,
    has_time: bool,
    end: Option<NaiveDateTime>,
    end_has_time: bool,
}

impl DateValue {
    fn from_annotation(value: &Value) -> Option<Self> {
        let start_date = value["start_date"].as_str().filter(|s| !s.is_empty())?;
        let start_date = NaiveDate::parse_from_str(start_date, "%Y-%m-%d").ok()?;
        let start_time = value["start_time"].as_str().and_then(parse_time);
        let has_time = start_time.is_some();
        let start = start_time
            .map(|t| start_date.and_time(t))
            .unwrap_or_else(|| start_date.and_hms_opt(0, 0, 0).unwrap());
        let end_date = value["end_date"]
            .as_str()
            .filter(|s| !s.is_empty())
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        let end_time = value["end_time"].as_str().and_then(parse_time);
        let end = end_date.map(|date| {
            end_time
                .map(|t| date.and_time(t))
                .unwrap_or_else(|| date.and_hms_opt(0, 0, 0).unwrap())
        });
        Some(Self { start, has_time, end, end_has_time: end_time.is_some() })
    }

    fn annotation(&self) -> Value {
        let mut value = json!({
            "start_date": self.start.date().format("%Y-%m-%d").to_string(),
        });
        if self.has_time {
            value["start_time"] = json!(self.start.time().format("%H:%M").to_string());
        }
        if let Some(end) = self.end {
            value["end_date"] = json!(end.date().format("%Y-%m-%d").to_string());
            if self.end_has_time {
                value["end_time"] = json!(end.time().format("%H:%M").to_string());
            }
        }
        value
    }

    fn display(&self) -> String {
        super::properties::format_date(&self.annotation())
    }

    fn start_only(&self) -> Self {
        Self { start: self.start, has_time: self.has_time, end: None, end_has_time: false }
    }

    fn end_only(&self) -> Self {
        let start = self.end.unwrap_or(self.start);
        Self { start, has_time: self.end.map(|_| self.end_has_time).unwrap_or(self.has_time), end: None, end_has_time: false }
    }

    fn shift(&self, months: i64, duration: Duration, sub_day: bool) -> Option<Self> {
        let shift_dt = |dt: NaiveDateTime| -> Option<NaiveDateTime> {
            let date = shift_months(dt.date(), months)?;
            let time = dt.time();
            let shifted = date.and_time(time) + duration;
            Some(shifted)
        };
        let start = shift_dt(self.start)?;
        let end = match self.end {
            Some(end) => Some(shift_dt(end)?),
            None => None,
        };
        Some(Self {
            start,
            has_time: self.has_time || (sub_day && !duration.is_zero()),
            end,
            end_has_time: self.end_has_time || (sub_day && !duration.is_zero()),
        })
    }
}

fn parse_time(raw: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(raw, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(raw, "%H:%M:%S"))
        .ok()
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 { 29 } else { 28 }
        }
        _ => 30,
    }
}

fn shift_months(date: NaiveDate, months: i64) -> Option<NaiveDate> {
    let total = date.year() as i64 * 12 + date.month0() as i64 + months;
    let year = total.div_euclid(12) as i32;
    let month = total.rem_euclid(12) as u32 + 1;
    let day = date.day().min(days_in_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day)
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Prop(String, Option<String>),
    LParen,
    RParen,
    Comma,
    Dot,
    LBracket,
    RBracket,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Eof,
}

enum Atom {
    Ch(char),
    Prop(String, Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Lit(FormulaValue),
    Prop(String, Option<String>),
    Name(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Member(Box<Expr>, String),
    Method(Box<Expr>, String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum UnOp {
    Neg,
    Pos,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}

fn atoms_from_code(code: &[Value]) -> Vec<Atom> {
    let mut atoms = Vec::new();
    for segment in code {
        if let Some(segment) = segment.as_array() {
            let marks = segment.get(1).and_then(Value::as_array);
            if let Some(mark) = marks.and_then(|marks| marks.iter().find(|mark| mark[0].as_str() == Some("fpp"))) {
                let property = mark[1]["property"].as_str().unwrap_or_default().to_owned();
                let collection = mark[1]["collection"]["id"]
                    .as_str()
                    .or_else(|| mark[1]["collection_id"].as_str())
                    .map(str::to_owned);
                if !property.is_empty() {
                    atoms.push(Atom::Prop(property, collection));
                }
                continue;
            }
            if let Some(text) = segment.first().and_then(Value::as_str) {
                atoms.extend(text.chars().map(Atom::Ch));
            }
        } else if let Some(text) = segment.as_str() {
            atoms.extend(text.chars().map(Atom::Ch));
        }
    }
    atoms
}

fn atoms_from_text(text: &str) -> Vec<Atom> {
    text.chars().map(Atom::Ch).collect()
}

fn tokenize(atoms: Vec<Atom>) -> Result<Vec<Tok>, ()> {
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < atoms.len() {
        match &atoms[index] {
            Atom::Prop(property, collection) => {
                tokens.push(Tok::Prop(property.clone(), collection.clone()));
                index += 1;
            }
            Atom::Ch(c) => {
                let c = *c;
                if c.is_whitespace() {
                    index += 1;
                    continue;
                }
                if c == '"' || c == '\'' {
                    let quote = c;
                    index += 1;
                    let mut text = String::new();
                    let mut closed = false;
                    while index < atoms.len() {
                        match &atoms[index] {
                            Atom::Ch(ch) => {
                                let ch = *ch;
                                index += 1;
                                if ch == quote {
                                    closed = true;
                                    break;
                                }
                                if ch == '\\' {
                                    if index < atoms.len()
                                        && let Atom::Ch(next) = &atoms[index]
                                    {
                                        let escaped = match *next {
                                            'n' => '\n',
                                            't' => '\t',
                                            'r' => '\r',
                                            other => other,
                                        };
                                        text.push(escaped);
                                        index += 1;
                                    }
                                } else {
                                    text.push(ch);
                                }
                            }
                            Atom::Prop(property, _) => {
                                text.push_str(property);
                                index += 1;
                            }
                        }
                    }
                    if !closed {
                        return Err(());
                    }
                    tokens.push(Tok::Str(text));
                    continue;
                }
                if c.is_ascii_digit() || (c == '.' && matches!(atoms.get(index + 1), Some(Atom::Ch(d)) if d.is_ascii_digit())) {
                    let start = index;
                    let mut text = String::new();
                    let mut seen_dot = false;
                    let mut seen_exp = false;
                    while index < atoms.len() {
                        let Some(Atom::Ch(ch)) = atoms.get(index) else { break };
                        let ch = *ch;
                        if ch.is_ascii_digit() {
                            text.push(ch);
                            index += 1;
                        } else if ch == '.' && !seen_dot && !seen_exp {
                            seen_dot = true;
                            text.push(ch);
                            index += 1;
                        } else if (ch == 'e' || ch == 'E') && !seen_exp {
                            seen_exp = true;
                            text.push(ch);
                            index += 1;
                            if let Some(Atom::Ch(sign)) = atoms.get(index)
                                && (*sign == '+' || *sign == '-')
                            {
                                text.push(*sign);
                                index += 1;
                            }
                        } else {
                            break;
                        }
                    }
                    if index == start || text.is_empty() {
                        return Err(());
                    }
                    let number = text.parse::<f64>().map_err(|_| ())?;
                    tokens.push(Tok::Num(number));
                    continue;
                }
                if c.is_alphabetic() || c == '_' {
                    let mut text = String::new();
                    while index < atoms.len() {
                        let Some(Atom::Ch(ch)) = atoms.get(index) else { break };
                        if ch.is_alphanumeric() || *ch == '_' {
                            text.push(*ch);
                            index += 1;
                        } else {
                            break;
                        }
                    }
                    tokens.push(Tok::Ident(text));
                    continue;
                }
                let next = atoms.get(index + 1).and_then(|atom| match atom {
                    Atom::Ch(ch) => Some(*ch),
                    _ => None,
                });
                let token = match (c, next) {
                    ('=', Some('=')) => { index += 2; Tok::Eq }
                    ('!', Some('=')) => { index += 2; Tok::Ne }
                    ('<', Some('>')) => { index += 2; Tok::Ne }
                    ('<', Some('=')) => { index += 2; Tok::Le }
                    ('>', Some('=')) => { index += 2; Tok::Ge }
                    ('=', _) => { index += 1; Tok::Eq }
                    ('!', _) => { index += 1; Tok::Ident("not".into()) }
                    ('<', _) => { index += 1; Tok::Lt }
                    ('>', _) => { index += 1; Tok::Gt }
                    ('+', _) => { index += 1; Tok::Plus }
                    ('-', _) => { index += 1; Tok::Minus }
                    ('*', _) => { index += 1; Tok::Star }
                    ('/', _) => { index += 1; Tok::Slash }
                    ('%', _) => { index += 1; Tok::Percent }
                    ('(', _) => { index += 1; Tok::LParen }
                    (')', _) => { index += 1; Tok::RParen }
                    (',', _) => { index += 1; Tok::Comma }
                    ('.', _) => { index += 1; Tok::Dot }
                    ('[', _) => { index += 1; Tok::LBracket }
                    (']', _) => { index += 1; Tok::RBracket }
                    _ => return Err(()),
                };
                tokens.push(token);
            }
        }
    }
    tokens.push(Tok::Eof);
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Tok>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Tok {
        self.tokens.get(self.pos).unwrap_or(&Tok::Eof)
    }

    fn peek_at(&self, offset: usize) -> &Tok {
        self.tokens.get(self.pos + offset).unwrap_or(&Tok::Eof)
    }

    fn bump(&mut self) -> Tok {
        let token = self.peek().clone();
        if !matches!(token, Tok::Eof) {
            self.pos += 1;
        }
        token
    }

    fn expect(&mut self, expected: &Tok) -> Result<(), ()> {
        if self.peek() == expected {
            self.bump();
            Ok(())
        } else {
            Err(())
        }
    }

    fn parse(mut self) -> Result<Expr, ()> {
        let expr = self.parse_or()?;
        if matches!(self.peek(), Tok::Eof) { Ok(expr) } else { Err(()) }
    }

    fn parse_or(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Tok::Ident(word) if word.eq_ignore_ascii_case("or")) {
            self.bump();
            let right = self.parse_and()?;
            left = Expr::Binary(BinOp::Or, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_equality()?;
        while matches!(self.peek(), Tok::Ident(word) if word.eq_ignore_ascii_case("and")) {
            self.bump();
            let right = self.parse_equality()?;
            left = Expr::Binary(BinOp::And, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_comparison()?;
        loop {
            let op = match self.peek() {
                Tok::Eq => BinOp::Eq,
                Tok::Ne => BinOp::Ne,
                _ => break,
            };
            self.bump();
            let right = self.parse_comparison()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek() {
                Tok::Lt => BinOp::Lt,
                Tok::Gt => BinOp::Gt,
                Tok::Le => BinOp::Le,
                Tok::Ge => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let right = self.parse_additive()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let right = self.parse_multiplicative()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, ()> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            self.bump();
            let right = self.parse_unary()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ()> {
        match self.peek() {
            Tok::Minus => {
                self.bump();
                Ok(Expr::Unary(UnOp::Neg, Box::new(self.parse_unary()?)))
            }
            Tok::Plus => {
                self.bump();
                Ok(Expr::Unary(UnOp::Pos, Box::new(self.parse_unary()?)))
            }
            Tok::Ident(word) if word.eq_ignore_ascii_case("not") && !matches!(self.peek_at(1), Tok::LParen) => {
                self.bump();
                Ok(Expr::Unary(UnOp::Not, Box::new(self.parse_unary()?)))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, ()> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                Tok::Dot => {
                    self.bump();
                    let name = match self.bump() {
                        Tok::Ident(name) => name,
                        _ => return Err(()),
                    };
                    if matches!(self.peek(), Tok::LParen) {
                        let args = self.parse_args()?;
                        expr = Expr::Method(Box::new(expr), name, args);
                    } else {
                        expr = Expr::Member(Box::new(expr), name);
                    }
                }
                Tok::LBracket => {
                    self.bump();
                    let index = self.parse_or()?;
                    self.expect(&Tok::RBracket)?;
                    expr = Expr::Index(Box::new(expr), Box::new(index));
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_args(&mut self) -> Result<Vec<Expr>, ()> {
        self.expect(&Tok::LParen)?;
        let mut args = Vec::new();
        if matches!(self.peek(), Tok::RParen) {
            self.bump();
            return Ok(args);
        }
        loop {
            args.push(self.parse_or()?);
            match self.peek() {
                Tok::Comma => {
                    self.bump();
                }
                Tok::RParen => {
                    self.bump();
                    break;
                }
                _ => return Err(()),
            }
        }
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<Expr, ()> {
        match self.bump() {
            Tok::Num(number) => Ok(Expr::Lit(FormulaValue::Number(number))),
            Tok::Str(text) => Ok(Expr::Lit(FormulaValue::Text(text))),
            Tok::Prop(property, collection) => Ok(Expr::Prop(property, collection)),
            Tok::Ident(name) => {
                if matches!(self.peek(), Tok::LParen) && !matches!(name.as_str(), "current") {
                    let args = self.parse_args()?;
                    Ok(Expr::Call(name, args))
                } else {
                    match name.to_ascii_lowercase().as_str() {
                        "true" => Ok(Expr::Lit(FormulaValue::Bool(true))),
                        "false" => Ok(Expr::Lit(FormulaValue::Bool(false))),
                        "null" | "none" => Ok(Expr::Lit(FormulaValue::Empty)),
                        _ => Ok(Expr::Name(name)),
                    }
                }
            }
            Tok::LParen => {
                let expr = self.parse_or()?;
                self.expect(&Tok::RParen)?;
                Ok(expr)
            }
            _ => Err(()),
        }
    }
}

fn parse_formula(spec: &Value) -> Option<Expr> {
    let tokens = if let Some(code) = spec["formula2"]["code"].as_array() {
        tokenize(atoms_from_code(code)).ok()?
    } else if let Some(code) = spec["formula"]["code"].as_array() {
        tokenize(atoms_from_code(code)).ok()?
    } else if let Some(expression) = spec["formula"]["expression"]
        .as_str()
        .or_else(|| spec["formula2"]["expression"].as_str())
        .or_else(|| spec["formula"].as_str())
    {
        tokenize(atoms_from_text(expression)).ok()?
    } else {
        return None;
    };
    Parser::new(tokens).parse().ok()
}

struct Evaluator<'a> {
    records: &'a RecordMap,
    current_row: String,
    stack: Vec<(String, String)>,
    env: Vec<(String, FormulaValue)>,
    depth: usize,
}

impl<'a> Evaluator<'a> {
    fn new(records: &'a RecordMap, row_id: &str) -> Self {
        Self {
            records,
            current_row: row_id.to_owned(),
            stack: Vec::new(),
            env: Vec::new(),
            depth: 0,
        }
    }

    fn eval_formula_property(&mut self, row_id: &str, property_id: &str, spec: &Value) -> FormulaValue {
        let key = (row_id.to_owned(), property_id.to_owned());
        if self.depth > 24 || self.stack.contains(&key) {
            return FormulaValue::Empty;
        }
        let Some(expr) = parse_formula(spec) else {
            return FormulaValue::Empty;
        };
        let previous = std::mem::replace(&mut self.current_row, row_id.to_owned());
        self.stack.push(key);
        self.depth += 1;
        let value = self.eval_expr(&expr);
        self.depth -= 1;
        self.stack.pop();
        self.current_row = previous;
        value
    }

    fn eval_rollup_property(&mut self, row_id: &str, spec: &Value) -> FormulaValue {
        let key = (row_id.to_owned(), format!("rollup:{}", spec["relation_property"].as_str().unwrap_or_default()));
        if self.depth > 24 || self.stack.contains(&key) {
            return FormulaValue::Empty;
        }
        let relation_property = spec["relation_property"].as_str().unwrap_or_default();
        let ids = relation_ids(self.records, row_id, relation_property);
        let aggregation = spec["aggregation"].as_str().unwrap_or_default().to_ascii_lowercase();
        if matches!(aggregation.as_str(), "count" | "count_all") {
            return FormulaValue::Number(ids.len() as f64);
        }
        let target_property = spec["target_property"].as_str().unwrap_or_default();
        let target_type = spec["target_property_type"].as_str();
        let mut values = Vec::with_capacity(ids.len());
        for id in &ids {
            if self.records.get("block", id).is_none() {
                return FormulaValue::Empty;
            }
            self.stack.push(key.clone());
            self.depth += 1;
            let value = self.read_property(id, target_property, target_type);
            self.depth -= 1;
            self.stack.pop();
            values.push(value);
        }
        self.aggregate_rollup(&aggregation, &values)
    }

    fn aggregate_rollup(&mut self, aggregation: &str, values: &[FormulaValue]) -> FormulaValue {
        let non_empty: Vec<&FormulaValue> = values.iter().filter(|value| !is_empty(value)).collect();
        let numbers: Vec<f64> = values.iter().filter_map(|value| match value {
            FormulaValue::Empty => None,
            other => Some(as_number(other)),
        }).collect();
        match aggregation {
            "count_values" => FormulaValue::Number(non_empty.len() as f64),
            "count_unique" | "unique" => {
                let mut seen = HashSet::new();
                for value in &non_empty {
                    seen.insert(as_text(value));
                }
                FormulaValue::Number(seen.len() as f64)
            }
            "empty" => FormulaValue::Number(values.iter().filter(|value| is_empty(value)).count() as f64),
            "not_empty" => FormulaValue::Number(non_empty.len() as f64),
            "percent_empty" => {
                let count = values.iter().filter(|value| is_empty(value)).count() as f64;
                FormulaValue::Number(if values.is_empty() { 0.0 } else { count / values.len() as f64 * 100.0 })
            }
            "percent_not_empty" => {
                FormulaValue::Number(if values.is_empty() { 0.0 } else { non_empty.len() as f64 / values.len() as f64 * 100.0 })
            }
            "checked" => FormulaValue::Number(values.iter().filter(|value| matches!(value, FormulaValue::Bool(true))).count() as f64),
            "unchecked" => FormulaValue::Number(values.iter().filter(|value| !matches!(value, FormulaValue::Bool(true))).count() as f64),
            "percent_checked" => {
                let count = values.iter().filter(|value| matches!(value, FormulaValue::Bool(true))).count() as f64;
                FormulaValue::Number(if values.is_empty() { 0.0 } else { count / values.len() as f64 * 100.0 })
            }
            "percent_unchecked" => {
                let count = values.iter().filter(|value| !matches!(value, FormulaValue::Bool(true))).count() as f64;
                FormulaValue::Number(if values.is_empty() { 0.0 } else { count / values.len() as f64 * 100.0 })
            }
            "sum" => FormulaValue::Number(numbers.iter().sum()),
            "average" => FormulaValue::Number(if numbers.is_empty() { 0.0 } else { numbers.iter().sum::<f64>() / numbers.len() as f64 }),
            "min" => min_max_rollup(values, true),
            "max" => min_max_rollup(values, false),
            "median" => {
                if numbers.is_empty() {
                    FormulaValue::Number(0.0)
                } else {
                    let mut sorted = numbers;
                    sorted.sort_by(|a, b| a.total_cmp(b));
                    let mid = sorted.len() / 2;
                    let value = if sorted.len() % 2 == 1 { sorted[mid] } else { (sorted[mid - 1] + sorted[mid]) / 2.0 };
                    FormulaValue::Number(value)
                }
            }
            "range" => {
                if numbers.is_empty() {
                    FormulaValue::Number(0.0)
                } else {
                    let min = numbers.iter().copied().fold(f64::INFINITY, f64::min);
                    let max = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    FormulaValue::Number(max - min)
                }
            }
            "earliest_date" | "latest_date" => {
                let dates: Vec<DateValue> = values.iter().filter_map(|value| match value {
                    FormulaValue::Date(date) => Some(date.clone()),
                    _ => None,
                }).collect();
                let chosen = if aggregation == "earliest_date" {
                    dates.into_iter().min_by_key(|date| date.start)
                } else {
                    dates.into_iter().max_by_key(|date| date.start)
                };
                chosen.map(FormulaValue::Date).unwrap_or(FormulaValue::Empty)
            }
            "date_range" => {
                let dates: Vec<DateValue> = values.iter().filter_map(|value| match value {
                    FormulaValue::Date(date) => Some(date.clone()),
                    _ => None,
                }).collect();
                let earliest = dates.iter().map(|date| date.start).min();
                let latest = dates.iter().map(|date| date.end.unwrap_or(date.start)).max();
                match (earliest, latest) {
                    (Some(start), Some(end)) => Some(FormulaValue::Date(DateValue {
                        start,
                        has_time: false,
                        end: (end > start).then_some(end),
                        end_has_time: false,
                    })).unwrap_or(FormulaValue::Empty),
                    _ => FormulaValue::Empty,
                }
            }
            "show_original" => FormulaValue::List(values.to_vec()),
            "show_unique" => {
                let mut seen = HashSet::new();
                let mut unique = Vec::new();
                for value in values {
                    if seen.insert(as_text(value)) {
                        unique.push(value.clone());
                    }
                }
                FormulaValue::List(unique)
            }
            _ => FormulaValue::Empty,
        }
    }

    fn read_property(&mut self, row_id: &str, property_id: &str, fallback_type: Option<&str>) -> FormulaValue {
        let key = (row_id.to_owned(), property_id.to_owned());
        if self.depth > 24 || self.stack.contains(&key) {
            return FormulaValue::Empty;
        }
        let Some(_row) = self.records.get("block", row_id) else {
            return FormulaValue::Empty;
        };
        let collection_id = self.records.get("block", row_id).and_then(|row| row.value["parent_id"].as_str()).map(str::to_owned);
        let spec = collection_id
            .as_deref()
            .and_then(|collection| self.records.get("collection", collection))
            .and_then(|collection| collection.value["schema"].get(property_id))
            .cloned();
        let property_type = spec
            .as_ref()
            .and_then(|spec| spec["type"].as_str())
            .or_else(|| if property_id == "title" { Some("title") } else { None })
            .or(fallback_type)
            .unwrap_or("text")
            .to_owned();
        match property_type.as_str() {
            "formula" => {
                let Some(spec) = spec else { return FormulaValue::Empty };
                self.eval_formula_property(row_id, property_id, &spec)
            }
            "rollup" => {
                let Some(spec) = spec else { return FormulaValue::Empty };
                self.eval_rollup_property(row_id, &spec)
            }
            "title" => FormulaValue::Text(self.records.display_title(row_id)),
            "text" | "email" | "phone_number" | "url" => {
                let text = property_segments(self.records, row_id, property_id).map(|segments| plain_text(&segments)).unwrap_or_default();
                if text.is_empty() { FormulaValue::Empty } else { FormulaValue::Text(text) }
            }
            "number" => {
                let text = property_segments(self.records, row_id, property_id).map(|segments| plain_text(&segments)).unwrap_or_default();
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    FormulaValue::Empty
                } else {
                    trimmed.parse::<f64>().map(FormulaValue::Number).unwrap_or(FormulaValue::Empty)
                }
            }
            "checkbox" => {
                let checked = property_segments(self.records, row_id, property_id)
                    .is_some_and(|segments| segments.iter().any(|segment| segment[0].as_str() == Some("Yes")));
                FormulaValue::Bool(checked)
            }
            "select" | "status" => {
                let segments = property_segments(self.records, row_id, property_id);
                let raw = segments
                    .as_ref()
                    .and_then(|segments| segments.iter().filter_map(|segment| segment[0].as_str()).next())
                    .unwrap_or_default()
                    .to_owned();
                let raw = if raw.is_empty() && property_type == "status" {
                    spec.as_ref().and_then(|spec| spec["defaultOption"].as_str()).unwrap_or_default().to_owned()
                } else {
                    raw
                };
                if raw.is_empty() {
                    FormulaValue::Empty
                } else {
                    FormulaValue::Text(option_label_from_spec(&raw, spec.as_ref()))
                }
            }
            "multi_select" => {
                let segments = property_segments(self.records, row_id, property_id);
                let values = segments
                    .into_iter()
                    .flatten()
                    .filter_map(|segment| segment[0].as_str().map(str::to_owned))
                    .flat_map(|raw| raw.split(',').map(str::to_owned).collect::<Vec<_>>())
                    .map(|raw| raw.trim().to_owned())
                    .filter(|raw| !raw.is_empty())
                    .map(|raw| FormulaValue::Text(option_label_from_spec(&raw, spec.as_ref())))
                    .collect();
                FormulaValue::List(values)
            }
            "date" => {
                let date = property_annotations(self.records, row_id, property_id)
                    .find(|annotation| annotation[0].as_str() == Some("d"))
                    .and_then(|annotation| DateValue::from_annotation(&annotation[1]));
                date.map(FormulaValue::Date).unwrap_or(FormulaValue::Empty)
            }
            "created_time" | "last_edited_time" => {
                let ms = self.records.get("block", row_id).and_then(|row| row.value[property_type.as_str()].as_i64());
                ms.and_then(timestamp_date_value).map(FormulaValue::Date).unwrap_or(FormulaValue::Empty)
            }
            "created_by" | "last_edited_by" => {
                let user_id = self.records.get("block", row_id).and_then(|row| row.value[format!("{property_type}_id")].as_str());
                user_id
                    .and_then(|id| user_name(self.records, id))
                    .map(FormulaValue::Text)
                    .unwrap_or(FormulaValue::Empty)
            }
            "relation" => {
                let ids = relation_ids(self.records, row_id, property_id);
                FormulaValue::List(ids.into_iter().map(FormulaValue::Page).collect())
            }
            "person" => {
                let people = property_annotations(self.records, row_id, property_id)
                    .filter(|annotation| annotation[0].as_str() == Some("u"))
                    .filter_map(|annotation| annotation[1].as_str())
                    .filter_map(|id| user_name(self.records, id))
                    .map(FormulaValue::Text)
                    .collect();
                FormulaValue::List(people)
            }
            "files" => {
                let names = property_segments(self.records, row_id, property_id)
                    .into_iter()
                    .flatten()
                    .filter_map(|segment| segment[0].as_str().map(str::to_owned))
                    .filter(|text| text != "," && !text.is_empty())
                    .map(FormulaValue::Text)
                    .collect();
                FormulaValue::List(names)
            }
            _ => {
                let text = property_segments(self.records, row_id, property_id).map(|segments| plain_text(&segments)).unwrap_or_default();
                if text.is_empty() || text == "‣" { FormulaValue::Empty } else { FormulaValue::Text(text) }
            }
        }
    }

    fn eval_expr(&mut self, expr: &Expr) -> FormulaValue {
        match expr {
            Expr::Lit(value) => value.clone(),
            Expr::Prop(property, _collection) => {
                let row = self.current_row.clone();
                self.read_property(&row, property, None)
            }
            Expr::Name(name) => {
                if name.eq_ignore_ascii_case("current") {
                    return self.lookup_env("current").unwrap_or(FormulaValue::Empty);
                }
                let row = self.current_row.clone();
                if let Some(property_id) = self.property_id_by_name(&row, name) {
                    self.read_property(&row, &property_id, None)
                } else {
                    self.lookup_env(name).unwrap_or(FormulaValue::Empty)
                }
            }
            Expr::Unary(op, inner) => {
                let value = self.eval_expr(inner);
                match op {
                    UnOp::Neg => FormulaValue::Number(-as_number(&value)),
                    UnOp::Pos => FormulaValue::Number(as_number(&value)),
                    UnOp::Not => FormulaValue::Bool(!truthy(&value)),
                }
            }
            Expr::Binary(op, left, right) => {
                if *op == BinOp::And {
                    let left_value = self.eval_expr(left);
                    if !truthy(&left_value) {
                        return FormulaValue::Bool(false);
                    }
                    return FormulaValue::Bool(truthy(&self.eval_expr(right)));
                }
                if *op == BinOp::Or {
                    let left_value = self.eval_expr(left);
                    if truthy(&left_value) {
                        return FormulaValue::Bool(true);
                    }
                    return FormulaValue::Bool(truthy(&self.eval_expr(right)));
                }
                let left_value = self.eval_expr(left);
                let right_value = self.eval_expr(right);
                if *op == BinOp::Add
                    && (matches!(left_value, FormulaValue::Text(_) | FormulaValue::List(_) | FormulaValue::Page(_) | FormulaValue::Date(_))
                        || matches!(right_value, FormulaValue::Text(_) | FormulaValue::List(_) | FormulaValue::Page(_) | FormulaValue::Date(_)))
                {
                    return FormulaValue::Text(format!("{}{}", self.text_of(&left_value), self.text_of(&right_value)));
                }
                binary_value(*op, &left_value, &right_value)
            }
            Expr::Call(name, args) => self.call_function(name, args),
            Expr::Method(object, name, args) => {
                let receiver = self.eval_expr(object);
                self.call_method(receiver, name, args)
            }
            Expr::Member(object, name) => {
                let receiver = self.eval_expr(object);
                match (receiver, name.to_ascii_lowercase().as_str()) {
                    (FormulaValue::List(items), "length") => FormulaValue::Number(items.len() as f64),
                    (FormulaValue::Text(text), "length") => FormulaValue::Number(text.chars().count() as f64),
                    _ => FormulaValue::Empty,
                }
            }
            Expr::Index(object, index) => {
                let receiver = self.eval_expr(object);
                let index = as_number(&self.eval_expr(index)) as i64;
                match receiver {
                    FormulaValue::List(items) => {
                        let index = if index < 0 { items.len() as i64 + index } else { index };
                        if index >= 0 { items.get(index as usize).cloned().unwrap_or(FormulaValue::Empty) } else { FormulaValue::Empty }
                    }
                    _ => FormulaValue::Empty,
                }
            }
        }
    }

    fn lookup_env(&self, name: &str) -> Option<FormulaValue> {
        self.env.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value.clone())
    }

    fn text_of(&self, value: &FormulaValue) -> String {
        match value {
            FormulaValue::Page(id) => page_label(self.records, id).unwrap_or_else(|| id.clone()),
            FormulaValue::List(items) => items
                .iter()
                .map(|item| self.text_of(item))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            other => as_text(other),
        }
    }

    fn format_of(&self, value: &FormulaValue) -> String {
        match value {
            FormulaValue::Number(number) => format_number_grouped(*number),
            FormulaValue::Page(_) | FormulaValue::List(_) => self.text_of(value),
            other => as_text(other),
        }
    }

    fn property_id_by_name(&self, row_id: &str, name: &str) -> Option<String> {
        let collection_id = self.records.get("block", row_id)?.value["parent_id"].as_str()?;
        let schema = self.records.get("collection", collection_id)?.value["schema"].as_object()?;
        if let Some((id, _)) = schema.iter().find(|(_, spec)| spec["name"].as_str() == Some(name)) {
            return Some(id.clone());
        }
        if let Some((id, _)) = schema.iter().find(|(_, spec)| {
            spec["name"].as_str().is_some_and(|property_name| property_name.eq_ignore_ascii_case(name))
        }) {
            return Some(id.clone());
        }
        if name.eq_ignore_ascii_case("title") || name.eq_ignore_ascii_case("name") {
            if let Some((id, _)) = schema.iter().find(|(_, spec)| spec["type"].as_str() == Some("title")) {
                return Some(id.clone());
            }
        }
        None
    }

    fn property_by_name(&mut self, row_id: &str, name: &str) -> FormulaValue {
        if let Some(property_id) = self.property_id_by_name(row_id, name) {
            self.read_property(row_id, &property_id, None)
        } else if name.eq_ignore_ascii_case("title") || name.eq_ignore_ascii_case("name") {
            FormulaValue::Text(self.records.display_title(row_id))
        } else {
            FormulaValue::Empty
        }
    }

    fn with_current<F>(&mut self, value: FormulaValue, f: F) -> FormulaValue
    where
        F: FnOnce(&mut Self) -> FormulaValue,
    {
        self.env.push(("current".into(), value));
        let result = f(self);
        self.env.pop();
        result
    }

    fn call_function(&mut self, name: &str, args: &[Expr]) -> FormulaValue {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "if" => {
                let condition = args.first().map(|arg| self.eval_expr(arg)).unwrap_or(FormulaValue::Empty);
                if truthy(&condition) {
                    args.get(1).map(|arg| self.eval_expr(arg)).unwrap_or(FormulaValue::Empty)
                } else {
                    args.get(2).map(|arg| self.eval_expr(arg)).unwrap_or(FormulaValue::Empty)
                }
            }
            "ifs" => {
                let mut index = 0;
                while index + 1 < args.len() {
                    let condition = self.eval_expr(&args[index]);
                    if truthy(&condition) {
                        return self.eval_expr(&args[index + 1]);
                    }
                    index += 2;
                }
                if index < args.len() { self.eval_expr(&args[index]) } else { FormulaValue::Empty }
            }
            "and" => {
                for arg in args {
                    if !truthy(&self.eval_expr(arg)) {
                        return FormulaValue::Bool(false);
                    }
                }
                FormulaValue::Bool(true)
            }
            "or" => {
                for arg in args {
                    if truthy(&self.eval_expr(arg)) {
                        return FormulaValue::Bool(true);
                    }
                }
                FormulaValue::Bool(false)
            }
            "map" | "filter" => {
                let Some(FormulaValue::List(items)) = args.first().map(|arg| self.eval_expr(arg)) else {
                    return FormulaValue::Empty;
                };
                let Some(body) = args.get(1) else { return FormulaValue::Empty };
                if lower == "map" {
                    FormulaValue::List(items.into_iter().map(|item| {
                        self.with_current(item, |this| this.eval_expr(body))
                    }).collect())
                } else {
                    FormulaValue::List(items.into_iter().filter(|item| {
                        let keep = self.with_current(item.clone(), |this| this.eval_expr(body));
                        truthy(&keep)
                    }).collect())
                }
            }
            "prop" => {
                let Some(name_value) = args.first().map(|arg| self.eval_expr(arg)) else { return FormulaValue::Empty };
                let name = as_text(&name_value);
                let row = match self.lookup_env("current") {
                    Some(FormulaValue::Page(id)) => id,
                    _ => self.current_row.clone(),
                };
                self.property_by_name(&row, &name)
            }
            _ => {
                let values: Vec<FormulaValue> = args.iter().map(|arg| self.eval_expr(arg)).collect();
                self.apply_function(&lower, &values)
            }
        }
    }

    fn apply_function(&mut self, name: &str, args: &[FormulaValue]) -> FormulaValue {
        match name {
            "not" => FormulaValue::Bool(!args.first().map(truthy).unwrap_or(false)),
            "concat" => FormulaValue::Text(args.iter().map(|value| self.text_of(value)).collect::<String>()),
            "format" => FormulaValue::Text(args.first().map(|value| self.format_of(value)).unwrap_or_default()),
            "toNumber" | "tonumber" => FormulaValue::Number(args.first().map(as_number).unwrap_or(0.0)),
            "length" => FormulaValue::Number(args.first().map(|value| match value {
                FormulaValue::Text(text) => text.chars().count() as f64,
                FormulaValue::List(items) => items.len() as f64,
                FormulaValue::Empty => 0.0,
                _ => 1.0,
            }).unwrap_or(0.0)),
            "empty" => FormulaValue::Bool(args.first().map(is_empty).unwrap_or(true)),
            "contains" => {
                let haystack = args.first().cloned().unwrap_or(FormulaValue::Empty);
                let needle = args.get(1).cloned().unwrap_or(FormulaValue::Empty);
                match haystack {
                    FormulaValue::Text(text) => FormulaValue::Bool(text.contains(&as_text(&needle))),
                    FormulaValue::List(items) => FormulaValue::Bool(items.iter().any(|item| values_equal(item, &needle))),
                    _ => FormulaValue::Bool(false),
                }
            }
            "join" => {
                let Some(FormulaValue::List(items)) = args.first().cloned() else {
                    return FormulaValue::Text(args.first().map(as_text).unwrap_or_default());
                };
                let separator = args.get(1).map(as_text).unwrap_or_else(|| ", ".to_owned());
                FormulaValue::Text(items.iter().map(|item| self.text_of(item)).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(&separator))
            }
            "round" | "floor" | "ceil" | "abs" | "sqrt" | "exp" | "ln" | "log10" | "sign" | "mod" | "pow" | "min" | "max" => {
                numeric_function(name, args)
            }
            "dateAdd" | "dateadd" | "dateSubtract" | "datesubtract" => {
                let date = args.first().cloned().unwrap_or(FormulaValue::Empty);
                let amount = args.get(1).map(as_number).unwrap_or(0.0);
                let unit = args.get(2).map(as_text).unwrap_or_default();
                let sign = if name.eq_ignore_ascii_case("dateSubtract") { -1.0 } else { 1.0 };
                apply_date_shift(&date, amount * sign, &unit)
            }
            "dateBetween" | "datebetween" => {
                let first = args.first().cloned().unwrap_or(FormulaValue::Empty);
                let second = args.get(1).cloned().unwrap_or(FormulaValue::Empty);
                let unit = args.get(2).map(as_text).unwrap_or_default();
                match (as_date(&first), as_date(&second)) {
                    (Some(a), Some(b)) => date_between(&a, &b, &unit).map(FormulaValue::Number).unwrap_or(FormulaValue::Empty),
                    _ => FormulaValue::Empty,
                }
            }
            "dateStart" | "datestart" => as_date(&args.first().cloned().unwrap_or(FormulaValue::Empty))
                .map(|date| FormulaValue::Date(date.start_only()))
                .unwrap_or(FormulaValue::Empty),
            "dateEnd" | "dateend" => as_date(&args.first().cloned().unwrap_or(FormulaValue::Empty))
                .map(|date| FormulaValue::Date(date.end_only()))
                .unwrap_or(FormulaValue::Empty),
            "now" => FormulaValue::Date(current_local_now()),
            "today" => {
                let today = super::today();
                FormulaValue::Date(DateValue {
                    start: today.and_hms_opt(0, 0, 0).unwrap(),
                    has_time: false,
                    end: None,
                    end_has_time: false,
                })
            }
            "parseDate" | "parsedate" => {
                let text = args.first().map(as_text).unwrap_or_default();
                parse_date_text(&text)
                    .map(|date| FormulaValue::Date(DateValue {
                        start: date.and_hms_opt(0, 0, 0).unwrap(),
                        has_time: false,
                        end: None,
                        end_has_time: false,
                    }))
                    .unwrap_or(FormulaValue::Empty)
            }
            "split" => {
                let text = args.first().map(as_text).unwrap_or_default();
                let separator = args.get(1).map(as_text).unwrap_or_else(|| ",".to_owned());
                FormulaValue::List(text.split(&separator).map(|part| FormulaValue::Text(part.to_owned())).collect())
            }
            "replace" | "replaceAll" | "replaceall" => {
                let text = args.first().map(as_text).unwrap_or_default();
                let from = args.get(1).map(as_text).unwrap_or_default();
                let to = args.get(2).map(as_text).unwrap_or_default();
                FormulaValue::Text(text.replace(&from, &to))
            }
            "substring" => {
                let text = args.first().map(as_text).unwrap_or_default();
                let chars: Vec<char> = text.chars().collect();
                let start = args.get(1).map(as_number).unwrap_or(0.0).max(0.0) as usize;
                let count = args.get(2).map(as_number).unwrap_or(chars.len() as f64).max(0.0) as usize;
                FormulaValue::Text(chars.into_iter().skip(start).take(count).collect())
            }
            "upper" => FormulaValue::Text(args.first().map(as_text).unwrap_or_default().to_uppercase()),
            "lower" => FormulaValue::Text(args.first().map(as_text).unwrap_or_default().to_lowercase()),
            "trim" => FormulaValue::Text(args.first().map(as_text).unwrap_or_default().trim().to_owned()),
            "first" => match args.first() {
                Some(FormulaValue::List(items)) => items.first().cloned().unwrap_or(FormulaValue::Empty),
                _ => FormulaValue::Empty,
            },
            "last" => match args.first() {
                Some(FormulaValue::List(items)) => items.last().cloned().unwrap_or(FormulaValue::Empty),
                _ => FormulaValue::Empty,
            },
            "toText" | "totext" => FormulaValue::Text(args.first().map(as_text).unwrap_or_default()),
            "state" | "checkbox" => FormulaValue::Bool(args.first().map(truthy).unwrap_or(false)),
            _ => FormulaValue::Empty,
        }
    }

    fn call_method(&mut self, receiver: FormulaValue, name: &str, args: &[Expr]) -> FormulaValue {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "prop" => {
                let name = args.first().map(|arg| as_text(&self.eval_expr(arg))).unwrap_or_default();
                match receiver {
                    FormulaValue::Page(id) => self.property_by_name(&id, &name),
                    FormulaValue::List(items) => FormulaValue::List(items.into_iter().map(|item| match item {
                        FormulaValue::Page(id) => self.property_by_name(&id, &name),
                        other => other,
                    }).collect()),
                    _ => FormulaValue::Empty,
                }
            }
            "first" => match receiver {
                FormulaValue::List(items) => items.into_iter().next().unwrap_or(FormulaValue::Empty),
                _ => FormulaValue::Empty,
            },
            "last" => match receiver {
                FormulaValue::List(items) => items.into_iter().last().unwrap_or(FormulaValue::Empty),
                _ => FormulaValue::Empty,
            },
            "length" => FormulaValue::Number(match receiver {
                FormulaValue::Text(text) => text.chars().count() as f64,
                FormulaValue::List(items) => items.len() as f64,
                FormulaValue::Empty => 0.0,
                _ => 1.0,
            }),
            "map" | "filter" => {
                let FormulaValue::List(items) = receiver else { return FormulaValue::Empty };
                let Some(body) = args.first() else { return FormulaValue::Empty };
                if lower == "map" {
                    FormulaValue::List(items.into_iter().map(|item| {
                        self.with_current(item, |this| this.eval_expr(body))
                    }).collect())
                } else {
                    FormulaValue::List(items.into_iter().filter(|item| {
                        let keep = self.with_current(item.clone(), |this| this.eval_expr(body));
                        truthy(&keep)
                    }).collect())
                }
            }
            "join" => {
                let separator = args.first().map(|arg| as_text(&self.eval_expr(arg))).unwrap_or_else(|| ", ".to_owned());
                match receiver {
                    FormulaValue::List(items) => FormulaValue::Text(items.iter().map(as_text).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(&separator)),
                    other => FormulaValue::Text(as_text(&other)),
                }
            }
            "unique" => match receiver {
                FormulaValue::List(items) => {
                    let mut seen = HashSet::new();
                    FormulaValue::List(items.into_iter().filter(|item| seen.insert(as_text(item))).collect())
                }
                other => other,
            },
            "toNumber" | "tonumber" => FormulaValue::Number(as_number(&receiver)),
            "isEmpty" | "isempty" => FormulaValue::Bool(is_empty(&receiver)),
            "upper" => FormulaValue::Text(as_text(&receiver).to_uppercase()),
            "lower" => FormulaValue::Text(as_text(&receiver).to_lowercase()),
            "trim" => FormulaValue::Text(as_text(&receiver).trim().to_owned()),
            "contains" => {
                let needle = args.first().map(|arg| self.eval_expr(arg)).unwrap_or(FormulaValue::Empty);
                match receiver {
                    FormulaValue::Text(text) => FormulaValue::Bool(text.contains(&as_text(&needle))),
                    FormulaValue::List(items) => FormulaValue::Bool(items.iter().any(|item| values_equal(item, &needle))),
                    _ => FormulaValue::Bool(false),
                }
            }
            "split" => {
                let separator = args.first().map(|arg| as_text(&self.eval_expr(arg))).unwrap_or_else(|| ",".to_owned());
                FormulaValue::List(as_text(&receiver).split(&separator).map(|part| FormulaValue::Text(part.to_owned())).collect())
            }
            "dateAdd" | "dateadd" | "dateSubtract" | "datesubtract" => {
                let amount = args.first().map(|arg| as_number(&self.eval_expr(arg))).unwrap_or(0.0);
                let unit = args.get(1).map(|arg| as_text(&self.eval_expr(arg))).unwrap_or_default();
                let sign = if lower == "datesubtract" { -1.0 } else { 1.0 };
                apply_date_shift(&receiver, amount * sign, &unit)
            }
            _ => FormulaValue::Empty,
        }
    }
}

fn binary_value(op: BinOp, left: &FormulaValue, right: &FormulaValue) -> FormulaValue {
    match op {
        BinOp::Add => {
            if matches!(left, FormulaValue::Text(_) | FormulaValue::List(_) | FormulaValue::Page(_) | FormulaValue::Date(_))
                || matches!(right, FormulaValue::Text(_) | FormulaValue::List(_) | FormulaValue::Page(_) | FormulaValue::Date(_))
                || (matches!(left, FormulaValue::Empty) && matches!(right, FormulaValue::Text(_)))
                || (matches!(right, FormulaValue::Empty) && matches!(left, FormulaValue::Text(_)))
            {
                FormulaValue::Text(format!("{}{}", as_text(left), as_text(right)))
            } else {
                FormulaValue::Number(as_number(left) + as_number(right))
            }
        }
        BinOp::Sub => FormulaValue::Number(as_number(left) - as_number(right)),
        BinOp::Mul => FormulaValue::Number(as_number(left) * as_number(right)),
        BinOp::Div => {
            let denominator = as_number(right);
            if denominator == 0.0 { FormulaValue::Empty } else { FormulaValue::Number(as_number(left) / denominator) }
        }
        BinOp::Mod => {
            let denominator = as_number(right);
            if denominator == 0.0 { FormulaValue::Empty } else { FormulaValue::Number(as_number(left) % denominator) }
        }
        BinOp::Eq => FormulaValue::Bool(values_equal(left, right)),
        BinOp::Ne => FormulaValue::Bool(!values_equal(left, right)),
        BinOp::Lt => FormulaValue::Bool(compare_values(left, right).is_some_and(|order| order.is_lt())),
        BinOp::Gt => FormulaValue::Bool(compare_values(left, right).is_some_and(|order| order.is_gt())),
        BinOp::Le => FormulaValue::Bool(compare_values(left, right).is_some_and(|order| order.is_le())),
        BinOp::Ge => FormulaValue::Bool(compare_values(left, right).is_some_and(|order| order.is_ge())),
        BinOp::And | BinOp::Or => FormulaValue::Bool(truthy(left) && truthy(right)),
    }
}

fn numeric_function(name: &str, args: &[FormulaValue]) -> FormulaValue {
    let first = args.first().map(as_number).unwrap_or(0.0);
    match name {
        "round" => {
            let digits = args.get(1).map(as_number).unwrap_or(0.0) as i32;
            let factor = 10f64.powi(digits);
            FormulaValue::Number((first * factor).round() / factor)
        }
        "floor" => FormulaValue::Number(first.floor()),
        "ceil" => FormulaValue::Number(first.ceil()),
        "abs" => FormulaValue::Number(first.abs()),
        "sqrt" => FormulaValue::Number(first.max(0.0).sqrt()),
        "exp" => FormulaValue::Number(first.exp()),
        "ln" => {
            if first > 0.0 { FormulaValue::Number(first.ln()) } else { FormulaValue::Empty }
        }
        "log10" => {
            if first > 0.0 { FormulaValue::Number(first.log10()) } else { FormulaValue::Empty }
        }
        "sign" => FormulaValue::Number(if first > 0.0 { 1.0 } else if first < 0.0 { -1.0 } else { 0.0 }),
        "mod" => {
            let second = args.get(1).map(as_number).unwrap_or(0.0);
            if second == 0.0 { FormulaValue::Empty } else { FormulaValue::Number(first % second) }
        }
        "pow" => FormulaValue::Number(first.powf(args.get(1).map(as_number).unwrap_or(0.0))),
        "min" => FormulaValue::Number(args.iter().map(as_number).fold(f64::INFINITY, f64::min)),
        "max" => FormulaValue::Number(args.iter().map(as_number).fold(f64::NEG_INFINITY, f64::max)),
        _ => FormulaValue::Empty,
    }
}

fn date_unit(unit: &str) -> Option<&'static str> {
    match unit.trim().to_ascii_lowercase().trim_end_matches('s') {
        "year" => Some("years"),
        "quarter" => Some("quarters"),
        "month" => Some("months"),
        "week" => Some("weeks"),
        "day" => Some("days"),
        "hour" => Some("hours"),
        "minute" => Some("minutes"),
        "second" => Some("seconds"),
        "millisecond" => Some("milliseconds"),
        _ => None,
    }
}

fn apply_date_shift(value: &FormulaValue, amount: f64, unit: &str) -> FormulaValue {
    let Some(unit) = date_unit(unit) else { return FormulaValue::Empty };
    match value {
        FormulaValue::Date(date) => {
            let months = match unit {
                "years" => amount.round() as i64 * 12,
                "quarters" => amount.round() as i64 * 3,
                "months" => amount.round() as i64,
                _ => 0,
            };
            let duration = match unit {
                "weeks" => Duration::milliseconds((amount * 7.0 * 86_400_000.0).round() as i64),
                "days" => Duration::milliseconds((amount * 86_400_000.0).round() as i64),
                "hours" => Duration::milliseconds((amount * 3_600_000.0).round() as i64),
                "minutes" => Duration::milliseconds((amount * 60_000.0).round() as i64),
                "seconds" => Duration::milliseconds((amount * 1000.0).round() as i64),
                "milliseconds" => Duration::milliseconds(amount.round() as i64),
                _ => Duration::zero(),
            };
            let sub_day = matches!(unit, "hours" | "minutes" | "seconds" | "milliseconds");
            date.shift(months, duration, sub_day).map(FormulaValue::Date).unwrap_or(FormulaValue::Empty)
        }
        FormulaValue::List(items) => FormulaValue::List(items.iter().map(|item| apply_date_shift(item, amount, unit)).collect()),
        _ => FormulaValue::Empty,
    }
}

fn date_between(a: &DateValue, b: &DateValue, unit: &str) -> Option<f64> {
    let Some(unit) = date_unit(unit) else { return None };
    let duration = a.start - b.start;
    match unit {
        "milliseconds" => Some(duration.num_milliseconds() as f64),
        "seconds" => Some(duration.num_seconds() as f64),
        "minutes" => Some(duration.num_minutes() as f64),
        "hours" => Some(duration.num_hours() as f64),
        "days" => Some(duration.num_days() as f64),
        "weeks" => Some(duration.num_weeks() as f64),
        "months" | "quarters" | "years" => {
            let mut months = (a.start.year() as i64 * 12 + a.start.month0() as i64)
                - (b.start.year() as i64 * 12 + b.start.month0() as i64);
            let shifted = |m: i64| -> Option<NaiveDateTime> {
                let date = shift_months(b.start.date(), m)?;
                Some(date.and_time(b.start.time()))
            };
            if months > 0 {
                while months > 0 && shifted(months).is_some_and(|value| value > a.start) {
                    months -= 1;
                }
            } else if months < 0 {
                while months < 0 && shifted(months).is_some_and(|value| value < a.start) {
                    months += 1;
                }
            }
            let value = match unit {
                "quarters" => months as f64 / 3.0,
                "years" => months as f64 / 12.0,
                _ => months as f64,
            };
            Some(if unit == "months" { value.trunc() } else { value.trunc() })
        }
        _ => None,
    }
}

fn parse_date_text(text: &str) -> Option<NaiveDate> {
    let text = text.trim();
    [
        "%Y-%m-%d",
        "%m/%d/%Y",
        "%B %e, %Y",
        "%b %e, %Y",
        "%B %e %Y",
        "%b %e %Y",
    ]
    .iter()
    .find_map(|format| NaiveDate::parse_from_str(text, format).ok())
}

fn current_local_now() -> DateValue {
    let today = super::today();
    let zone = super::properties::TIMEZONE.get().copied().unwrap_or(chrono_tz::UTC);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let real = chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&zone)
        .naive_local();
    let start = if super::is_today_pinned() {
        today.and_time(real.time())
    } else {
        real
    };
    DateValue { start, has_time: true, end: None, end_has_time: false }
}

fn timestamp_date_value(ms: i64) -> Option<DateValue> {
    let zone = super::properties::TIMEZONE.get().copied().unwrap_or(chrono_tz::UTC);
    let local = chrono::DateTime::from_timestamp_millis(ms)?.with_timezone(&zone).naive_local();
    Some(DateValue { start: local, has_time: true, end: None, end_has_time: false })
}

fn property_segments(records: &RecordMap, row_id: &str, property: &str) -> Option<Vec<Value>> {
    records.get("block", row_id)?.value["properties"][property].as_array().cloned()
}

fn property_annotations<'a>(
    records: &'a RecordMap,
    row_id: &'a str,
    property: &str,
) -> impl Iterator<Item = &'a Value> + 'a {
    records
        .get("block", row_id)
        .and_then(|row| row.value["properties"][property].as_array())
        .into_iter()
        .flatten()
        .flat_map(|segment| segment[1].as_array().into_iter().flatten())
}

fn relation_ids(records: &RecordMap, row_id: &str, property: &str) -> Vec<String> {
    property_annotations(records, row_id, property)
        .filter(|annotation| annotation[0].as_str() == Some("p"))
        .filter_map(|annotation| annotation[1].as_str().map(str::to_owned))
        .collect()
}

fn plain_text(segments: &[Value]) -> String {
    segments
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .collect::<String>()
}

fn option_label_from_spec(raw: &str, spec: Option<&Value>) -> String {
    if let Some(options) = spec.and_then(|spec| spec["options"].as_array()) {
        for option in options {
            if option["id"].as_str() == Some(raw) || option["value"].as_str() == Some(raw) {
                return option["value"].as_str().unwrap_or(raw).to_owned();
            }
        }
    }
    raw.to_owned()
}

fn user_name(records: &RecordMap, id: &str) -> Option<String> {
    let user = &records.get("notion_user", id)?.value;
    if let Some(name) = user["name"].as_str().filter(|name| !name.is_empty()) {
        return Some(name.to_owned());
    }
    let name = [
        user["given_name"].as_str().unwrap_or_default(),
        user["family_name"].as_str().unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    (!name.is_empty()).then_some(name)
}

fn is_empty(value: &FormulaValue) -> bool {
    match value {
        FormulaValue::Empty => true,
        FormulaValue::Text(text) => text.is_empty(),
        FormulaValue::List(items) => items.iter().all(is_empty),
        _ => false,
    }
}

fn truthy(value: &FormulaValue) -> bool {
    match value {
        FormulaValue::Empty => false,
        FormulaValue::Bool(value) => *value,
        FormulaValue::Number(number) => *number != 0.0,
        FormulaValue::Text(text) => !text.is_empty(),
        FormulaValue::Date(_) | FormulaValue::Page(_) => true,
        FormulaValue::List(items) => !items.is_empty(),
    }
}

fn as_number(value: &FormulaValue) -> f64 {
    match value {
        FormulaValue::Number(number) => *number,
        FormulaValue::Bool(value) => if *value { 1.0 } else { 0.0 },
        FormulaValue::Text(text) => text.trim().replace(',', "").parse::<f64>().unwrap_or(0.0),
        FormulaValue::Date(_) => 0.0,
        FormulaValue::Empty | FormulaValue::List(_) | FormulaValue::Page(_) => 0.0,
    }
}

fn as_text(value: &FormulaValue) -> String {
    match value {
        FormulaValue::Empty => String::new(),
        FormulaValue::Number(number) => number_to_string(*number),
        FormulaValue::Bool(value) => if *value { "true".to_owned() } else { "false".to_owned() },
        FormulaValue::Text(text) => text.clone(),
        FormulaValue::Date(date) => date.display(),
        FormulaValue::List(items) => items.iter().map(as_text).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", "),
        FormulaValue::Page(id) => id.clone(),
    }
}

fn as_date(value: &FormulaValue) -> Option<DateValue> {
    match value {
        FormulaValue::Date(date) => Some(date.clone()),
        FormulaValue::Text(text) => {
            let text = text.trim();
            if let Some(date) = parse_date_text(text) {
                return Some(DateValue {
                    start: date.and_hms_opt(0, 0, 0).unwrap(),
                    has_time: false,
                    end: None,
                    end_has_time: false,
                });
            }
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M").ok().map(|start| DateValue {
                start,
                has_time: true,
                end: None,
                end_has_time: false,
            })
        }
        _ => None,
    }
}

fn number_to_string(number: f64) -> String {
    if !number.is_finite() {
        return String::new();
    }
    let number = if number == 0.0 { 0.0 } else { number };
    if (number - number.round()).abs() < 1e-9 && number.abs() < 1e15 {
        format!("{}", number.round() as i64)
    } else {
        let mut text = format!("{number:.10}");
        while text.contains('.') && text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn rollup_number_format(records: &RecordMap, row_id: &str, spec: &Value) -> Option<String> {
    let relation_property = spec["relation_property"].as_str()?;
    let own_collection = records.get("block", row_id)?.value["parent_id"].as_str()?;
    let own_schema = records.get("collection", own_collection)?.value["schema"].as_object()?;
    let relation_spec = own_schema.get(relation_property)?;
    let target_collection = relation_spec["collection_id"]
        .as_str()
        .or_else(|| relation_spec["collection_pointer"]["id"].as_str())?;
    let target_property = spec["target_property"].as_str()?;
    let target_schema = records.get("collection", target_collection)?.value["schema"].as_object()?;
    target_schema
        .get(target_property)?
        .get("number_format")?
        .as_str()
        .map(str::to_owned)
}

fn format_rollup_number(number: f64, format: Option<&str>) -> String {
    let format = format.unwrap_or("number").to_ascii_lowercase();
    if !number.is_finite() {
        return String::new();
    }
    if format == "percent" {
        let percent = (number * 100.0 * 1e6).round() / 1e6;
        return format!("{}%", number_to_string(percent));
    }
    if format.contains("franc") || format == "chf" || format == "swiss" {
        let sign = if number < 0.0 { "-" } else { "" };
        let rounded = (number.abs() * 100.0).round() / 100.0;
        let text = format!("{rounded:.2}");
        let (integer, fraction) = text.split_once('.').unwrap_or((text.as_str(), "00"));
        let grouped = format_number_grouped(integer.parse::<f64>().unwrap_or(0.0));
        return format!("CHF {sign}{grouped}.{fraction}");
    }
    if format.contains("comma") {
        return format_number_grouped(number);
    }
    number_to_string(number)
}

fn format_number_grouped(number: f64) -> String {
    if !number.is_finite() {
        return String::new();
    }
    let text = number_to_string(number);
    let (sign, rest) = text.strip_prefix('-').map_or(("", text.as_str()), |rest| ("-", rest));
    let (integer, fraction) = rest.split_once('.').map_or((rest, None), |(integer, fraction)| (integer, Some(fraction)));
    let mut grouped = String::new();
    for (index, ch) in integer.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let integer: String = grouped.chars().rev().collect();
    match fraction {
        Some(fraction) => format!("{sign}{integer}.{fraction}"),
        None => format!("{sign}{integer}"),
    }
}

fn values_equal(left: &FormulaValue, right: &FormulaValue) -> bool {
    match (left, right) {
        (FormulaValue::Bool(a), FormulaValue::Bool(b)) => a == b,
        (FormulaValue::Number(a), FormulaValue::Number(b)) => (a - b).abs() < 1e-9,
        (FormulaValue::Text(a), FormulaValue::Text(b)) => a == b,
        (FormulaValue::Date(a), FormulaValue::Date(b)) => a.start == b.start && a.end == b.end,
        (FormulaValue::Page(a), FormulaValue::Page(b)) => a == b,
        (FormulaValue::List(a), FormulaValue::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b)),
        (FormulaValue::Empty, FormulaValue::Text(text)) | (FormulaValue::Text(text), FormulaValue::Empty) => text.is_empty(),
        (FormulaValue::Empty, FormulaValue::Empty) => true,
        _ => as_text(left) == as_text(right) && !matches!(left, FormulaValue::Empty) && !matches!(right, FormulaValue::Empty),
    }
}

fn compare_values(left: &FormulaValue, right: &FormulaValue) -> Option<std::cmp::Ordering> {
    match (left, right) {
        (FormulaValue::Date(a), FormulaValue::Date(b)) => Some(a.start.cmp(&b.start)),
        (FormulaValue::Number(a), FormulaValue::Number(b)) => Some(a.total_cmp(b)),
        (FormulaValue::Text(a), FormulaValue::Text(b)) => Some(a.cmp(b)),
        (FormulaValue::Bool(a), FormulaValue::Bool(b)) => Some(a.cmp(b)),
        (FormulaValue::Empty, FormulaValue::Number(b)) => Some(0.0f64.total_cmp(b)),
        (FormulaValue::Number(a), FormulaValue::Empty) => Some(a.total_cmp(&0.0)),
        _ => {
            if matches!(left, FormulaValue::Text(_) | FormulaValue::Empty) && matches!(right, FormulaValue::Text(_) | FormulaValue::Empty) {
                Some(as_text(left).cmp(&as_text(right)))
            } else {
                None
            }
        }
    }
}

fn min_max_rollup(values: &[FormulaValue], min: bool) -> FormulaValue {
    let dates: Vec<DateValue> = values.iter().filter_map(|value| match value {
        FormulaValue::Date(date) => Some(date.clone()),
        _ => None,
    }).collect();
    if !dates.is_empty() && values.iter().all(|value| matches!(value, FormulaValue::Date(_) | FormulaValue::Empty)) {
        let chosen = if min {
            dates.into_iter().min_by_key(|date| date.start)
        } else {
            dates.into_iter().max_by_key(|date| date.start)
        };
        return chosen.map(FormulaValue::Date).unwrap_or(FormulaValue::Empty);
    }
    let numbers: Vec<f64> = values.iter().filter(|value| !is_empty(value)).map(as_number).collect();
    if numbers.is_empty() {
        return FormulaValue::Empty;
    }
    let chosen = if min {
        numbers.into_iter().fold(f64::INFINITY, f64::min)
    } else {
        numbers.into_iter().fold(f64::NEG_INFINITY, f64::max)
    };
    FormulaValue::Number(chosen)
}

fn page_label(records: &RecordMap, id: &str) -> Option<String> {
    let record = records.get("block", id)?;
    let title = records.display_title(id);
    let title = if title.is_empty() { "Untitled".to_owned() } else { title };
    let icon = record.value["format"]["page_icon"]
        .as_str()
        .filter(|icon| !icon.is_empty() && !icon.starts_with('/') && !icon.starts_with("http") && !icon.starts_with("data:"));
    Some(match icon {
        Some(icon) => format!("{icon} {title}"),
        None => title,
    })
}

pub(super) fn relation_cell(records: &RecordMap, row_id: &str, property_id: &str) -> Cell {
    let relations = relation_ids(records, row_id, property_id)
        .into_iter()
        .filter_map(|id| {
            page_label(records, &id).map(|title| super::RelationValue { id, title })
        })
        .collect();
    Cell::Relations(relations)
}

fn formula_value_cell(records: &RecordMap, value: FormulaValue, result_type: Option<&str>) -> Cell {
    match value {
        FormulaValue::Empty => Cell::Text(String::new()),
        FormulaValue::Number(number) => Cell::Number(number_to_string(number)),
        FormulaValue::Bool(value) => Cell::Checkbox(value),
        FormulaValue::Text(text) => Cell::Text(text),
        FormulaValue::Date(date) => Cell::Date(date.display()),
        FormulaValue::Page(id) => Cell::Text(page_label(records, &id).unwrap_or_default()),
        FormulaValue::List(items) => {
            if result_type == Some("checkbox") && items.len() == 1 {
                return match &items[0] {
                    FormulaValue::Bool(value) => Cell::Checkbox(*value),
                    _ => Cell::Text(items.iter().map(as_text).collect::<Vec<_>>().join(", ")),
                };
            }
            Cell::Text(items.iter().map(|item| {
                match item {
                    FormulaValue::Page(id) => page_label(records, id).unwrap_or_default(),
                    other => as_text(other),
                }
            }).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", "))
        }
    }
}

pub(super) fn computed_cell(records: &RecordMap, row_id: &str, property_id: &str, spec: &Value) -> Cell {
    match spec["type"].as_str() {
        Some("formula") => {
            let mut evaluator = Evaluator::new(records, row_id);
            let value = evaluator.eval_formula_property(row_id, property_id, spec);
            formula_value_cell(records, value, spec["formula2"]["result_type"]["type"].as_str())
        }
        Some("rollup") => {
            let mut evaluator = Evaluator::new(records, row_id);
            let value = evaluator.eval_rollup_property(row_id, spec);
            let aggregation = spec["aggregation"].as_str().unwrap_or_default().to_ascii_lowercase();
            if aggregation.starts_with("percent_") {
                if let FormulaValue::Number(number) = value {
                    return Cell::Number(format!("{}%", number_to_string(number)));
                }
            }
            let format = rollup_number_format(records, row_id, spec);
            if let FormulaValue::Number(number) = &value {
                return Cell::Number(format_rollup_number(*number, format.as_deref()));
            }
            formula_value_cell(records, value, None)
        }
        Some("relation") => relation_cell(records, row_id, property_id),
        _ => Cell::Text(String::new()),
    }
}

/// Missing records needed to compute a set of rows' relations, formulas and rollups:
/// relation target blocks, their collections' schemas and referenced users.
pub(super) fn missing_value_records(records: &RecordMap, rows: &[String]) -> Vec<(&'static str, String)> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |table: &'static str, id: String| {
        if seen.insert((table, id.clone())) {
            missing.push((table, id));
        }
    };
    let ensure_collection = |push: &mut dyn FnMut(&'static str, String), id: &str| {
        if records
            .get("collection", id)
            .is_none_or(|record| !record.value["schema"].is_object())
        {
            push("collection", id.to_owned());
        }
    };
    let mut visited_rows = HashSet::new();
    let mut queue: Vec<(String, usize)> = rows.iter().rev().map(|row| (row.clone(), 0)).collect();
    let mut scanned = 0usize;
    while let Some((row_id, depth)) = queue.pop() {
        if scanned >= 400 || !visited_rows.insert(row_id.clone()) {
            continue;
        }
        scanned += 1;
        let Some(row) = records.get("block", &row_id) else { continue };
        let collection_id = row.value["parent_id"].as_str().map(str::to_owned);
        let schema = collection_id.as_deref().and_then(|id| {
            ensure_collection(&mut push, id);
            records.get("collection", id).and_then(|record| record.value["schema"].as_object())
        });
        for key in ["created_by_id", "last_edited_by_id"] {
            if let Some(user_id) = row.value[key].as_str()
                && records.get("notion_user", user_id).is_none()
            {
                push("notion_user", user_id.to_owned());
            }
        }
        if let Some(properties) = row.value["properties"].as_object() {
            for segments in properties.values() {
                for segment in segments.as_array().into_iter().flatten() {
                    for annotation in segment[1].as_array().into_iter().flatten() {
                        match annotation[0].as_str() {
                            Some("p") => {
                                if let Some(target_id) = annotation[1].as_str() {
                                    if records.get("block", target_id).is_none() {
                                        push("block", target_id.to_owned());
                                    } else if depth < 2 {
                                        queue.push((target_id.to_owned(), depth + 1));
                                    }
                                }
                            }
                            Some("u") => {
                                if let Some(user_id) = annotation[1].as_str()
                                    && records.get("notion_user", user_id).is_none()
                                {
                                    push("notion_user", user_id.to_owned());
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if let Some(schema) = schema {
            for spec in schema.values() {
                match spec["type"].as_str() {
                    Some("relation") => {
                        if let Some(target) = spec["collection_id"]
                            .as_str()
                            .or_else(|| spec["collection_pointer"]["id"].as_str())
                        {
                            ensure_collection(&mut push, target);
                        }
                    }
                    Some("formula") => {
                        if let Some(code) = spec["formula2"]["code"].as_array() {
                            for segment in code {
                                for mark in segment[1].as_array().into_iter().flatten() {
                                    if mark[0].as_str() == Some("fpp") {
                                        if let Some(collection) = mark[1]["collection"]["id"].as_str()
                                            .or_else(|| mark[1]["collection_id"].as_str())
                                        {
                                            ensure_collection(&mut push, collection);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some("rollup") => {
                        if let Some(relation_property) = spec["relation_property"].as_str()
                            && let Some(relation_spec) = schema.get(relation_property)
                            && let Some(target) = relation_spec["collection_id"]
                                .as_str()
                                .or_else(|| relation_spec["collection_pointer"]["id"].as_str())
                        {
                            ensure_collection(&mut push, target);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    missing
}

impl AppState {
    fn ensure_rows_value_records(&mut self, rows: &[String], space_id: &str) {
        if rows.is_empty() {
            return;
        }
        let rows: Vec<String> = rows.iter().take(500).cloned().collect();
        let missing = missing_value_records(&self.records, &rows);
        let requests: Vec<_> = missing
            .into_iter()
            .filter(|(table, id)| {
                self.sidebar_requested
                    .insert(format!("{space_id}:{table}:{id}"))
            })
            .map(|(table, id)| notion_api::bodies::SyncRecordRequest::new(table, id, Some(space_id.to_owned()), -1))
            .collect();
        if !requests.is_empty() {
            self.sync.submit_property_records(space_id.to_owned(), requests);
        }
    }

    /// Request relation targets and schemas for the visible rows of a database view.
    pub fn ensure_db_value_records(&mut self, block_id: &str) {
        let Some(state) = self.db.get(block_id) else { return };
        let mut rows = state.rows.clone();
        for group in &state.groups {
            for row in &group.rows {
                if !rows.contains(row) {
                    rows.push(row.clone());
                }
            }
        }
        let space_id = self
            .records
            .get("block", block_id)
            .and_then(|record| record.space_id())
            .map(str::to_owned)
            .or_else(|| self.active_space.clone());
        let Some(space_id) = space_id else { return };
        self.ensure_rows_value_records(&rows, &space_id);
    }

    /// Request dependencies for every database visible in the active tab (full page or
    /// inline ones in the open page). Called after relation targets arrive.
    pub fn ensure_visible_db_value_records(&mut self) {
        let blocks: Vec<String> = match self.active_location() {
            Some(Location::Db(block_id)) => vec![block_id],
            Some(Location::Page(page_id)) => crate::sidebar_tree::inline_dbs(&self.records, &page_id),
            None => Vec::new(),
        };
        for block_id in blocks {
            self.ensure_db_value_records(&block_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn records() -> RecordMap {
        RecordMap::from_response(json!({"recordMap": {
            "block": {
                "row": {"value": {"id": "row", "type": "page", "parent_id": "col", "parent_table": "collection", "properties": {
                    "title": [["Alles ausgefüllt"]],
                    "num": [["1234.5"]],
                    "chk": [["Yes"]],
                    "date": [["‣", [["d", {"start_date": "2026-12-16"}]]]],
                    "sel": [["Rot"]],
                    "rel": [["‣", [["p", "task-1"]]], [","], ["‣", [["p", "task-2"]]]]
                }}},
                "empty": {"value": {"id": "empty", "type": "page", "parent_id": "col", "parent_table": "collection", "properties": {
                    "title": [["Leer"]]
                }}},
                "task-1": {"value": {"id": "task-1", "type": "page", "parent_id": "tasks", "parent_table": "collection", "properties": {
                    "title": [["Erste"]], "est": [["5"]]
                }}},
                "task-2": {"value": {"id": "task-2", "type": "page", "parent_id": "tasks", "parent_table": "collection", "format": {"page_icon": "📖"}, "properties": {
                    "title": [["Zweite"]], "est": [["3"]]
                }}}
            },
            "collection": {
                "col": {"value": {"id": "col", "version": 1, "schema": {
                    "title": {"name": "Name", "type": "title"},
                    "num": {"name": "Zahl", "type": "number"},
                    "chk": {"name": "Checkbox", "type": "checkbox"},
                    "date": {"name": "Datum", "type": "date"},
                    "sel": {"name": "Auswahl", "type": "select"},
                    "rel": {"name": "Aufgabe", "type": "relation", "collection_id": "tasks"},
                    "fchk": {"name": "Formel Checkbox", "type": "formula", "formula2": {"code": [
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "num"}]]],
                        [" > 100"]
                    ], "result_type": {"type": "checkbox"}}},
                    "fdate": {"name": "Formel Datum", "type": "formula", "formula2": {"code": [
                        ["dateAdd("],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "date"}]]],
                        [", 7, \"days\")"]
                    ], "result_type": {"type": "date"}}},
                    "fnum": {"name": "Formel Zahl", "type": "formula", "formula2": {"code": [
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "num"}]]],
                        [" * 2"]
                    ], "result_type": {"type": "number"}}},
                    "ftxt": {"name": "Formel Text", "type": "formula", "formula2": {"code": [
                        ["if("],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "chk"}]]],
                        [", \"✅ ja\", \"❌ nein\") + \" · \" + "],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "sel"}]]]
                    ], "result_type": {"type": "text"}}},
                    "late": {"name": "Überfällig", "type": "formula", "formula2": {"code": [
                        ["if("],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "date"}]]],
                        [" < dateStart(now()) and "],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "sel"}]]],
                        [" != \"Erledigt\", \"⚠️\", \"\")"]
                    ], "result_type": {"type": "text"}}},
                    "days": {"name": "Dauer", "type": "formula", "formula2": {"code": [
                        ["dateBetween("],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "date"}]]],
                        [", dateStart("],
                        ["‣", [["fpp", {"collection": {"id": "col"}, "property": "date"}]]],
                        ["), \"days\")"]
                    ], "result_type": {"type": "number"}}},
                    "tasks": {"name": "Punkte", "type": "rollup", "aggregation": "sum", "relation_property": "rel", "target_property": "est", "target_property_type": "number"},
                    "tcount": {"name": "Count", "type": "rollup", "aggregation": "count", "relation_property": "rel", "target_property": "title", "target_property_type": "title"},
                    "avg": {"name": "Average", "type": "rollup", "aggregation": "average", "relation_property": "rel", "target_property": "est", "target_property_type": "number"},
                    "orig": {"name": "Original", "type": "rollup", "aggregation": "show_original", "relation_property": "rel", "target_property": "title", "target_property_type": "title"}
                }}},
                "tasks": {"value": {"id": "tasks", "version": 1, "schema": {
                    "title": {"name": "Name", "type": "title"},
                    "est": {"name": "Est", "type": "number"}
                }}}
            }
        }}))
    }

    fn spec(records: &RecordMap, property: &str) -> Value {
        records.get("collection", "col").unwrap().value["schema"][property].clone()
    }

    #[test]
    fn evaluates_formula2_checkbox_date_number_and_text() {
        let records = records();
        assert_eq!(computed_cell(&records, "row", "fchk", &spec(&records, "fchk")), Cell::Checkbox(true));
        assert_eq!(computed_cell(&records, "row", "fdate", &spec(&records, "fdate")), Cell::Date("December 23, 2026".into()));
        assert_eq!(computed_cell(&records, "row", "fnum", &spec(&records, "fnum")), Cell::Number("2469".into()));
        assert_eq!(computed_cell(&records, "row", "ftxt", &spec(&records, "ftxt")), Cell::Text("✅ ja · Rot".into()));
        assert_eq!(computed_cell(&records, "empty", "fchk", &spec(&records, "fchk")), Cell::Checkbox(false));
        assert_eq!(computed_cell(&records, "empty", "fnum", &spec(&records, "fnum")), Cell::Number("0".into()));
    }

    #[test]
    fn evaluates_dates_logical_operators_and_unsupported_fields_as_empty() {
        let records = records();
        assert_eq!(computed_cell(&records, "row", "days", &spec(&records, "days")), Cell::Number("0".into()));
        let mut records = records;
        records.merge_response(json!({"block": {"row": {"value": {
            "id": "row", "type": "page", "parent_id": "col", "parent_table": "collection", "version": 9,
            "properties": {
                "title": [["Alles ausgefüllt"]],
                "num": [["1234.5"]],
                "chk": [["Yes"]],
                "date": [["‣", [["d", {"start_date": "2026-01-01", "end_date": "2026-01-11"}]]]],
                "sel": [["Offen"]]
            }
        }}}}));
        assert_eq!(computed_cell(&records, "row", "late", &spec(&records, "late")), Cell::Text("⚠️".into()));
        // dateBetween uses the start of the range on both sides.
        assert_eq!(computed_cell(&records, "row", "days", &spec(&records, "days")), Cell::Number("0".into()));
        let expression = json!({"type": "formula", "formula": {"expression": "unknownFunction(1)"}});
        assert_eq!(computed_cell(&records, "row", "x", &expression), Cell::Text(String::new()));
    }

    #[test]
    fn rollups_aggregate_related_target_values() {
        let records = records();
        assert_eq!(computed_cell(&records, "row", "tasks", &spec(&records, "tasks")), Cell::Number("8".into()));
        assert_eq!(computed_cell(&records, "row", "tcount", &spec(&records, "tcount")), Cell::Number("2".into()));
        assert_eq!(computed_cell(&records, "row", "avg", &spec(&records, "avg")), Cell::Number("4".into()));
        assert_eq!(computed_cell(&records, "row", "orig", &spec(&records, "orig")), Cell::Text("Erste, Zweite".into()));
        assert_eq!(computed_cell(&records, "empty", "tasks", &spec(&records, "tasks")), Cell::Number("0".into()));
        assert_eq!(computed_cell(&records, "empty", "tcount", &spec(&records, "tcount")), Cell::Number("0".into()));
    }

    #[test]
    fn relations_resolve_titles_and_emoji_icons_and_missing_targets_stay_empty() {
        let records = records();
        assert_eq!(
            relation_cell(&records, "row", "rel"),
            Cell::Relations(vec![
                crate::db::RelationValue { id: "task-1".into(), title: "Erste".into() },
                crate::db::RelationValue { id: "task-2".into(), title: "📖 Zweite".into() },
            ])
        );
        assert_eq!(relation_cell(&records, "empty", "rel"), Cell::Relations(Vec::new()));
        let missing = missing_value_records(&records, &["row".into()]);
        assert!(missing.is_empty());
    }

    #[test]
    fn missing_dependencies_include_relation_targets_and_collections() {
        let mut records = records();
        records.remove("block", "task-2");
        let missing = missing_value_records(&records, &["row".into()]);
        assert!(missing.contains(&("block", "task-2".into())));
    }

    #[test]
    fn map_over_relation_values_uses_current() {
        let records = records();
        let expression = json!({"type": "formula", "formula": {"expression": "prop(\"Aufgabe\").map(current.prop(\"Name\"))"}});
        assert_eq!(computed_cell(&records, "row", "mapped", &expression), Cell::Text("Erste, Zweite".into()));
        let joined = json!({"type": "formula", "formula": {"expression": "join(prop(\"Aufgabe\").map(current.prop(\"Name\")), \" | \")"}});
        assert_eq!(computed_cell(&records, "row", "joined", &joined), Cell::Text("Erste | Zweite".into()));
    }
}
