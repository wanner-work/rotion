//! Native Mermaid diagrams in code blocks: flowcharts (`graph` / `flowchart`)
//! and sequence diagrams, parsed, laid out in layers and painted with a Rune
//! `Shape` plus positioned text in the app's theme colours.
use super::*;
use rune::tok::Family;
use rune::{Align, Color, El, LineCap, Path as RunePath, Shape, TextStyle, el, text};
use std::f32::consts::TAU;

/// How a Mermaid code block shows its preview (`format.code_preview_format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewFormat {
    /// Diagram only (the default).
    Preview,
    /// Diagram and the source side by side.
    Split,
    /// Source only.
    Code,
}

impl PreviewFormat {
    pub(super) fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "code" => Self::Code,
            "split" => Self::Split,
            _ => Self::Preview,
        }
    }
}

/// The solid panel colour behind a diagram, matching the code block fill.
pub(super) fn solid_fill(p: &Pal) -> Color {
    p.bg.mix(p.text, if p.dark { 0.045 } else { 0.032 })
}

fn role_font(role: LabelRole) -> TextStyle {
    match role {
        LabelRole::Node | LabelRole::Participant => {
            TextStyle::new(14.0, 400.0).family(Family::Named("System Font")).lh(19.0)
        }
        LabelRole::Edge | LabelRole::Note => {
            TextStyle::new(13.0, 400.0).family(Family::Named("System Font")).lh(17.0)
        }
        LabelRole::Group => {
            TextStyle::new(12.0, 500.0).family(Family::Named("System Font")).lh(16.0)
        }
    }
}

fn measure_label(value: &str, role: LabelRole, max_w: f32) -> (f32, f32) {
    if value.is_empty() {
        return (0.0, 0.0);
    }
    let (w, h) = rune::text::measure(value, &[], role_font(role), Some(max_w));
    (w.max(1.0), h.max(1.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn right(self) -> f32 {
        self.x + self.w
    }
    fn bottom(self) -> f32 {
        self.y + self.h
    }
    fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    #[cfg(test)]
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x - 0.01 && x <= self.right() + 0.01 && y >= self.y - 0.01 && y <= self.bottom() + 0.01
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxShape {
    Rounded(u32),
    Diamond,
    Ellipse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxRole {
    Group,
    Node,
    Participant,
    Note,
}

#[derive(Clone, Debug, PartialEq)]
struct BoxItem {
    rect: Rect,
    shape: BoxShape,
    role: BoxRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    Solid,
    Dotted,
    Thick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineRole {
    Edge,
    Lifeline,
}

#[derive(Clone, Debug, PartialEq)]
struct LineItem {
    points: Vec<[f32; 2]>,
    kind: LineKind,
    role: LineRole,
    start_arrow: bool,
    end_arrow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LabelRole {
    Node,
    Edge,
    Group,
    Note,
    Participant,
}

#[derive(Clone, Debug, PartialEq)]
struct LabelItem {
    rect: Rect,
    text: String,
    role: LabelRole,
}

#[derive(Clone, Debug, PartialEq)]
struct Scene {
    width: f32,
    height: f32,
    groups: Vec<BoxItem>,
    boxes: Vec<BoxItem>,
    lines: Vec<LineItem>,
    labels: Vec<LabelItem>,
}

impl Scene {
    fn new() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            groups: Vec::new(),
            boxes: Vec::new(),
            lines: Vec::new(),
            labels: Vec::new(),
        }
    }

    fn label_centered(&self, cx: f32, cy: f32, text: impl Into<String>, role: LabelRole, max_w: f32) -> Option<LabelItem> {
        let text = text.into();
        let (w, h) = measure_label(&text, role, max_w);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(LabelItem { rect: Rect::new(cx - w / 2.0, cy - h / 2.0, w, h), text, role })
    }

    fn label_top_left(&self, x: f32, y: f32, text: impl Into<String>, role: LabelRole, max_w: f32) -> Option<LabelItem> {
        let text = text.into();
        let (w, h) = measure_label(&text, role, max_w);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(LabelItem { rect: Rect::new(x, y, w, h), text, role })
    }

    fn finish(mut self, margin: f32) -> Self {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut add = |x: f32, y: f32| {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        };
        for b in self.groups.iter().chain(self.boxes.iter()) {
            add(b.rect.x, b.rect.y);
            add(b.rect.right(), b.rect.bottom());
        }
        for l in &self.lines {
            for p in &l.points {
                add(p[0], p[1]);
            }
        }
        for l in &self.labels {
            let pad = if l.role == LabelRole::Edge { 5.0 } else { 0.0 };
            add(l.rect.x - pad, l.rect.y - pad);
            add(l.rect.right() + pad, l.rect.bottom() + pad);
        }
        if !min_x.is_finite() {
            return Self { width: 0.0, height: 0.0, ..self };
        }
        let dx = margin - min_x;
        let dy = margin - min_y;
        for b in self.groups.iter_mut().chain(self.boxes.iter_mut()) {
            b.rect.x += dx;
            b.rect.y += dy;
        }
        for l in &mut self.lines {
            for p in &mut l.points {
                p[0] += dx;
                p[1] += dy;
            }
        }
        for l in &mut self.labels {
            l.rect.x += dx;
            l.rect.y += dy;
        }
        self.width = max_x - min_x + 2.0 * margin;
        self.height = max_y - min_y + 2.0 * margin;
        self
    }
}

/// A parsed Mermaid diagram.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Diagram {
    Flow(Flowchart),
    Sequence(Sequence),
}

impl Diagram {
    pub(super) fn parse(source: &str) -> Option<Self> {
        let statements = statements(source);
        let first = statements.first()?;
        let head = first.split_whitespace().next().unwrap_or_default();
        if head == "graph" || head == "flowchart" {
            parse_flowchart(&statements).map(Self::Flow)
        } else if head == "sequenceDiagram" {
            parse_sequence(&statements).map(Self::Sequence)
        } else {
            None
        }
    }

    pub(super) fn view(&self, p: &Pal, max_width: f32) -> El {
        let scene = match self {
            Self::Flow(flow) => layout_flowchart(flow),
            Self::Sequence(seq) => layout_sequence(seq),
        };
        render_scene(&scene, p, max_width)
    }
}

// ---------------------------------------------------------------------------
// Source tokenisation shared by both diagram types.

fn statements(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        let line = trimmed.split("%%").next().unwrap_or(trimmed).trim();
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        let mut depth = 0i32;
        let mut quote: Option<u8> = None;
        let mut start = 0;
        for (i, &b) in bytes.iter().enumerate() {
            if let Some(q) = quote {
                if b == q && (i == 0 || bytes[i - 1] != b'\\') {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' | b'(' | b'{' => depth += 1,
                b']' | b')' | b'}' => depth -= 1,
                b';' if depth <= 0 => {
                    let part = line[start..i].trim();
                    if !part.is_empty() {
                        out.push(part.to_owned());
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        let part = line[start..].trim();
        if !part.is_empty() {
            out.push(part.to_owned());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Flowcharts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    TopDown,
    BottomUp,
    LeftRight,
    RightLeft,
}

impl Direction {
    fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_uppercase().as_str() {
            "TD" | "TB" => Some(Self::TopDown),
            "BT" => Some(Self::BottomUp),
            "LR" => Some(Self::LeftRight),
            "RL" => Some(Self::RightLeft),
            _ => None,
        }
    }
    fn vertical(self) -> bool {
        matches!(self, Self::TopDown | Self::BottomUp)
    }
    fn reversed(self) -> bool {
        matches!(self, Self::BottomUp | Self::RightLeft)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeShape {
    Rect,
    Rounded,
    Diamond,
    Circle,
}

#[derive(Clone, Debug, PartialEq)]
struct FlowNode {
    id: String,
    label: String,
    shape: NodeShape,
}

#[derive(Clone, Debug, PartialEq)]
struct FlowEdge {
    from: usize,
    to: usize,
    label: Option<String>,
    kind: LineKind,
    start_arrow: bool,
    end_arrow: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Subgraph {
    title: String,
    nodes: Vec<usize>,
    parent: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Flowchart {
    direction: Direction,
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
    subgraphs: Vec<Subgraph>,
}

impl Flowchart {
    fn node_index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }
}

fn parse_flowchart(statements: &[String]) -> Option<Flowchart> {
    let first = statements.first()?;
    let mut words = first.split_whitespace();
    let head = words.next()?;
    if head != "graph" && head != "flowchart" {
        return None;
    }
    let direction = words.next().and_then(Direction::parse).unwrap_or(Direction::TopDown);
    let mut flow = Flowchart { direction, nodes: Vec::new(), edges: Vec::new(), subgraphs: Vec::new() };
    let mut active: Vec<usize> = Vec::new();
    for stmt in &statements[1..] {
        let lower = stmt.to_ascii_lowercase();
        if lower == "subgraph" || lower.starts_with("subgraph ") {
            let rest = stmt[8..].trim();
            let (title, id) = parse_subgraph_title(rest);
            let parent = active.last().copied();
            let index = flow.subgraphs.len();
            flow.subgraphs.push(Subgraph { title: title.unwrap_or_else(|| id.clone()), nodes: Vec::new(), parent });
            active.push(index);
            continue;
        }
        if lower == "end" {
            active.pop();
            continue;
        }
        if lower.starts_with("direction ")
            || lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("click ")
            || lower.starts_with("acctitle")
            || lower.starts_with("accdescr")
        {
            continue;
        }
        parse_flow_statement(stmt, &mut flow, &active);
    }
    if flow.nodes.is_empty() {
        return None;
    }
    Some(flow)
}

fn parse_subgraph_title(rest: &str) -> (Option<String>, String) {
    let rest = rest.trim();
    if rest.is_empty() {
        return (None, String::new());
    }
    if let Some(open) = rest.find('[') {
        if let Some(close) = rest.rfind(']').filter(|c| *c > open) {
            let id = rest[..open].trim().to_owned();
            let title = clean_label(&rest[open + 1..close]);
            return (Some(if title.is_empty() { id.clone() } else { title }), id);
        }
    }
    (None, rest.to_owned())
}

fn parse_flow_statement(stmt: &str, flow: &mut Flowchart, active: &[usize]) {
    let mut rest = stmt.trim();
    let Some((mut left, after)) = parse_node_ref(rest, flow, active) else { return };
    rest = after.trim_start();
    loop {
        if rest.is_empty() {
            break;
        }
        let Some((op, consumed)) = parse_edge(rest) else { break };
        let after_edge = rest[consumed..].trim_start();
        let Some((right, after_node)) = parse_node_ref(after_edge, flow, active) else { break };
        flow.edges.push(FlowEdge {
            from: left,
            to: right,
            label: op.label,
            kind: op.kind,
            start_arrow: op.start_arrow,
            end_arrow: op.end_arrow,
        });
        left = right;
        rest = after_node.trim_start();
    }
}

struct EdgeOp {
    kind: LineKind,
    start_arrow: bool,
    end_arrow: bool,
    label: Option<String>,
}

fn parse_edge(s: &str) -> Option<(EdgeOp, usize)> {
    let bytes = s.as_bytes();
    let mut cursor = 0;
    let start_arrow = if bytes.first() == Some(&b'<') {
        cursor = 1;
        true
    } else {
        false
    };
    let sub = &s[cursor..];
    if sub.is_empty() {
        return None;
    }
    let first = sub.as_bytes()[0];
    if !matches!(first, b'-' | b'=') {
        return None;
    }
    let (kind, end_arrow, inline_label, consumed) = if sub.starts_with("-.") {
        parse_dotted_connector(sub)?
    } else if sub.starts_with('=') {
        parse_thick_connector(sub)?
    } else if sub.starts_with('-') {
        parse_solid_connector(sub)?
    } else {
        return None;
    };
    let mut used = cursor + consumed;
    let mut label = inline_label;
    let after = &s[used..];
    let ws = after.len() - after.trim_start().len();
    let after_ws = &after[ws..];
    if let Some(rest) = after_ws.strip_prefix('|') {
        if let Some(close) = rest.find('|') {
            let pipe = rest[..close].trim();
            if !pipe.is_empty() {
                label = Some(clean_label(pipe));
            }
            used += ws + 1 + close + 1;
        }
    }
    Some((EdgeOp { kind, start_arrow, end_arrow, label }, used))
}

fn parse_dotted_connector(sub: &str) -> Option<(LineKind, bool, Option<String>, usize)> {
    let after = &sub[2..];
    if after.starts_with("->") {
        return Some((LineKind::Dotted, true, None, 4));
    }
    if after.starts_with("-.") || after.starts_with(".->") {
        return parse_inline_terminator(sub, 2, LineKind::Dotted, ".->", ".-");
    }
    if after.starts_with('-') {
        return Some((LineKind::Dotted, false, None, 3));
    }
    parse_inline_terminator(sub, 2, LineKind::Dotted, ".->", ".-")
}

fn parse_thick_connector(sub: &str) -> Option<(LineKind, bool, Option<String>, usize)> {
    let after = &sub[2..];
    let bytes = after.as_bytes();
    if bytes.first() == Some(&b'>') {
        return Some((LineKind::Thick, true, None, 3));
    }
    if bytes.first() == Some(&b'=') {
        let mut i = 0;
        while bytes.get(i) == Some(&b'=') {
            i += 1;
        }
        let arrow = bytes.get(i) == Some(&b'>');
        return Some((LineKind::Thick, arrow, None, 2 + i + usize::from(arrow)));
    }
    parse_inline_terminator(sub, 2, LineKind::Thick, "==>", "===")
}

fn parse_solid_connector(sub: &str) -> Option<(LineKind, bool, Option<String>, usize)> {
    let dashes = sub.bytes().take_while(|b| *b == b'-').count();
    if dashes == 0 {
        return None;
    }
    let after = &sub[dashes..];
    if after.starts_with('>') {
        return Some((LineKind::Solid, true, None, dashes + 1));
    }
    if dashes >= 3 {
        return Some((LineKind::Solid, false, None, dashes));
    }
    if dashes == 2 {
        let rest_bytes = after.as_bytes();
        let mut i = 0;
        while i < rest_bytes.len() {
            if rest_bytes[i] == b'-' {
                let mut j = i;
                while j < rest_bytes.len() && rest_bytes[j] == b'-' {
                    j += 1;
                }
                let count = j - i;
                if j < rest_bytes.len() && rest_bytes[j] == b'>' && count >= 2 {
                    let label = sub[2..dashes + i].trim();
                    let label = (!label.is_empty()).then(|| clean_label(label));
                    return Some((LineKind::Solid, true, label, dashes + j + 1));
                }
                if count >= 3 {
                    let label = sub[2..dashes + i].trim();
                    let label = (!label.is_empty()).then(|| clean_label(label));
                    return Some((LineKind::Solid, false, label, dashes + j));
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    None
}

fn parse_inline_terminator(
    sub: &str,
    prefix: usize,
    kind: LineKind,
    arrow: &str,
    plain: &str,
) -> Option<(LineKind, bool, Option<String>, usize)> {
    let rest = &sub[prefix..];
    let arrow_at = rest.find(arrow);
    let plain_at = rest.find(plain);
    let (at, arrowed, len) = match (arrow_at, plain_at) {
        (Some(a), Some(p)) if a <= p => (a, true, arrow.len()),
        (Some(a), None) => (a, true, arrow.len()),
        (_, Some(p)) => (p, false, plain.len()),
        (None, None) => return None,
    };
    let label = rest[..at].trim();
    let label = (!label.is_empty()).then(|| clean_label(label));
    Some((kind, arrowed, label, prefix + at + len))
}

fn parse_node_ref<'a>(
    s: &'a str,
    flow: &mut Flowchart,
    active: &[usize],
) -> Option<(usize, &'a str)> {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = s[i..].chars().next()?;
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            i += ch.len_utf8();
        } else if ch == '-'
            && i + 1 < bytes.len()
            && s[i + 1..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            i += 1;
        } else {
            break;
        }
    }
    if i == 0 {
        return None;
    }
    let id = &s[..i];
    let mut rest = &s[i..];
    rest = rest.trim_start();
    let mut shape = None;
    let mut label = None;
    if let Some((parsed_shape, parsed_label, after)) = parse_node_shape(rest) {
        shape = Some(parsed_shape);
        label = Some(parsed_label);
        rest = after;
    }
    let mut tail = rest.trim_start();
    if tail.starts_with(":::") {
        let mut n = 3;
        while n < tail.len() {
            let ch = tail[n..].chars().next().unwrap();
            if ch.is_alphanumeric() || ch == '_' || ch == '-' {
                n += ch.len_utf8();
            } else {
                break;
            }
        }
        tail = &tail[n..];
        rest = tail;
    }
    let index = if let Some(index) = flow.node_index(id) {
        let node = &mut flow.nodes[index];
        if let Some(shape) = shape {
            node.shape = shape;
        }
        if let Some(label) = label.filter(|l| !l.is_empty()) {
            node.label = label;
        }
        index
    } else {
        let index = flow.nodes.len();
        flow.nodes.push(FlowNode {
            id: id.to_owned(),
            label: label.unwrap_or_else(|| id.to_owned()),
            shape: shape.unwrap_or(NodeShape::Rect),
        });
        for &group in active {
            flow.subgraphs[group].nodes.push(index);
        }
        index
    };
    Some((index, rest))
}

fn parse_node_shape(s: &str) -> Option<(NodeShape, String, &str)> {
    if let Some(rest) = s.strip_prefix("((") {
        if let Some(close) = rest.find("))") {
            return Some((NodeShape::Circle, clean_label(&rest[..close]), &rest[close + 2..]));
        }
    }
    if let Some(rest) = s.strip_prefix("([") {
        if let Some(close) = rest.find("])") {
            return Some((NodeShape::Rounded, clean_label(&rest[..close]), &rest[close + 2..]));
        }
    }
    if let Some(rest) = s.strip_prefix("[(") {
        if let Some(close) = rest.find(")]") {
            return Some((NodeShape::Rect, clean_label(&rest[..close]), &rest[close + 2..]));
        }
    }
    if let Some(rest) = s.strip_prefix("[[") {
        if let Some(close) = rest.find("]]") {
            return Some((NodeShape::Rect, clean_label(&rest[..close]), &rest[close + 2..]));
        }
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            return Some((NodeShape::Rect, clean_label(&rest[..close]), &rest[close + 1..]));
        }
    }
    if let Some(rest) = s.strip_prefix('(') {
        if let Some(close) = rest.find(')') {
            return Some((NodeShape::Rounded, clean_label(&rest[..close]), &rest[close + 1..]));
        }
    }
    if let Some(rest) = s.strip_prefix("{{") {
        if let Some(close) = rest.find("}}") {
            return Some((NodeShape::Diamond, clean_label(&rest[..close]), &rest[close + 2..]));
        }
    }
    if let Some(rest) = s.strip_prefix('{') {
        if let Some(close) = rest.find('}') {
            return Some((NodeShape::Diamond, clean_label(&rest[..close]), &rest[close + 1..]));
        }
    }
    None
}

fn clean_label(raw: &str) -> String {
    let mut label = raw.trim().to_owned();
    if (label.starts_with('"') && label.ends_with('"') && label.len() >= 2)
        || (label.starts_with('\'') && label.ends_with('\'') && label.len() >= 2)
    {
        label = label[1..label.len() - 1].to_owned();
    }
    label
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n")
        .replace("<BR/>", "\n")
        .replace("<BR>", "\n")
        .trim()
        .to_owned()
}

// ---------------------------------------------------------------------------
// Flowchart layout.

const FLOW_MARGIN: f32 = 10.0;
const MAX_LABEL_W: f32 = 190.0;
const MAX_CIRCLE_LABEL_W: f32 = 110.0;
const NODE_GAP: f32 = 40.0;
const RANK_GAP: f32 = 54.0;

struct FlowBoxes {
    rects: Vec<Rect>,
    shapes: Vec<BoxShape>,
    labels: Vec<String>,
}

fn flow_node_boxes(flow: &Flowchart) -> FlowBoxes {
    let mut rects = Vec::with_capacity(flow.nodes.len());
    let mut shapes = Vec::with_capacity(flow.nodes.len());
    let mut labels = Vec::with_capacity(flow.nodes.len());
    for node in &flow.nodes {
        let label = if node.label.is_empty() { node.id.clone() } else { node.label.clone() };
        let (shape, max_w) = match node.shape {
            NodeShape::Circle => (BoxShape::Ellipse, MAX_CIRCLE_LABEL_W),
            NodeShape::Diamond => (BoxShape::Diamond, MAX_LABEL_W),
            NodeShape::Rounded => (BoxShape::Rounded(12), MAX_LABEL_W),
            NodeShape::Rect => (BoxShape::Rounded(4), MAX_LABEL_W),
        };
        let (tw, th) = measure_label(&label, LabelRole::Node, max_w);
        let (w, h) = match node.shape {
            NodeShape::Rect => ((tw + 32.0).max(60.0), (th + 18.0).max(38.0)),
            NodeShape::Rounded => ((tw + 36.0).max(68.0), (th + 18.0).max(38.0)),
            NodeShape::Diamond => ((tw * 1.65 + 30.0).max(84.0), (th * 1.7 + 22.0).max(58.0)),
            NodeShape::Circle => {
                let d = (tw.max(th) + 28.0).max(56.0);
                (d, d)
            }
        };
        rects.push(Rect::new(0.0, 0.0, w, h));
        shapes.push(shape);
        labels.push(label);
    }
    FlowBoxes { rects, shapes, labels }
}

fn flow_layers(flow: &Flowchart) -> Vec<usize> {
    let n = flow.nodes.len();
    let mut adj = vec![Vec::new(); n];
    for edge in &flow.edges {
        if edge.from != edge.to {
            adj[edge.from].push(edge.to);
        }
    }
    let mut color = vec![0u8; n];
    let mut order = Vec::with_capacity(n);
    let mut back = rustc_hash::FxHashSet::default();
    fn dfs(
        u: usize,
        adj: &[Vec<usize>],
        color: &mut [u8],
        order: &mut Vec<usize>,
        back: &mut rustc_hash::FxHashSet<(usize, usize)>,
    ) {
        color[u] = 1;
        for &v in &adj[u] {
            if color[v] == 1 {
                back.insert((u, v));
            } else if color[v] == 0 {
                dfs(v, adj, color, order, back);
            }
        }
        color[u] = 2;
        order.push(u);
    }
    for u in 0..n {
        if color[u] == 0 {
            dfs(u, &adj, &mut color, &mut order, &mut back);
        }
    }
    let mut layer = vec![0usize; n];
    for &u in order.iter().rev() {
        for &v in &adj[u] {
            if !back.contains(&(u, v)) {
                layer[v] = layer[v].max(layer[u] + 1);
            }
        }
    }
    layer
}

fn layout_flowchart(flow: &Flowchart) -> Scene {
    let boxes = flow_node_boxes(flow);
    let layers = flow_layers(flow);
    let max_layer = layers.iter().copied().max().unwrap_or(0);
    let mut layer_nodes = vec![Vec::new(); max_layer + 1];
    for (i, &l) in layers.iter().enumerate() {
        layer_nodes[l].push(i);
    }
    let vertical = flow.direction.vertical();
    let reversed = flow.direction.reversed();

    let mut rects = boxes.rects.clone();
    if vertical {
        let widths: Vec<f32> = layer_nodes
            .iter()
            .map(|nodes| nodes.iter().map(|&i| rects[i].w).sum::<f32>() + NODE_GAP * nodes.len().saturating_sub(1) as f32)
            .collect();
        let heights: Vec<f32> = layer_nodes
            .iter()
            .map(|nodes| nodes.iter().map(|&i| rects[i].h).fold(0.0, f32::max))
            .collect();
        let overall_w = widths.iter().copied().fold(0.0, f32::max);
        if !reversed {
            let mut y = 0.0;
            for (li, nodes) in layer_nodes.iter().enumerate() {
                let mut x = (overall_w - widths[li]) / 2.0;
                for &i in nodes {
                    let (w, h) = (rects[i].w, rects[i].h);
                    rects[i].x = x;
                    rects[i].y = y + (heights[li] - h) / 2.0;
                    x += w + NODE_GAP;
                }
                y += heights[li] + RANK_GAP;
            }
        } else {
            let total_h: f32 = heights.iter().sum::<f32>() + RANK_GAP * max_layer as f32;
            let mut remaining = total_h;
            for (li, nodes) in layer_nodes.iter().enumerate() {
                remaining -= heights[li];
                let row_y = remaining;
                let mut x = (overall_w - widths[li]) / 2.0;
                for &i in nodes {
                    let (w, h) = (rects[i].w, rects[i].h);
                    rects[i].x = x;
                    rects[i].y = row_y + (heights[li] - h) / 2.0;
                    x += w + NODE_GAP;
                }
                if li < max_layer {
                    remaining -= RANK_GAP;
                }
            }
        }
    } else {
        let heights: Vec<f32> = layer_nodes
            .iter()
            .map(|nodes| nodes.iter().map(|&i| rects[i].h).sum::<f32>() + NODE_GAP * nodes.len().saturating_sub(1) as f32)
            .collect();
        let widths: Vec<f32> = layer_nodes
            .iter()
            .map(|nodes| nodes.iter().map(|&i| rects[i].w).fold(0.0, f32::max))
            .collect();
        let overall_h = heights.iter().copied().fold(0.0, f32::max);
        if !reversed {
            let mut x = 0.0;
            for (li, nodes) in layer_nodes.iter().enumerate() {
                let mut y = (overall_h - heights[li]) / 2.0;
                for &i in nodes {
                    let (w, h) = (rects[i].w, rects[i].h);
                    rects[i].x = x + (widths[li] - w) / 2.0;
                    rects[i].y = y;
                    y += h + NODE_GAP;
                }
                x += widths[li] + RANK_GAP;
            }
        } else {
            let total_w: f32 = widths.iter().sum::<f32>() + RANK_GAP * max_layer as f32;
            let mut remaining = total_w;
            for (li, nodes) in layer_nodes.iter().enumerate() {
                remaining -= widths[li];
                let col_x = remaining;
                let mut y = (overall_h - heights[li]) / 2.0;
                for &i in nodes {
                    let (w, h) = (rects[i].w, rects[i].h);
                    rects[i].x = col_x + (widths[li] - w) / 2.0;
                    rects[i].y = y;
                    y += h + NODE_GAP;
                }
                if li < max_layer {
                    remaining -= RANK_GAP;
                }
            }
        }
    }

    let mut group_rects: Vec<Option<Rect>> = vec![None; flow.subgraphs.len()];
    for (gi, group) in flow.subgraphs.iter().enumerate().rev() {
        let mut bounds: Option<Rect> = None;
        let mut include = |r: Rect| {
            bounds = Some(match bounds {
                None => r,
                Some(b) => {
                    let x0 = b.x.min(r.x);
                    let y0 = b.y.min(r.y);
                    let x1 = b.right().max(r.right());
                    let y1 = b.bottom().max(r.bottom());
                    Rect::new(x0, y0, x1 - x0, y1 - y0)
                }
            });
        };
        for &ni in &group.nodes {
            include(rects[ni]);
        }
        for (ci, child) in flow.subgraphs.iter().enumerate() {
            if child.parent == Some(gi) {
                if let Some(r) = group_rects[ci] {
                    include(r);
                }
            }
        }
        if let Some(b) = bounds {
            group_rects[gi] = Some(Rect::new(b.x - 14.0, b.y - 30.0, b.w + 28.0, b.h + 44.0));
        }
    }

    let mut scene = Scene::new();
    for (gi, group) in flow.subgraphs.iter().enumerate() {
        if let Some(rect) = group_rects[gi] {
            scene.groups.push(BoxItem { rect, shape: BoxShape::Rounded(8), role: BoxRole::Group });
            if !group.title.is_empty() {
                if let Some(label) = scene.label_top_left(rect.x + 10.0, rect.y + 7.0, group.title.clone(), LabelRole::Group, 240.0) {
                    scene.labels.push(label);
                }
            }
        }
    }
    for edge in &flow.edges {
        let (from, to) = (rects[edge.from], rects[edge.to]);
        let points = flow_edge_points(flow.direction, from, to);
        let label = edge.label.as_deref().map(clean_label).filter(|l| !l.is_empty());
        if let Some(label) = label {
            if let Some(mid) = polyline_midpoint(&points) {
                if let Some(l) = scene.label_centered(mid[0], mid[1], label, LabelRole::Edge, MAX_LABEL_W) {
                    scene.labels.push(l);
                }
            }
        }
        scene.lines.push(LineItem {
            points,
            kind: edge.kind,
            role: LineRole::Edge,
            start_arrow: edge.start_arrow,
            end_arrow: edge.end_arrow,
        });
    }
    for (i, rect) in rects.into_iter().enumerate() {
        scene.boxes.push(BoxItem { rect, shape: boxes.shapes[i], role: BoxRole::Node });
        if let Some(label) = scene.label_centered(rect.cx(), rect.cy(), boxes.labels[i].clone(), LabelRole::Node, MAX_LABEL_W) {
            scene.labels.push(label);
        }
    }
    scene.finish(FLOW_MARGIN)
}

fn flow_edge_points(direction: Direction, from: Rect, to: Rect) -> Vec<[f32; 2]> {
    if direction.vertical() {
        if to.y >= from.bottom() - 0.5 {
            let (sx, sy) = (from.cx(), from.bottom());
            let (tx, ty) = (to.cx(), to.y);
            if (sx - tx).abs() < 1.0 {
                vec![[sx, sy], [tx, ty]]
            } else {
                let mid = (sy + ty) / 2.0;
                vec![[sx, sy], [sx, mid], [tx, mid], [tx, ty]]
            }
        } else if to.bottom() <= from.y + 0.5 {
            let side = from.right().max(to.right()) + 26.0;
            vec![
                [from.right(), from.cy()],
                [side, from.cy()],
                [side, to.cy()],
                [to.right(), to.cy()],
            ]
        } else if to.cx() >= from.cx() {
            vec![[from.right(), from.cy()], [to.x, to.cy()]]
        } else {
            vec![[from.x, from.cy()], [to.right(), to.cy()]]
        }
    } else if to.x >= from.right() - 0.5 {
        let (sx, sy) = (from.right(), from.cy());
        let (tx, ty) = (to.x, to.cy());
        if (sy - ty).abs() < 1.0 {
            vec![[sx, sy], [tx, ty]]
        } else {
            let mid = (sx + tx) / 2.0;
            vec![[sx, sy], [mid, sy], [mid, ty], [tx, ty]]
        }
    } else if to.right() <= from.x + 0.5 {
        let side = from.bottom().max(to.bottom()) + 26.0;
        vec![
            [from.cx(), from.bottom()],
            [from.cx(), side],
            [to.cx(), side],
            [to.cx(), to.bottom()],
        ]
    } else if to.cy() >= from.cy() {
        vec![[from.cx(), from.bottom()], [to.cx(), to.y]]
    } else {
        vec![[from.cx(), from.y], [to.cx(), to.bottom()]]
    }
}

// ---------------------------------------------------------------------------
// Sequence diagrams.

#[derive(Clone, Debug, PartialEq)]
struct Participant {
    id: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
enum SequenceEvent {
    Message { from: usize, to: usize, label: String, kind: LineKind, end_arrow: bool },
    Note { participants: Vec<usize>, text: String, placement: NotePlacement },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotePlacement {
    Over,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sequence {
    participants: Vec<Participant>,
    events: Vec<SequenceEvent>,
    autonumber: bool,
}

fn ensure_participant(participants: &mut Vec<Participant>, id: &str) -> usize {
    if let Some(index) = participants.iter().position(|p| p.id == id) {
        index
    } else {
        let index = participants.len();
        participants.push(Participant { id: id.to_owned(), name: id.to_owned() });
        index
    }
}

fn parse_sequence(statements: &[String]) -> Option<Sequence> {
    let mut seq = Sequence { participants: Vec::new(), events: Vec::new(), autonumber: false };
    let mut number = 0usize;
    for stmt in &statements[1..] {
        let lower = stmt.to_ascii_lowercase();
        if lower.starts_with("participant ") || lower.starts_with("actor ") || lower.starts_with("create ") {
            let mut rest = stmt.trim();
            let lowered = rest.to_ascii_lowercase();
            if lowered.starts_with("create ") {
                rest = rest[7..].trim();
            }
            let lowered = rest.to_ascii_lowercase();
            if lowered.starts_with("participant ") {
                rest = rest[12..].trim();
            } else if lowered.starts_with("actor ") {
                rest = rest[6..].trim();
            } else {
                continue;
            }
            let (id, name) = match rest.find(" as ") {
                Some(pos) => (rest[..pos].trim(), rest[pos + 4..].trim()),
                None => (rest.trim(), rest.trim()),
            };
            let id = id.split_whitespace().next().unwrap_or("");
            if id.is_empty() {
                continue;
            }
            let index = ensure_participant(&mut seq.participants, id);
            let p = &mut seq.participants[index];
            p.name = if name.is_empty() { id.to_owned() } else { name.to_owned() };
            continue;
        }
        if lower == "autonumber" || lower.starts_with("autonumber ") {
            seq.autonumber = true;
            continue;
        }
        if lower.starts_with("note ") || lower.starts_with("note:") {
            if let Some(event) = parse_note(stmt, &mut seq.participants) {
                seq.events.push(event);
            }
            continue;
        }
        if let Some((from, to, mut label, kind, end_arrow)) = parse_message(stmt, &mut seq.participants) {
            if seq.autonumber {
                number += 1;
                label = if label.is_empty() { format!("{number}") } else { format!("{number}. {label}") };
            }
            seq.events.push(SequenceEvent::Message { from, to, label, kind, end_arrow });
            continue;
        }
        // Control frames (`loop`, `alt`, `else`, `opt`, `rect`, `end`, ...) are ignored.
    }
    if seq.participants.is_empty() {
        return None;
    }
    Some(seq)
}

fn parse_note(stmt: &str, participants: &mut Vec<Participant>) -> Option<SequenceEvent> {
    let colon = stmt.find(':')?;
    let head = &stmt[..colon];
    let text_raw = stmt[colon + 1..].trim();
    let lower = head.to_ascii_lowercase();
    let (placement, names) = if let Some(pos) = lower.find("over") {
        (NotePlacement::Over, head[pos + 4..].trim())
    } else if let Some(pos) = lower.find("left of") {
        (NotePlacement::Left, head[pos + 7..].trim())
    } else if let Some(pos) = lower.find("right of") {
        (NotePlacement::Right, head[pos + 8..].trim())
    } else {
        return None;
    };
    let mut indices = Vec::new();
    for name in names.split(',') {
        let id = name.trim().split_whitespace().next().unwrap_or("");
        if !id.is_empty() {
            indices.push(ensure_participant(participants, id));
        }
    }
    if indices.is_empty() {
        return None;
    }
    Some(SequenceEvent::Note { participants: indices, text: clean_label(text_raw), placement })
}

type ParsedMessage = (usize, usize, String, LineKind, bool);

fn parse_message(stmt: &str, participants: &mut Vec<Participant>) -> Option<ParsedMessage> {
    const ARROWS: &[&str] = &["<<-->>", "<<->>", "-->>", "->>", "--x", "-x", "--)", "-)", "-->", "->", "<-->", "<->"];
    let mut best: Option<(usize, &str)> = None;
    for arrow in ARROWS {
        if let Some(pos) = stmt.find(arrow) {
            if best.is_none_or(|(p, a)| pos < p || (pos == p && arrow.len() > a.len())) {
                best = Some((pos, arrow));
            }
        }
    }
    let (pos, arrow) = best?;
    let left = stmt[..pos].trim().trim_end_matches(['+', '-', ' ']);
    let after = &stmt[pos + arrow.len()..];
    let (right_raw, label) = match after.split_once(':') {
        Some((a, b)) => (a.trim(), b.trim().to_owned()),
        None => (after.trim(), String::new()),
    };
    let right = right_raw.trim_start_matches(['+', '-', ' ']).split_whitespace().next().unwrap_or("");
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let from = ensure_participant(participants, left);
    let to = ensure_participant(participants, right);
    let kind = if arrow.contains("--") { LineKind::Dotted } else { LineKind::Solid };
    let end_arrow = arrow.contains('>');
    Some((from, to, label, kind, end_arrow))
}

// ---------------------------------------------------------------------------
// Sequence layout.

const SEQ_MARGIN: f32 = 12.0;

fn layout_sequence(seq: &Sequence) -> Scene {
    let n = seq.participants.len();
    let mut widths = Vec::with_capacity(n);
    let mut heights = Vec::with_capacity(n);
    for p in &seq.participants {
        let (tw, th) = measure_label(&p.name, LabelRole::Participant, 200.0);
        widths.push((tw + 28.0).max(96.0));
        heights.push((th + 16.0).max(36.0));
    }
    let box_h = heights.iter().copied().fold(36.0, f32::max);

    enum MeasuredEvent {
        Message { from: usize, to: usize, label: String, kind: LineKind, end_arrow: bool, label_w: f32, label_h: f32 },
        Note { participants: Vec<usize>, text: String, placement: NotePlacement, text_w: f32, text_h: f32 },
    }
    let mut measured = Vec::with_capacity(seq.events.len());
    let mut req = vec![vec![0.0f32; n]; n];
    for a in 0..n {
        for b in a + 1..n {
            req[a][b] = (widths[a] + widths[b]) / 2.0 + 36.0;
        }
    }
    for event in &seq.events {
        match event {
            SequenceEvent::Message { from, to, label, kind, end_arrow } => {
                let (lw, lh) = measure_label(label, LabelRole::Edge, 220.0);
                if from != to {
                    let (a, b) = if from < to { (*from, *to) } else { (*to, *from) };
                    req[a][b] = req[a][b].max(lw + 48.0);
                }
                measured.push(MeasuredEvent::Message {
                    from: *from,
                    to: *to,
                    label: label.clone(),
                    kind: *kind,
                    end_arrow: *end_arrow,
                    label_w: lw,
                    label_h: lh,
                });
            }
            SequenceEvent::Note { participants, text, placement } => {
                let (tw, th) = measure_label(text, LabelRole::Note, 240.0);
                measured.push(MeasuredEvent::Note {
                    participants: participants.clone(),
                    text: text.clone(),
                    placement: *placement,
                    text_w: tw,
                    text_h: th,
                });
            }
        }
    }
    let mut centers = vec![0.0f32; n];
    for i in 1..n {
        let mut x = centers[i - 1] + (widths[i - 1] + widths[i]) / 2.0 + 36.0;
        for j in 0..i {
            x = x.max(centers[j] + req[j][i]);
        }
        centers[i] = x;
    }

    let mut scene = Scene::new();
    let top_y = 0.0;
    let top_rects: Vec<Rect> = (0..n)
        .map(|i| Rect::new(centers[i] - widths[i] / 2.0, top_y, widths[i], box_h))
        .collect();
    let mut cursor = box_h + 22.0;
    for event in &measured {
        match event {
            MeasuredEvent::Message { from, to, label, kind, end_arrow, label_w, label_h } => {
                let arrow_y = cursor + *label_h + 10.0;
                let (x1, x2) = (centers[*from], centers[*to]);
                let points = if from == to {
                    vec![
                        [x1, arrow_y],
                        [x1 + 34.0, arrow_y],
                        [x1 + 34.0, arrow_y + 18.0],
                        [x1, arrow_y + 18.0],
                    ]
                } else {
                    vec![[x1, arrow_y], [x2, arrow_y]]
                };
                if !label.is_empty() {
                    if from == to {
                        let lx = x1 + 46.0 + label_w / 2.0;
                        if let Some(l) = scene.label_centered(lx, arrow_y + 9.0, label.clone(), LabelRole::Edge, 220.0) {
                            scene.labels.push(l);
                        }
                    } else {
                        let lx = (x1 + x2) / 2.0;
                        let ly = arrow_y - 8.0 - label_h / 2.0;
                        if let Some(l) = scene.label_centered(lx, ly, label.clone(), LabelRole::Edge, 220.0) {
                            scene.labels.push(l);
                        }
                    }
                }
                scene.lines.push(LineItem {
                    points,
                    kind: *kind,
                    role: LineRole::Edge,
                    start_arrow: false,
                    end_arrow: *end_arrow,
                });
                cursor = arrow_y + if from == to { 26.0 } else { 18.0 };
            }
            MeasuredEvent::Note { participants, text, placement, text_w, text_h } => {
                let width = (text_w + 24.0).max(90.0);
                let height = (text_h + 14.0).max(34.0);
                let min_p = participants.iter().copied().min().unwrap_or(0);
                let max_p = participants.iter().copied().max().unwrap_or(0);
                let cx = (centers[min_p] + centers[max_p]) / 2.0;
                let span = (centers[max_p] - centers[min_p]).abs();
                let x = match placement {
                    NotePlacement::Over => cx - width.max(span + 54.0) / 2.0,
                    NotePlacement::Left => centers[min_p] - width - 12.0,
                    NotePlacement::Right => centers[max_p] + 12.0,
                };
                let rect = Rect::new(
                    x,
                    cursor,
                    match placement {
                        NotePlacement::Over => width.max(span + 54.0),
                        _ => width,
                    },
                    height,
                );
                if !text.is_empty() {
                    if let Some(l) = scene.label_centered(rect.cx(), rect.cy(), text.clone(), LabelRole::Note, 240.0) {
                        scene.labels.push(l);
                    }
                }
                scene.boxes.push(BoxItem { rect, shape: BoxShape::Rounded(4), role: BoxRole::Note });
                cursor += height + 16.0;
            }
        }
    }
    let bottom_y = cursor.max(box_h + 44.0);
    for i in 0..n {
        let x = centers[i];
        let top = top_rects[i];
        let bottom = Rect::new(x - widths[i] / 2.0, bottom_y, widths[i], box_h);
        scene.lines.push(LineItem {
            points: vec![[x, top.bottom()], [x, bottom.y]],
            kind: LineKind::Dotted,
            role: LineRole::Lifeline,
            start_arrow: false,
            end_arrow: false,
        });
        scene.boxes.push(BoxItem { rect: top, shape: BoxShape::Rounded(6), role: BoxRole::Participant });
        scene.boxes.push(BoxItem { rect: bottom, shape: BoxShape::Rounded(6), role: BoxRole::Participant });
        let name = seq.participants[i].name.clone();
        if let Some(l) = scene.label_centered(top.cx(), top.cy(), name.clone(), LabelRole::Participant, 200.0) {
            scene.labels.push(l);
        }
        if let Some(l) = scene.label_centered(bottom.cx(), bottom.cy(), name, LabelRole::Participant, 200.0) {
            scene.labels.push(l);
        }
    }
    scene.finish(SEQ_MARGIN)
}

// ---------------------------------------------------------------------------
// Painting.

fn render_scene(scene: &Scene, p: &Pal, max_width: f32) -> El {
    let solid = solid_fill(p);
    let node_fill = solid.mix(p.text, if p.dark { 0.055 } else { 0.028 });
    let node_border = p.text.alpha(if p.dark { 0.28 } else { 0.22 });
    let group_fill = p.text.alpha(if p.dark { 0.025 } else { 0.02 });
    let group_border = p.text.alpha(if p.dark { 0.14 } else { 0.12 });
    let note_fill = solid.mix(p.notion_color("yellow"), if p.dark { 0.12 } else { 0.10 });
    let note_border = p.notion_color("yellow").alpha(if p.dark { 0.42 } else { 0.35 });
    let edge_color = p.text.alpha(if p.dark { 0.58 } else { 0.46 });
    let lifeline_color = p.text.alpha(if p.dark { 0.18 } else { 0.16 });

    let mut shape = Shape::new().rect([0.0, 0.0, scene.width, scene.height], solid);
    for group in &scene.groups {
        shape = add_box(shape, group, group_fill, group_border);
    }
    for line in scene.lines.iter().filter(|l| l.role == LineRole::Lifeline) {
        for segment in dash_polyline(&line.points, 4.0, 4.0) {
            shape = shape.stroke(segment, 1.0, lifeline_color);
        }
    }
    for line in scene.lines.iter().filter(|l| l.role == LineRole::Edge) {
        shape = add_edge(shape, line, edge_color);
    }
    for label in &scene.labels {
        if label.role == LabelRole::Edge {
            let r = label.rect;
            shape = shape.rounded_rect([r.x - 4.0, r.y - 1.0, r.w + 8.0, r.h + 2.0], 3.0, solid);
        }
    }
    for b in &scene.boxes {
        let (fill, border) = match b.role {
            BoxRole::Node | BoxRole::Participant => (node_fill, node_border),
            BoxRole::Note => (note_fill, note_border),
            BoxRole::Group => (group_fill, group_border),
        };
        shape = add_box(shape, b, fill, border);
    }

    let mut canvas = el()
        .key("mermaid-canvas")
        .size(scene.width, scene.height)
        .shape(shape);
    for (index, label) in scene.labels.iter().enumerate() {
        let (color, align) = match label.role {
            LabelRole::Group => (p.text_muted, Align::Start),
            _ => (p.text, Align::Center),
        };
        let r = label.rect;
        let t = text(label.text.clone())
            .key(format!("mermaid-label-{index}"))
            .font(role_font(label.role))
            .color(color)
            .align(align)
            .wrap()
            .w(r.w + 1.0)
            .h(r.h + 1.0);
        canvas = canvas.child(el().absolute(r.x, r.y).child(t));
    }
    let scale = if scene.width > max_width && max_width > 0.0 {
        (max_width / scene.width).clamp(0.3, 1.0)
    } else {
        1.0
    };
    if scale < 0.999 {
        let w = scene.width * scale;
        let h = scene.height * scale;
        el().size(w, h).child(canvas.absolute(0.0, 0.0).origin(0.0, 0.0).scale(scale))
    } else {
        canvas
    }
}

fn add_box(shape: Shape, b: &BoxItem, fill: Color, border: Color) -> Shape {
    match b.shape {
        BoxShape::Rounded(radius) => {
            let r = radius as f32;
            let path = rounded_rect_path(b.rect, r);
            shape.fill_path(&path, fill).stroke_path(&path, 1.2, LineCap::Round, border)
        }
        BoxShape::Diamond => {
            let r = b.rect;
            let points = vec![[r.cx(), r.y], [r.right(), r.cy()], [r.cx(), r.bottom()], [r.x, r.cy()]];
            shape.fill(points.clone(), fill).stroke_with(points, true, 1.2, LineCap::Round, border)
        }
        BoxShape::Ellipse => {
            let points = ellipse_points(b.rect, 40);
            shape.fill(points.clone(), fill).stroke_with(points, true, 1.2, LineCap::Round, border)
        }
    }
}

fn add_edge(shape: Shape, line: &LineItem, color: Color) -> Shape {
    let width = match line.kind {
        LineKind::Thick => 2.6,
        _ => 1.4,
    };
    let draw_points = trim_for_arrows(&line.points, line.start_arrow, line.end_arrow, 6.0);
    let mut shape = shape;
    if line.kind == LineKind::Dotted {
        for segment in dash_polyline(&draw_points, 5.0, 4.0) {
            shape = shape.stroke(segment, width, color);
        }
    } else if draw_points.len() >= 2 {
        shape = shape.stroke(draw_points, width, color);
    }
    if line.end_arrow {
        if let Some(head) = arrow_head(&line.points, true) {
            shape = shape.fill(head, color);
        }
    }
    if line.start_arrow {
        if let Some(head) = arrow_head(&line.points, false) {
            shape = shape.fill(head, color);
        }
    }
    shape
}

fn rounded_rect_path(r: Rect, radius: f32) -> RunePath {
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let radius = radius.max(0.0).min(r.w / 2.0).min(r.h / 2.0);
    if radius <= 0.1 {
        return RunePath::new().polygon([[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    }
    let k = radius * 0.552_284_8;
    RunePath::new()
        .move_to([x0 + radius, y0])
        .line_to([x1 - radius, y0])
        .cubic_to([x1 - radius + k, y0], [x1, y0 + radius - k], [x1, y0 + radius])
        .line_to([x1, y1 - radius])
        .cubic_to([x1, y1 - radius + k], [x1 - radius + k, y1], [x1 - radius, y1])
        .line_to([x0 + radius, y1])
        .cubic_to([x0 + radius - k, y1], [x0, y1 - radius + k], [x0, y1 - radius])
        .line_to([x0, y0 + radius])
        .cubic_to([x0, y0 + radius - k], [x0 + radius - k, y0], [x0 + radius, y0])
        .close()
}

fn ellipse_points(r: Rect, count: usize) -> Vec<[f32; 2]> {
    (0..count)
        .map(|i| {
            let angle = i as f32 / count as f32 * TAU;
            [r.cx() + r.w / 2.0 * angle.cos(), r.cy() + r.h / 2.0 * angle.sin()]
        })
        .collect()
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn dash_polyline(points: &[[f32; 2]], on: f32, off: f32) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut current: Vec<[f32; 2]> = Vec::new();
    let mut drawing = true;
    let mut remaining = on;
    for segment in points.windows(2) {
        let (a, b) = (segment[0], segment[1]);
        let len = dist(a, b);
        if len < 1e-3 {
            continue;
        }
        let mut t = 0.0;
        while t < len {
            let step = remaining.min(len - t);
            let p0 = lerp(a, b, t / len);
            let p1 = lerp(a, b, (t + step) / len);
            if drawing {
                if current.is_empty() {
                    current.push(p0);
                }
                current.push(p1);
            }
            t += step;
            remaining -= step;
            if remaining <= 1e-4 {
                if drawing && current.len() >= 2 {
                    out.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                drawing = !drawing;
                remaining = if drawing { on } else { off };
            }
        }
    }
    if current.len() >= 2 {
        out.push(current);
    }
    out
}

fn trim_for_arrows(points: &[[f32; 2]], start: bool, end: bool, trim: f32) -> Vec<[f32; 2]> {
    let mut points = points.to_vec();
    if points.len() < 2 {
        return points;
    }
    if start {
        let (a, b) = (points[0], points[1]);
        let len = dist(a, b);
        if len > 1e-3 {
            points[0] = lerp(a, b, (trim / len).min(0.45));
        }
    }
    if end {
        let n = points.len();
        let (a, b) = (points[n - 1], points[n - 2]);
        let len = dist(a, b);
        if len > 1e-3 {
            points[n - 1] = lerp(a, b, (trim / len).min(0.45));
        }
    }
    points
}

fn arrow_head(points: &[[f32; 2]], at_end: bool) -> Option<Vec<[f32; 2]>> {
    if points.len() < 2 {
        return None;
    }
    let (tip, prev) = if at_end {
        (points[points.len() - 1], points[points.len() - 2])
    } else {
        (points[0], points[1])
    };
    let len = dist(prev, tip);
    if len < 1e-3 {
        return None;
    }
    let dir = [(tip[0] - prev[0]) / len, (tip[1] - prev[1]) / len];
    let base = [tip[0] - dir[0] * 7.0, tip[1] - dir[1] * 7.0];
    let perp = [-dir[1] * 3.4, dir[0] * 3.4];
    Some(vec![
        tip,
        [base[0] + perp[0], base[1] + perp[1]],
        [base[0] - perp[0], base[1] - perp[1]],
    ])
}

fn polyline_midpoint(points: &[[f32; 2]]) -> Option<[f32; 2]> {
    if points.is_empty() {
        return None;
    }
    if points.len() == 1 {
        return Some(points[0]);
    }
    let total: f32 = points.windows(2).map(|w| dist(w[0], w[1])).sum();
    if total <= 1e-3 {
        return Some(points[0]);
    }
    let mut target = total / 2.0;
    for w in points.windows(2) {
        let len = dist(w[0], w[1]);
        if target <= len && len > 1e-3 {
            return Some(lerp(w[0], w[1], target / len));
        }
        target -= len;
    }
    Some(points[points.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_rects(scene: &Scene) -> Vec<Rect> {
        scene
            .boxes
            .iter()
            .filter(|b| b.role == BoxRole::Node)
            .map(|b| b.rect)
            .collect()
    }

    #[test]
    fn preview_format_defaults_to_preview() {
        assert_eq!(PreviewFormat::parse(""), PreviewFormat::Preview);
        assert_eq!(PreviewFormat::parse("preview"), PreviewFormat::Preview);
        assert_eq!(PreviewFormat::parse("split"), PreviewFormat::Split);
        assert_eq!(PreviewFormat::parse("CODE"), PreviewFormat::Code);
        assert_eq!(PreviewFormat::parse("unknown"), PreviewFormat::Preview);
    }

    #[test]
    fn parses_flowchart_nodes_shapes_and_edges() {
        let diagram = Diagram::parse(
            "graph TD\nA[Start] --> B{Is it?}\nB -->|Yes| C((Done))\nB -.-> D(Rounded)\nC ==> E[End]\nD --- E",
        )
        .expect("flowchart parses");
        let Diagram::Flow(flow) = diagram else { panic!("expected flowchart") };
        assert_eq!(flow.direction, Direction::TopDown);
        assert_eq!(flow.nodes.len(), 5);
        assert_eq!(flow.nodes[0].label, "Start");
        assert_eq!(flow.nodes[0].shape, NodeShape::Rect);
        assert_eq!(flow.nodes[1].shape, NodeShape::Diamond);
        assert_eq!(flow.nodes[2].shape, NodeShape::Circle);
        assert_eq!(flow.nodes[3].shape, NodeShape::Rounded);
        assert_eq!(flow.nodes[4].label, "End");
        assert_eq!(flow.edges.len(), 5);
        assert_eq!(flow.edges[0].kind, LineKind::Solid);
        assert!(flow.edges[0].end_arrow);
        assert_eq!(flow.edges[1].label.as_deref(), Some("Yes"));
        assert_eq!(flow.edges[2].kind, LineKind::Dotted);
        assert!(flow.edges[2].end_arrow);
        assert_eq!(flow.edges[3].kind, LineKind::Thick);
        assert_eq!(flow.edges[4].kind, LineKind::Solid);
        assert!(!flow.edges[4].end_arrow);
    }

    #[test]
    fn parses_inline_edge_labels_and_chains() {
        let diagram = Diagram::parse(
            "flowchart LR\nA -- goes to --> B -. dotted .-> C == thick ==> D\nA --> B --> C",
        )
        .expect("flowchart parses");
        let Diagram::Flow(flow) = diagram else { panic!("expected flowchart") };
        assert_eq!(flow.direction, Direction::LeftRight);
        assert_eq!(flow.nodes.len(), 4);
        assert_eq!(flow.edges.len(), 5);
        assert_eq!(flow.edges[0].label.as_deref(), Some("goes to"));
        assert!(flow.edges[0].end_arrow);
        assert_eq!(flow.edges[1].kind, LineKind::Dotted);
        assert_eq!(flow.edges[1].label.as_deref(), Some("dotted"));
        assert_eq!(flow.edges[2].kind, LineKind::Thick);
        assert_eq!(flow.edges[2].label.as_deref(), Some("thick"));
        assert_eq!((flow.edges[3].from, flow.edges[3].to), (0, 1));
        assert_eq!((flow.edges[4].from, flow.edges[4].to), (1, 2));
    }

    #[test]
    fn layered_layout_places_td_and_lr_in_ranks() {
        let Diagram::Flow(td) = Diagram::parse("graph TD\nA --> B\nA --> C\nB --> D\nC --> D").unwrap() else { panic!() };
        let scene = layout_flowchart(&td);
        let rects = node_rects(&scene);
        assert_eq!(rects.len(), 4);
        assert!(rects[0].y + rects[0].h < rects[1].y);
        assert!((rects[1].y - rects[2].y).abs() < 0.01);
        assert!(rects[3].y > rects[1].y + rects[1].h);
        assert!((rects[1].x - rects[2].x).abs() > rects[1].w);
        assert!(scene.lines.iter().all(|l| l.role == LineRole::Edge && l.points.len() >= 2));
        assert!(scene.width > 0.0 && scene.height > 0.0);

        let Diagram::Flow(lr) = Diagram::parse("graph LR\nA --> B --> C").unwrap() else { panic!() };
        let scene = layout_flowchart(&lr);
        let rects = node_rects(&scene);
        assert!(rects[0].x + rects[0].w < rects[1].x);
        assert!(rects[1].x + rects[1].w < rects[2].x);
    }

    #[test]
    fn layout_handles_cycles_and_reversed_directions() {
        for source in [
            "graph TD\nA --> B\nB --> C\nC --> A\nA --> A",
            "graph BT\nA --> B\nB --> C",
            "graph RL\nA --> B\nB --> C",
        ] {
            let Diagram::Flow(flow) = Diagram::parse(source).unwrap() else { panic!() };
            let scene = layout_flowchart(&flow);
            let rects = node_rects(&scene);
            assert!(rects.iter().all(|r| r.x.is_finite() && r.y.is_finite() && r.w > 0.0 && r.h > 0.0));
        }
        let Diagram::Flow(flow) = Diagram::parse("graph BT\nA --> B\nB --> C").unwrap() else { panic!() };
        let rects = node_rects(&layout_flowchart(&flow));
        assert!(rects[0].y > rects[1].y && rects[1].y > rects[2].y);
        let Diagram::Flow(flow) = Diagram::parse("graph RL\nA --> B\nB --> C").unwrap() else { panic!() };
        let rects = node_rects(&layout_flowchart(&flow));
        assert!(rects[0].x > rects[1].x && rects[1].x > rects[2].x);
    }

    #[test]
    fn subgraph_box_encloses_its_nodes() {
        let Diagram::Flow(flow) = Diagram::parse(
            "flowchart TD\nsubgraph Backend [Backend]\nA[API] --> B[DB]\nend\nC[Client] --> A",
        )
        .unwrap() else { panic!() };
        let scene = layout_flowchart(&flow);
        assert_eq!(scene.groups.len(), 1);
        let group = scene.groups[0].rect;
        let rects = node_rects(&scene);
        assert!(group.contains(rects[0].cx(), rects[0].cy()));
        assert!(group.contains(rects[1].cx(), rects[1].cy()));
        assert!(!group.contains(rects[2].cx(), rects[2].cy()));
        assert!(scene.labels.iter().any(|l| l.role == LabelRole::Group && l.text == "Backend"));
    }

    #[test]
    fn rejects_unknown_or_empty_mermaid() {
        assert!(Diagram::parse("").is_none());
        assert!(Diagram::parse("pie title Pets\n\"Dogs\": 386").is_none());
        assert!(Diagram::parse("graph TD\n%% only a comment").is_none());
    }

    #[test]
    fn sequence_diagram_layout_orders_participants_and_messages() {
        let diagram = Diagram::parse(
            "sequenceDiagram\nparticipant A as Alice\nparticipant B as Bob\nA->>B: Hello\nB-->>A: Hi back\nNote over A,B: Shared note",
        )
        .unwrap();
        let Diagram::Sequence(seq) = diagram else { panic!("expected sequence") };
        assert_eq!(seq.participants.len(), 2);
        assert_eq!(seq.participants[0].name, "Alice");
        assert_eq!(seq.events.len(), 3);
        let scene = layout_sequence(&seq);
        let participant_boxes: Vec<Rect> = scene
            .boxes
            .iter()
            .filter(|b| b.role == BoxRole::Participant)
            .map(|b| b.rect)
            .collect();
        assert_eq!(participant_boxes.len(), 4);
        let top_boxes: Vec<Rect> = scene
            .boxes
            .iter()
            .filter(|b| b.role == BoxRole::Participant && b.rect.y < participant_boxes[0].y + 1.0)
            .map(|b| b.rect)
            .collect();
        assert_eq!(top_boxes.len(), 2);
        assert!(top_boxes[0].x < top_boxes[1].x);
        let edge_lines: Vec<&LineItem> = scene.lines.iter().filter(|l| l.role == LineRole::Edge).collect();
        assert_eq!(edge_lines.len(), 2);
        assert!(edge_lines[0].points[0][1] < edge_lines[1].points[0][1]);
        assert_eq!(edge_lines[0].kind, LineKind::Solid);
        assert_eq!(edge_lines[1].kind, LineKind::Dotted);
        assert!(scene.boxes.iter().any(|b| b.role == BoxRole::Note));
        assert!(scene.labels.iter().any(|l| l.text == "Hello"));
        assert!(scene.labels.iter().any(|l| l.text == "Shared note"));
    }

    #[test]
    fn sequence_self_message_and_autonumber() {
        let diagram = Diagram::parse(
            "sequenceDiagram\nautonumber\nparticipant A\nA->>A: think\nA->>B: send",
        )
        .unwrap();
        let Diagram::Sequence(seq) = diagram else { panic!() };
        assert!(seq.autonumber);
        let scene = layout_sequence(&seq);
        let labels: Vec<&str> = scene.labels.iter().map(|l| l.text.as_str()).collect();
        assert!(labels.contains(&"1. think"));
        assert!(labels.contains(&"2. send"));
        let edge = scene.lines.iter().find(|l| l.role == LineRole::Edge).unwrap();
        assert!(edge.points.len() >= 4, "self message loops");
    }
}