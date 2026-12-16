//! TeX math rendering: a small parser and an element layout for block equations,
//! plus a compact Unicode rendering for inline equations.

use super::*;

const MATH_FAMILY: &str = "STIX Two Math";
const RBRACE: u8 = 1;
const RBRACK: u8 = 2;
const AMP: u8 = 4;
const ROWBREAK: u8 = 8;
const RIGHT: u8 = 16;
const END: u8 = 32;

/// Inline equations show a readable Unicode form instead of their TeX source.
pub(super) fn pretty(source: &str) -> String {
    let nodes = Parser::new(source).parse_all();
    let raw = pretty_nodes(&nodes);
    let mut out = String::new();
    let mut spaces = false;
    for ch in raw.trim().chars() {
        if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r' {
            spaces = true;
        } else {
            if spaces && !out.is_empty() {
                out.push(' ');
            }
            spaces = false;
            out.push(ch);
        }
    }
    out
}

/// A block equation laid out with stacked fractions, scripts, roots, matrices
/// and environments, in the same STIX math face as Notion's KaTeX.
pub(super) fn view(source: &str, p: &Pal) -> El {
    let nodes = Parser::new(source).parse_all();
    let ctx = Ctx { color: p.text, size: 20.0, display: true };
    render_nodes(&nodes, &ctx)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AtomClass {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SymStyle {
    Var,
    Roman,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum BigOp {
    Limits,
    Integral,
    Function,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FracStyle {
    Auto,
    Display,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AccentKind {
    Hat,
    Bar,
    Vec,
    Dot,
    Ddot,
    Tilde,
    Overline,
    Underline,
}

#[derive(Clone, Debug, PartialEq)]
struct Sym {
    text: String,
    kind: AtomClass,
    style: SymStyle,
    big: Option<BigOp>,
}

impl Sym {
    fn new(text: impl Into<String>, kind: AtomClass, style: SymStyle) -> Self {
        Self { text: text.into(), kind, style, big: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Empty,
    Symbol(Sym),
    Space(f32),
    Group(Vec<Node>),
    Frac { num: Box<Node>, den: Box<Node>, style: FracStyle },
    Sqrt { index: Option<Box<Node>>, body: Box<Node> },
    Script { base: Box<Node>, sup: Option<Box<Node>>, sub: Option<Box<Node>>, limits: Option<bool> },
    Delimited { left: Option<String>, right: Option<String>, body: Vec<Node> },
    Matrix { open: Option<String>, close: Option<String>, rows: Vec<Vec<Vec<Node>>> },
    Cases(Vec<Vec<Vec<Node>>>),
    Aligned(Vec<Vec<Vec<Node>>>),
    Accent { kind: AccentKind, body: Box<Node> },
}

fn symbol(text: &str, kind: AtomClass, style: SymStyle) -> Node {
    Node::Symbol(Sym::new(text, kind, style))
}

fn var(text: &str) -> Node {
    symbol(text, AtomClass::Ord, SymStyle::Var)
}

fn ord(text: &str) -> Node {
    symbol(text, AtomClass::Ord, SymStyle::Roman)
}

fn op(text: &str) -> Node {
    symbol(text, AtomClass::Op, SymStyle::Roman)
}

fn bin(text: &str) -> Node {
    symbol(text, AtomClass::Bin, SymStyle::Roman)
}

fn rel(text: &str) -> Node {
    symbol(text, AtomClass::Rel, SymStyle::Roman)
}

fn big(text: &str, big: BigOp) -> Node {
    Node::Symbol(Sym { text: text.into(), kind: AtomClass::Op, style: SymStyle::Roman, big: Some(big) })
}

fn function_limit(text: &str) -> Node {
    Node::Symbol(Sym { text: text.into(), kind: AtomClass::Op, style: SymStyle::Roman, big: Some(BigOp::Function) })
}

fn text_symbol(text: &str, style: SymStyle) -> Node {
    Node::Symbol(Sym::new(text, AtomClass::Ord, style))
}

fn char_node(c: char) -> Node {
    match c {
        '+' => bin("+"),
        '-' => bin("−"),
        '*' => bin("∗"),
        '=' | '<' | '>' => rel(&c.to_string()),
        ',' | ';' => symbol(&c.to_string(), AtomClass::Punct, SymStyle::Roman),
        '(' | '[' => symbol(&c.to_string(), AtomClass::Open, SymStyle::Roman),
        ')' | ']' => symbol(&c.to_string(), AtomClass::Close, SymStyle::Roman),
        '\'' => ord("′"),
        c if c.is_alphabetic() => var(&c.to_string()),
        c => ord(&c.to_string()),
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Char(char),
    Cmd(String),
    LBrace,
    RBrace,
    Sup,
    Sub,
    Tilde,
    Amp,
    RowBreak,
}

fn lex(source: &str) -> Vec<Tok> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '{' => out.push(Tok::LBrace),
            '}' => out.push(Tok::RBrace),
            '^' => out.push(Tok::Sup),
            '_' => out.push(Tok::Sub),
            '~' => out.push(Tok::Tilde),
            '&' => out.push(Tok::Amp),
            '\\' => {
                if i >= chars.len() {
                    out.push(Tok::Cmd(String::new()));
                    continue;
                }
                let next = chars[i];
                i += 1;
                if next.is_ascii_alphabetic() {
                    let mut name = String::new();
                    name.push(next);
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        name.push(chars[i]);
                        i += 1;
                    }
                    out.push(Tok::Cmd(name));
                } else if next == '\\' {
                    out.push(Tok::RowBreak);
                } else {
                    out.push(Tok::Cmd(next.to_string()));
                }
            }
            c => out.push(Tok::Char(c)),
        }
    }
    out
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn new(source: &str) -> Self {
        Self { toks: lex(source), pos: 0, depth: 0 }
    }

    fn parse_all(mut self) -> Vec<Node> {
        self.parse_sequence(0)
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(Tok::Char(c)) if c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn at_stop(&self, stops: u8) -> bool {
        match self.peek() {
            Some(Tok::RBrace) => stops & RBRACE != 0,
            Some(Tok::Char(']')) => stops & RBRACK != 0,
            Some(Tok::Amp) => stops & AMP != 0,
            Some(Tok::RowBreak) => stops & ROWBREAK != 0,
            Some(Tok::Cmd(s)) => {
                (s == "right" && stops & RIGHT != 0) || (s == "end" && stops & END != 0)
            }
            _ => false,
        }
    }

    fn parse_sequence(&mut self, stops: u8) -> Vec<Node> {
        if self.depth > 96 {
            if self.pos < self.toks.len() {
                self.pos += 1;
            }
            return Vec::new();
        }
        self.depth += 1;
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            if self.pos >= self.toks.len() || self.at_stop(stops) {
                break;
            }
            let node = self.parse_scripted_atom();
            if !matches!(node, Node::Empty) {
                out.push(node);
            }
        }
        self.depth -= 1;
        out
    }

    fn parse_scripted_atom(&mut self) -> Node {
        let base = self.parse_atom();
        let mut sup: Option<Node> = None;
        let mut sub: Option<Node> = None;
        let mut limits: Option<bool> = None;
        loop {
            let save = self.pos;
            self.skip_ws();
            let tok = self.peek().cloned();
            match tok {
                Some(Tok::Sup) => {
                    self.pos += 1;
                    let arg = self.parse_argument();
                    sup = Some(match sup.take() {
                        Some(prev) => Node::Group(vec![prev, arg]),
                        None => arg,
                    });
                }
                Some(Tok::Sub) => {
                    self.pos += 1;
                    let arg = self.parse_argument();
                    sub = Some(match sub.take() {
                        Some(prev) => Node::Group(vec![prev, arg]),
                        None => arg,
                    });
                }
                Some(Tok::Char('\'')) => {
                    self.pos += 1;
                    let prime = ord("′");
                    sup = Some(match sup.take() {
                        Some(prev) => Node::Group(vec![prev, prime]),
                        None => prime,
                    });
                }
                Some(Tok::Cmd(name)) if name == "limits" => {
                    self.pos += 1;
                    limits = Some(true);
                }
                Some(Tok::Cmd(name)) if name == "nolimits" => {
                    self.pos += 1;
                    limits = Some(false);
                }
                _ => {
                    self.pos = save;
                    break;
                }
            }
        }
        if sup.is_none() && sub.is_none() {
            return base;
        }
        Node::Script { base: Box::new(base), sup: sup.map(Box::new), sub: sub.map(Box::new), limits }
    }

    fn parse_argument(&mut self) -> Node {
        self.skip_ws();
        match self.peek() {
            Some(Tok::LBrace) => {
                self.pos += 1;
                let inner = self.parse_sequence(RBRACE);
                if matches!(self.peek(), Some(Tok::RBrace)) {
                    self.pos += 1;
                }
                Node::Group(inner)
            }
            Some(_) => self.parse_atom(),
            None => Node::Empty,
        }
    }

    fn parse_atom(&mut self) -> Node {
        let Some(tok) = self.peek().cloned() else {
            return Node::Empty;
        };
        self.pos += 1;
        match tok {
            Tok::Char(c) => char_node(c),
            Tok::LBrace => {
                let inner = self.parse_sequence(RBRACE);
                if matches!(self.peek(), Some(Tok::RBrace)) {
                    self.pos += 1;
                }
                Node::Group(inner)
            }
            Tok::RBrace => Node::Empty,
            Tok::Sup | Tok::Sub => Node::Empty,
            Tok::Tilde => Node::Space(0.25),
            Tok::Amp | Tok::RowBreak => Node::Empty,
            Tok::Cmd(name) => self.parse_command(&name),
        }
    }

    fn parse_command(&mut self, name: &str) -> Node {
        match name {
            "" => Node::Empty,
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_argument();
                let den = self.parse_argument();
                let style = match name {
                    "dfrac" => FracStyle::Display,
                    "tfrac" => FracStyle::Text,
                    _ => FracStyle::Auto,
                };
                Node::Frac { num: Box::new(num), den: Box::new(den), style }
            }
            "sqrt" => {
                self.skip_ws();
                let index = if matches!(self.peek(), Some(Tok::Char('['))) {
                    self.pos += 1;
                    let nodes = self.parse_sequence(RBRACK);
                    if matches!(self.peek(), Some(Tok::Char(']'))) {
                        self.pos += 1;
                    }
                    Some(Box::new(Node::Group(nodes)))
                } else {
                    None
                };
                let body = self.parse_argument();
                Node::Sqrt { index, body: Box::new(body) }
            }
            "left" => {
                let left = self.parse_delimiter();
                let body = self.parse_sequence(RIGHT);
                if matches!(self.peek(), Some(Tok::Cmd(s)) if s == "right") {
                    self.pos += 1;
                }
                let right = self.parse_delimiter();
                Node::Delimited { left, right, body }
            }
            "right" => {
                let _ = self.parse_delimiter();
                Node::Empty
            }
            "begin" => {
                let env = self.parse_env_name();
                self.parse_environment(&env)
            }
            "end" => {
                let _ = self.parse_env_name();
                Node::Empty
            }
            "text" | "textrm" | "textnormal" | "mbox" | "mathup" | "mathrm" => {
                let raw = self.parse_raw_group();
                text_symbol(&raw, SymStyle::Roman)
            }
            "textbf" | "mathbf" => {
                let raw = self.parse_raw_group();
                text_symbol(&raw, SymStyle::Bold)
            }
            "textit" | "emph" | "mathit" => {
                let raw = self.parse_raw_group();
                text_symbol(&raw, SymStyle::Var)
            }
            "mathbb" => {
                let raw = self.parse_raw_group();
                let mapped: String = raw.chars().map(double_struck).collect();
                text_symbol(&mapped, SymStyle::Roman)
            }
            "mathcal" | "mathscr" => {
                let raw = self.parse_raw_group();
                let mapped: String = raw.chars().map(script_letter).collect();
                text_symbol(&mapped, SymStyle::Roman)
            }
            "operatorname" => {
                let raw = self.parse_raw_group();
                let raw = raw.trim().to_owned();
                if is_limit_function(&raw) {
                    function_limit(&raw)
                } else {
                    op(&raw)
                }
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits"
            | "nolimits" | "nonumber" | "notag" => Node::Empty,
            "!" | "negthinspace" => Node::Space(-0.1667),
            "," | "thinspace" => Node::Space(0.1667),
            ":" | "medspace" | ">" => Node::Space(0.2222),
            ";" | "thickspace" => Node::Space(0.2778),
            " " => Node::Space(0.25),
            "quad" => Node::Space(1.0),
            "qquad" => Node::Space(2.0),
            "enspace" => Node::Space(0.5),
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" => match self.parse_delimiter() {
                Some(d) => symbol(&d, delimiter_class(&d), SymStyle::Roman),
                None => Node::Empty,
            },
            "hat" | "widehat" => self.accent(AccentKind::Hat),
            "bar" => self.accent(AccentKind::Bar),
            "overline" => self.accent(AccentKind::Overline),
            "vec" | "overrightarrow" => self.accent(AccentKind::Vec),
            "dot" => self.accent(AccentKind::Dot),
            "ddot" => self.accent(AccentKind::Ddot),
            "tilde" | "widetilde" => self.accent(AccentKind::Tilde),
            "underline" => self.accent(AccentKind::Underline),
            "{" => symbol("{", AtomClass::Open, SymStyle::Roman),
            "}" => symbol("}", AtomClass::Close, SymStyle::Roman),
            "|" => ord("‖"),
            "&" => ord("&"),
            "%" => ord("%"),
            "#" => ord("#"),
            "$" => ord("$"),
            "_" => ord("_"),
            "backslash" => ord("\\"),
            _ => match symbol_command(name) {
                Some(node) => node,
                None => ord(&format!("\\{name}")),
            },
        }
    }

    fn accent(&mut self, kind: AccentKind) -> Node {
        let body = self.parse_argument();
        Node::Accent { kind, body: Box::new(body) }
    }

    fn parse_env_name(&mut self) -> String {
        let raw = self.parse_raw_group();
        raw.trim().to_owned()
    }

    fn parse_environment(&mut self, name: &str) -> Node {
        let base = name.trim().trim_end_matches('*');
        if base == "array" {
            self.skip_ws();
            if matches!(self.peek(), Some(Tok::LBrace)) {
                let _ = self.parse_raw_group();
            }
        }
        let mut rows: Vec<Vec<Vec<Node>>> = Vec::new();
        let mut row: Vec<Vec<Node>> = Vec::new();
        loop {
            let cell = self.parse_sequence(AMP | ROWBREAK | END);
            row.push(cell);
            self.skip_ws();
            match self.peek() {
                Some(Tok::Amp) => {
                    self.pos += 1;
                }
                Some(Tok::RowBreak) => {
                    self.pos += 1;
                    self.skip_row_space();
                    rows.push(std::mem::take(&mut row));
                }
                Some(Tok::Cmd(s)) if s == "end" => {
                    self.pos += 1;
                    let _ = self.parse_env_name();
                    break;
                }
                Some(_) => {
                    if self.at_stop(END) {
                        break;
                    }
                    self.pos += 1;
                }
                None => break,
            }
        }
        if row.iter().any(|cell| !cell.is_empty()) {
            rows.push(row);
        }
        while rows.last().is_some_and(|row| row.iter().all(|cell| cell.is_empty())) {
            rows.pop();
        }
        match base {
            "cases" | "dcases" | "rcases" => Node::Cases(rows),
            "aligned" | "align" | "alignat" | "split" | "eqnarray" | "gathered" | "gather" => {
                Node::Aligned(rows)
            }
            _ => {
                let (open, close) = match base {
                    "pmatrix" => (Some("("), Some(")")),
                    "bmatrix" => (Some("["), Some("]")),
                    "Bmatrix" => (Some("{"), Some("}")),
                    "vmatrix" => (Some("|"), Some("|")),
                    "Vmatrix" => (Some("‖"), Some("‖")),
                    _ => (None, None),
                };
                Node::Matrix { open: open.map(str::to_owned), close: close.map(str::to_owned), rows }
            }
        }
    }

    fn skip_row_space(&mut self) {
        self.skip_ws();
        if matches!(self.peek(), Some(Tok::Char('['))) {
            self.pos += 1;
            while let Some(tok) = self.peek() {
                if matches!(tok, Tok::Char(']')) {
                    self.pos += 1;
                    break;
                }
                self.pos += 1;
            }
        }
    }

    fn parse_raw_group(&mut self) -> String {
        self.skip_ws();
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            let Some(tok) = self.peek().cloned() else {
                return String::new();
            };
            self.pos += 1;
            return raw_token(&tok);
        }
        self.pos += 1;
        let mut depth = 1;
        let mut out = String::new();
        while self.pos < self.toks.len() {
            let tok = self.toks[self.pos].clone();
            self.pos += 1;
            match tok {
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                other => out.push_str(&raw_token(&other)),
            }
        }
        out
    }

    fn parse_delimiter(&mut self) -> Option<String> {
        self.skip_ws();
        let tok = self.peek()?.clone();
        self.pos += 1;
        match tok {
            Tok::Char('.') => None,
            Tok::Char(c) => Some(c.to_string()),
            Tok::Cmd(name) => {
                let d = match name.as_str() {
                    "{" => "{",
                    "}" => "}",
                    "|" => "‖",
                    "langle" => "⟨",
                    "rangle" => "⟩",
                    "lfloor" => "⌊",
                    "rfloor" => "⌋",
                    "lceil" => "⌈",
                    "rceil" => "⌉",
                    "vert" | "lvert" | "rvert" => "|",
                    "Vert" | "lVert" | "rVert" => "‖",
                    "backslash" => "\\",
                    _ => return None,
                };
                Some(d.to_owned())
            }
            _ => None,
        }
    }
}

fn raw_token(tok: &Tok) -> String {
    match tok {
        Tok::Char(c) => c.to_string(),
        Tok::LBrace | Tok::RBrace => String::new(),
        Tok::Cmd(name) => raw_command_text(name),
        Tok::Sup => "^".into(),
        Tok::Sub => "_".into(),
        Tok::Tilde => " ".into(),
        Tok::Amp => "&".into(),
        Tok::RowBreak => " ".into(),
    }
}

fn raw_command_text(name: &str) -> String {
    match name {
        "," | ":" | ";" | " " | "quad" | "qquad" | ">" => " ".into(),
        "!" => String::new(),
        "{" => "{".into(),
        "}" => "}".into(),
        "&" => "&".into(),
        "%" => "%".into(),
        "#" => "#".into(),
        "$" => "$".into(),
        "_" => "_".into(),
        "backslash" => "\\".into(),
        _ => match symbol_command(name) {
            Some(Node::Symbol(sym)) => sym.text,
            _ => format!("\\{name}"),
        },
    }
}

fn double_struck(c: char) -> char {
    match c {
        'A' => '𝔸', 'B' => '𝔹', 'C' => 'ℂ', 'D' => '𝔻', 'E' => '𝔼', 'F' => '𝔽', 'G' => '𝔾',
        'H' => 'ℍ', 'I' => '𝕀', 'J' => '𝕁', 'K' => '𝕂', 'L' => '𝕃', 'M' => '𝕄', 'N' => 'ℕ',
        'O' => '𝕆', 'P' => 'ℙ', 'Q' => 'ℚ', 'R' => 'ℝ', 'S' => '𝕊', 'T' => '𝕋', 'U' => '𝕌',
        'V' => '𝕍', 'W' => '𝕎', 'X' => '𝕏', 'Y' => '𝕐', 'Z' => 'ℤ',
        'a' => '𝕒', 'b' => '𝕓', 'c' => '𝕔', 'd' => '𝕕', 'e' => '𝕖', 'f' => '𝕗', 'g' => '𝕘',
        'h' => '𝕙', 'i' => '𝕚', 'j' => '𝕛', 'k' => '𝕜', 'l' => '𝕝', 'm' => '𝕞', 'n' => '𝕟',
        'o' => '𝕠', 'p' => '𝕡', 'q' => '𝕢', 'r' => '𝕣', 's' => '𝕤', 't' => '𝕥', 'u' => '𝕦',
        'v' => '𝕧', 'w' => '𝕨', 'x' => '𝕩', 'y' => '𝕪', 'z' => '𝕫',
        '0' => '𝟘', '1' => '𝟙', '2' => '𝟚', '3' => '𝟛', '4' => '𝟜', '5' => '𝟝', '6' => '𝟞',
        '7' => '𝟟', '8' => '𝟠', '9' => '𝟡',
        c => c,
    }
}

fn script_letter(c: char) -> char {
    match c {
        'A' => '𝒜', 'B' => 'ℬ', 'C' => '𝒞', 'D' => '𝒟', 'E' => 'ℰ', 'F' => 'ℱ', 'G' => '𝒢',
        'H' => 'ℋ', 'I' => 'ℐ', 'J' => '𝒥', 'K' => '𝒦', 'L' => 'ℒ', 'M' => 'ℳ', 'N' => '𝒩',
        'O' => '𝒪', 'P' => '𝒫', 'Q' => '𝒬', 'R' => 'ℛ', 'S' => '𝒮', 'T' => '𝒯', 'U' => '𝒰',
        'V' => '𝒱', 'W' => '𝒲', 'X' => '𝒳', 'Y' => '𝒴', 'Z' => '𝒵',
        c => c,
    }
}

fn is_limit_function(name: &str) -> bool {
    matches!(name, "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "Pr")
}

fn symbol_command(name: &str) -> Option<Node> {
    Some(match name {
        "alpha" => var("α"), "beta" => var("β"), "gamma" => var("γ"), "delta" => var("δ"),
        "epsilon" | "varepsilon" => var("ε"), "zeta" => var("ζ"), "eta" => var("η"),
        "theta" => var("θ"), "vartheta" => var("ϑ"), "iota" => var("ι"), "kappa" => var("κ"),
        "lambda" => var("λ"), "mu" => var("μ"), "nu" => var("ν"), "xi" => var("ξ"),
        "omicron" => var("ο"), "pi" => var("π"), "varpi" => var("ϖ"), "rho" => var("ρ"),
        "varrho" => var("ϱ"), "sigma" => var("σ"), "varsigma" => var("ς"), "tau" => var("τ"),
        "upsilon" => var("υ"), "phi" | "varphi" => var("φ"), "chi" => var("χ"),
        "psi" => var("ψ"), "omega" => var("ω"),
        "Gamma" => ord("Γ"), "Delta" => ord("Δ"), "Theta" => ord("Θ"), "Lambda" => ord("Λ"),
        "Xi" => ord("Ξ"), "Pi" => ord("Π"), "Sigma" => ord("Σ"), "Upsilon" => ord("Υ"),
        "Phi" => ord("Φ"), "Psi" => ord("Ψ"), "Omega" => ord("Ω"),
        "infty" => ord("∞"), "partial" => ord("∂"), "nabla" => ord("∇"),
        "emptyset" | "varnothing" => ord("∅"), "forall" => ord("∀"), "exists" => ord("∃"),
        "nexists" => ord("∄"), "neg" | "lnot" => ord("¬"), "hbar" => ord("ℏ"), "ell" => ord("ℓ"),
        "prime" => ord("′"), "angle" => ord("∠"), "measuredangle" => ord("∡"),
        "triangle" => ord("△"), "square" => ord("□"), "blacksquare" => ord("■"),
        "blacktriangle" => ord("▲"), "checkmark" => ord("✓"), "degree" => ord("°"),
        "ldots" | "dots" => ord("…"), "cdots" => ord("⋯"), "vdots" => ord("⋮"), "ddots" => ord("⋱"),
        "aleph" => ord("ℵ"), "beth" => ord("ℶ"), "gimel" => ord("ℷ"), "wp" => ord("℘"),
        "Re" => ord("ℜ"), "Im" => ord("ℑ"), "mho" => ord("℧"), "surd" => ord("√"),
        "top" => ord("⊤"), "bot" => ord("⊥"), "flat" => ord("♭"), "natural" => ord("♮"),
        "sharp" => ord("♯"), "clubsuit" => ord("♣"), "diamondsuit" => ord("♢"),
        "heartsuit" => ord("♡"), "spadesuit" => ord("♠"), "S" => ord("§"), "P" => ord("¶"),
        "copyright" => ord("©"), "pounds" => ord("£"), "euro" => ord("€"), "yen" => ord("¥"),
        "cent" => ord("¢"), "dag" => ord("†"), "ddag" => ord("‡"),
        "le" | "leq" => rel("≤"), "ge" | "geq" => rel("≥"), "ne" | "neq" => rel("≠"),
        "approx" => rel("≈"), "equiv" => rel("≡"), "sim" => rel("∼"), "simeq" => rel("≃"),
        "cong" => rel("≅"), "propto" => rel("∝"), "ll" => rel("≪"), "gg" => rel("≫"),
        "prec" => rel("≺"), "succ" => rel("≻"), "subset" => rel("⊂"), "subseteq" => rel("⊆"),
        "supset" => rel("⊃"), "supseteq" => rel("⊇"), "in" => rel("∈"), "notin" => rel("∉"),
        "ni" => rel("∋"), "to" | "rightarrow" => rel("→"), "leftarrow" | "gets" => rel("←"),
        "Rightarrow" | "implies" => rel("⇒"), "Leftarrow" => rel("⇐"),
        "leftrightarrow" => rel("↔"), "Leftrightarrow" | "iff" => rel("⇔"), "mapsto" => rel("↦"),
        "longrightarrow" => rel("⟶"), "longleftarrow" => rel("⟵"), "uparrow" => rel("↑"),
        "downarrow" => rel("↓"), "mid" => rel("∣"), "parallel" => rel("∥"), "perp" => rel("⊥"),
        "models" => rel("⊨"), "vdash" => rel("⊢"), "dashv" => rel("⊣"), "asymp" => rel("≍"),
        "doteq" => rel("≐"),
        "pm" => bin("±"), "mp" => bin("∓"), "times" => bin("×"), "div" => bin("÷"),
        "cdot" | "centerdot" => bin("·"), "ast" => bin("∗"), "star" => bin("⋆"), "circ" => bin("∘"),
        "bullet" => bin("•"), "oplus" => bin("⊕"), "ominus" => bin("⊖"), "otimes" => bin("⊗"),
        "oslash" => bin("⊘"), "odot" => bin("⊙"), "cup" => bin("∪"), "cap" => bin("∩"),
        "setminus" | "smallsetminus" => bin("∖"), "wedge" | "land" => bin("∧"),
        "vee" | "lor" => bin("∨"), "uplus" => bin("⊎"), "sqcap" => bin("⊓"), "sqcup" => bin("⊔"),
        "triangleleft" => bin("◁"), "triangleright" => bin("▷"), "wr" => bin("≀"),
        "diamond" => bin("⋄"), "dagger" => bin("†"), "ddagger" => bin("‡"), "amalg" => bin("⨿"),
        "sum" => big("∑", BigOp::Limits), "prod" => big("∏", BigOp::Limits),
        "coprod" => big("∐", BigOp::Limits), "bigcup" => big("⋃", BigOp::Limits),
        "bigcap" => big("⋂", BigOp::Limits), "bigoplus" => big("⨁", BigOp::Limits),
        "bigotimes" => big("⨂", BigOp::Limits), "bigvee" => big("⋁", BigOp::Limits),
        "bigwedge" => big("⋀", BigOp::Limits), "bigsqcup" => big("⨆", BigOp::Limits),
        "int" => big("∫", BigOp::Integral), "iint" => big("∬", BigOp::Integral),
        "iiint" => big("∭", BigOp::Integral), "oint" => big("∮", BigOp::Integral),
        "sin" => op("sin"), "cos" => op("cos"), "tan" => op("tan"), "cot" => op("cot"),
        "sec" => op("sec"), "csc" => op("csc"), "arcsin" => op("arcsin"),
        "arccos" => op("arccos"), "arctan" => op("arctan"), "sinh" => op("sinh"),
        "cosh" => op("cosh"), "tanh" => op("tanh"), "coth" => op("coth"), "log" => op("log"),
        "lg" => op("lg"), "ln" => op("ln"), "exp" => op("exp"), "dim" => op("dim"),
        "ker" => op("ker"), "hom" => op("hom"), "deg" => op("deg"), "arg" => op("arg"),
        "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "Pr" => {
            function_limit(name)
        }
        "langle" => symbol("⟨", AtomClass::Open, SymStyle::Roman),
        "rangle" => symbol("⟩", AtomClass::Close, SymStyle::Roman),
        "lfloor" => symbol("⌊", AtomClass::Open, SymStyle::Roman),
        "rfloor" => symbol("⌋", AtomClass::Close, SymStyle::Roman),
        "lceil" => symbol("⌈", AtomClass::Open, SymStyle::Roman),
        "rceil" => symbol("⌉", AtomClass::Close, SymStyle::Roman),
        "vert" | "lvert" | "rvert" => ord("|"),
        "Vert" | "lVert" | "rVert" => ord("‖"),
        _ => return None,
    })
}

fn delimiter_class(text: &str) -> AtomClass {
    match text {
        "(" | "[" | "{" | "⟨" | "⌊" | "⌈" => AtomClass::Open,
        ")" | "]" | "}" | "⟩" | "⌋" | "⌉" => AtomClass::Close,
        _ => AtomClass::Ord,
    }
}

fn node_class(node: &Node) -> AtomClass {
    match node {
        Node::Symbol(sym) => sym.kind,
        Node::Script { base, .. } => node_class(base),
        Node::Group(_)
        | Node::Frac { .. }
        | Node::Sqrt { .. }
        | Node::Delimited { .. }
        | Node::Matrix { .. }
        | Node::Cases(_)
        | Node::Aligned(_)
        | Node::Accent { .. }
        | Node::Space(_)
        | Node::Empty => AtomClass::Ord,
    }
}

fn effective_class(node: &Node, prev: Option<AtomClass>) -> AtomClass {
    let mut cls = node_class(node);
    if cls == AtomClass::Bin
        && matches!(prev, None | Some(AtomClass::Open | AtomClass::Rel | AtomClass::Bin | AtomClass::Punct | AtomClass::Op))
    {
        cls = AtomClass::Ord;
    }
    cls
}

fn gap_em(prev: Option<AtomClass>, curr: AtomClass) -> f32 {
    let Some(prev) = prev else {
        return 0.0;
    };
    match (prev, curr) {
        (_, AtomClass::Rel) | (AtomClass::Rel, _) => 0.28,
        (_, AtomClass::Bin) | (AtomClass::Bin, _) => 0.22,
        (AtomClass::Punct, _) => 0.16,
        (_, AtomClass::Punct) => 0.0,
        (AtomClass::Op, _) | (_, AtomClass::Op) => 0.16,
        _ => 0.0,
    }
}

#[derive(Clone, Copy)]
struct Ctx {
    color: rune::Color,
    size: f32,
    display: bool,
}

fn math_font(size: f32, weight: f32, italic: bool) -> rune::TextStyle {
    let style = rune::TextStyle::new(size, weight)
        .family(rune::Family::Named(MATH_FAMILY.into()))
        .lh(size * 1.15);
    if italic { style.italic() } else { style }
}

fn render_text(content: &str, style: SymStyle, size: f32, color: rune::Color) -> El {
    let (weight, italic) = match style {
        SymStyle::Var => (400.0, true),
        SymStyle::Roman => (400.0, false),
        SymStyle::Bold => (700.0, false),
    };
    text(content.to_owned()).font(math_font(size, weight, italic)).color(color)
}

fn render_symbol(sym: &Sym, ctx: &Ctx) -> El {
    let size = match sym.big {
        Some(BigOp::Limits) => ctx.size * 1.35,
        Some(BigOp::Integral) => ctx.size * 1.45,
        _ => ctx.size,
    };
    render_text(&sym.text, sym.style, size, ctx.color)
}

struct Run {
    text: String,
    style: SymStyle,
    margin: f32,
}

fn flush_run(out: &mut El, run: &mut Option<Run>, ctx: &Ctx) {
    if let Some(run) = run.take() {
        let mut child = render_text(&run.text, run.style, ctx.size, ctx.color);
        if run.margin > 0.0 {
            child = child.ml(run.margin);
        }
        out.push_child(child);
    }
}

fn render_nodes(nodes: &[Node], ctx: &Ctx) -> El {
    let mut out = row().items_center();
    let mut last: Option<AtomClass> = None;
    let mut run: Option<Run> = None;
    for node in nodes {
        match node {
            Node::Empty => continue,
            Node::Space(em) => {
                flush_run(&mut out, &mut run, ctx);
                if *em > 0.0 {
                    out.push_child(el().w(*em * ctx.size).h(1.0));
                }
                continue;
            }
            _ => {}
        }
        let cls = effective_class(node, last);
        let gap = gap_em(last, cls) * ctx.size;
        match node {
            Node::Symbol(sym) if sym.big.is_none() => {
                let can_merge = run.as_ref().is_some_and(|run| run.style == sym.style && gap <= 0.001);
                if can_merge {
                    if let Some(run) = run.as_mut() {
                        run.text.push_str(&sym.text);
                    }
                } else {
                    flush_run(&mut out, &mut run, ctx);
                    run = Some(Run { text: sym.text.clone(), style: sym.style, margin: gap });
                }
            }
            _ => {
                flush_run(&mut out, &mut run, ctx);
                let mut child = render_node(node, ctx);
                if gap > 0.0 {
                    child = child.ml(gap);
                }
                out.push_child(child);
            }
        }
        last = Some(cls);
    }
    flush_run(&mut out, &mut run, ctx);
    out
}

fn render_node(node: &Node, ctx: &Ctx) -> El {
    match node {
        Node::Empty => el(),
        Node::Space(em) => {
            if *em > 0.0 { el().w(*em * ctx.size).h(1.0) } else { el() }
        }
        Node::Symbol(sym) => render_symbol(sym, ctx),
        Node::Group(nodes) => render_nodes(nodes, ctx),
        Node::Frac { num, den, style } => {
            let display = match style {
                FracStyle::Display => true,
                FracStyle::Text => false,
                FracStyle::Auto => ctx.display,
            };
            let scale = if display { 0.92 } else { 0.82 };
            let child_ctx = Ctx { color: ctx.color, size: ctx.size * scale, display: false };
            let num_el = render_node(num, &child_ctx);
            let den_el = render_node(den, &child_ctx);
            let line = el().self_stretch().h(1.1).fill(ctx.color);
            col().items_center().gap(1.2)
                .child(num_el)
                .child(line)
                .child(den_el)
        }
        Node::Sqrt { index, body } => {
            let child_ctx = Ctx { color: ctx.color, size: ctx.size * 0.95, display: ctx.display };
            let body_el = render_node(body, &child_ctx);
            let height = height_units(body, ctx.display);
            let rad_size = ctx.size * (height / 1.15).max(1.0).min(3.5);
            let rad = text("√").font(math_font(rad_size, 400.0, false)).color(ctx.color);
            let mut r = row().items_center();
            if let Some(index) = index {
                let idx_ctx = Ctx { color: ctx.color, size: ctx.size * 0.55, display: false };
                let idx_el = render_node(index, &idx_ctx).offset(0.0, -ctx.size * 0.45);
                r = r.child(idx_el);
            }
            let over = col()
                .border_sides([1.2, 0.0, 0.0, 0.0], ctx.color)
                .border_layout()
                .pl(2.0)
                .pr(2.0)
                .pb(1.0)
                .child(body_el);
            r.child(rad).child(over)
        }
        Node::Script { base, sup, sub, limits } => render_script(base, sup.as_deref(), sub.as_deref(), *limits, ctx),
        Node::Delimited { left, right, body } => {
            let body_el = render_nodes(body, ctx);
            let height = nodes_height(body, ctx.display);
            let factor = (height / 1.15).max(1.0).min(4.0);
            let dsize = ctx.size * factor;
            let mut r = row().items_center();
            if let Some(left) = left {
                r = r.child(render_delim(left, dsize, ctx.color));
            }
            r = r.child(body_el);
            if let Some(right) = right {
                r = r.child(render_delim(right, dsize, ctx.color));
            }
            r
        }
        Node::Matrix { open, close, rows } => render_matrix(open.as_deref(), close.as_deref(), rows, ctx),
        Node::Cases(rows) => render_cases(rows, ctx),
        Node::Aligned(rows) => render_aligned(rows, ctx),
        Node::Accent { kind, body } => render_accent(*kind, body, ctx),
    }
}

fn render_script(base: &Node, sup: Option<&Node>, sub: Option<&Node>, limits: Option<bool>, ctx: &Ctx) -> El {
    let base_el = render_node(base, ctx);
    let script_ctx = Ctx { color: ctx.color, size: ctx.size * 0.68, display: false };
    let sup_el = sup.map(|node| render_node(node, &script_ctx));
    let sub_el = sub.map(|node| render_node(node, &script_ctx));
    let big = match base {
        Node::Symbol(sym) => sym.big,
        _ => None,
    };
    let above = match limits {
        Some(true) => true,
        Some(false) => false,
        None => ctx.display && matches!(big, Some(BigOp::Limits) | Some(BigOp::Function)),
    };
    if above {
        let mut c = col().items_center().gap(0.3);
        if let Some(sup_el) = sup_el {
            c = c.child(sup_el);
        }
        c = c.child(base_el);
        if let Some(sub_el) = sub_el {
            c = c.child(sub_el);
        }
        return c;
    }
    let mut r = row().items_center().child(base_el);
    if sup_el.is_some() || sub_el.is_some() {
        let scripts = match (sup_el, sub_el) {
            (Some(sup_el), Some(sub_el)) => col().items_start().gap(0.5).child(sup_el).child(sub_el),
            (Some(sup_el), None) => sup_el.offset(0.0, -ctx.size * 0.25),
            (None, Some(sub_el)) => sub_el.offset(0.0, ctx.size * 0.33),
            (None, None) => el(),
        };
        r = r.child(scripts);
    }
    r
}

fn render_delim(d: &str, size: f32, color: rune::Color) -> El {
    text(d.to_owned()).font(math_font(size, 400.0, false)).color(color)
}

fn render_matrix(open: Option<&str>, close: Option<&str>, rows: &[Vec<Vec<Node>>], ctx: &Ctx) -> El {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return el();
    }
    let cell_ctx = Ctx { color: ctx.color, size: ctx.size * 0.92, display: false };
    let mut grid = el().equal_columns(ncols).gaps(3.0, 10.0).items_center();
    for matrix_row in rows {
        for j in 0..ncols {
            let cell_el = match matrix_row.get(j) {
                Some(cell) if !cell.is_empty() => render_nodes(cell, &cell_ctx),
                _ => el().h(cell_ctx.size),
            };
            grid = grid.child(row().items_center().justify_center().child(cell_el));
        }
    }
    let factor = (rows.len() as f32 * 1.25 / 1.15).max(1.0).min(5.0);
    let dsize = ctx.size * factor;
    let mut r = row().items_center().gap(3.0);
    if let Some(open) = open {
        r = r.child(render_delim(open, dsize, ctx.color));
    }
    r = r.child(grid);
    if let Some(close) = close {
        r = r.child(render_delim(close, dsize, ctx.color));
    }
    r
}

fn render_cases(rows: &[Vec<Vec<Node>>], ctx: &Ctx) -> El {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return el();
    }
    let cell_ctx = Ctx { color: ctx.color, size: ctx.size * 0.95, display: false };
    let mut grid = el().equal_columns(ncols).gaps(3.0, 14.0).items_center();
    for case_row in rows {
        for j in 0..ncols {
            let cell_el = match case_row.get(j) {
                Some(cell) if !cell.is_empty() => render_nodes(cell, &cell_ctx),
                _ => el().h(cell_ctx.size),
            };
            grid = grid.child(row().items_center().justify_start().child(cell_el));
        }
    }
    let factor = ((rows.len() as f32 * 1.3 + 0.1) / 1.15).max(1.0).min(5.0);
    let brace = render_delim("{", ctx.size * factor, ctx.color);
    row().items_center().gap(4.0).child(brace).child(grid)
}

fn render_aligned(rows: &[Vec<Vec<Node>>], ctx: &Ctx) -> El {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return el();
    }
    let cell_ctx = Ctx { color: ctx.color, size: ctx.size * 0.95, display: false };
    let mut grid = el().equal_columns(ncols).gaps(4.0, 6.0).items_center();
    for aligned_row in rows {
        for j in 0..ncols {
            let cell_el = match aligned_row.get(j) {
                Some(cell) if !cell.is_empty() => render_nodes(cell, &cell_ctx),
                _ => el().h(cell_ctx.size),
            };
            let wrap = if j % 2 == 0 {
                row().w_full().justify_end().items_center()
            } else {
                row().w_full().justify_start().items_center()
            };
            grid = grid.child(wrap.child(cell_el));
        }
    }
    grid
}

fn render_accent(kind: AccentKind, body: &Node, ctx: &Ctx) -> El {
    if let Some(combining) = accent_combining(kind) {
        if let Some(mut sym) = simple_symbol(body) {
            sym.text.push(combining);
            return render_symbol(&sym, ctx);
        }
    }
    let body_el = render_node(body, ctx);
    match kind {
        AccentKind::Overline | AccentKind::Bar => {
            let line = el().self_stretch().h(1.1).fill(ctx.color);
            col().items_center().gap(0.5).child(line).child(body_el)
        }
        AccentKind::Underline => {
            let line = el().self_stretch().h(1.1).fill(ctx.color);
            col().items_center().gap(0.5).child(body_el).child(line)
        }
        _ => {
            let mark = text(accent_mark(kind))
                .font(math_font(ctx.size * 0.75, 400.0, false))
                .color(ctx.color)
                .offset(0.0, ctx.size * 0.15);
            col().items_center().gap(0.0).child(mark).child(body_el)
        }
    }
}

fn simple_symbol(node: &Node) -> Option<Sym> {
    match node {
        Node::Symbol(sym) => Some(sym.clone()),
        Node::Group(inner) => {
            let mut found = None;
            for node in inner {
                if matches!(node, Node::Empty) {
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                found = simple_symbol(node);
                found.as_ref()?;
            }
            found
        }
        _ => None,
    }
}

fn accent_combining(kind: AccentKind) -> Option<char> {
    Some(match kind {
        AccentKind::Hat => '\u{0302}',
        AccentKind::Bar => '\u{0304}',
        AccentKind::Vec => '\u{20D7}',
        AccentKind::Dot => '\u{0307}',
        AccentKind::Ddot => '\u{0308}',
        AccentKind::Tilde => '\u{0303}',
        AccentKind::Overline => '\u{0305}',
        AccentKind::Underline => '\u{0332}',
    })
}

fn accent_mark(kind: AccentKind) -> &'static str {
    match kind {
        AccentKind::Hat => "^",
        AccentKind::Bar => "¯",
        AccentKind::Vec => "→",
        AccentKind::Dot => "˙",
        AccentKind::Ddot => "¨",
        AccentKind::Tilde => "~",
        AccentKind::Overline => "¯",
        AccentKind::Underline => "_",
    }
}

fn nodes_height(nodes: &[Node], display: bool) -> f32 {
    nodes.iter().map(|n| height_units(n, display)).fold(1.15, f32::max)
}

fn height_units(node: &Node, display: bool) -> f32 {
    match node {
        Node::Empty | Node::Space(_) => 0.0,
        Node::Symbol(sym) => match sym.big {
            Some(BigOp::Limits) => 1.9,
            Some(BigOp::Integral) => 2.1,
            _ => 1.15,
        },
        Node::Group(nodes) => nodes_height(nodes, display),
        Node::Frac { num, den, style } => {
            let is_display = match style {
                FracStyle::Display => true,
                FracStyle::Text => false,
                FracStyle::Auto => display,
            };
            let scale = if is_display { 0.92 } else { 0.82 };
            let top = height_units(num, false);
            let bottom = height_units(den, false);
            2.0 * top.max(bottom) * scale + 0.25
        }
        Node::Sqrt { body, .. } => height_units(body, display) * 0.95 + 0.2,
        Node::Script { base, sup, sub, .. } => {
            let base_h = height_units(base, display);
            let has_scripts = sup.is_some() || sub.is_some();
            let is_limits = display
                && matches!(base.as_ref(), Node::Symbol(sym) if matches!(sym.big, Some(BigOp::Limits) | Some(BigOp::Function)));
            if is_limits {
                let count = usize::from(sup.is_some()) + usize::from(sub.is_some());
                base_h + count as f32 * 0.78
            } else if has_scripts {
                base_h.max(1.45)
            } else {
                base_h
            }
        }
        Node::Delimited { body, .. } => nodes_height(body, display),
        Node::Matrix { rows, .. } => rows.len() as f32 * 1.25 + 0.2,
        Node::Cases(rows) | Node::Aligned(rows) => rows.len() as f32 * 1.3 + 0.1,
        Node::Accent { body, .. } => height_units(body, display) + 0.2,
    }
}

// --- Inline (Unicode) rendering ------------------------------------------------

fn push_space(out: &mut String) {
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

fn pretty_nodes(nodes: &[Node]) -> String {
    let mut out = String::new();
    let mut last: Option<AtomClass> = None;
    for node in nodes {
        if matches!(node, Node::Empty) {
            continue;
        }
        if let Node::Space(em) = node {
            if *em > 0.05 {
                push_space(&mut out);
            }
            continue;
        }
        let cls = effective_class(node, last);
        if gap_em(last, cls) > 0.05 {
            push_space(&mut out);
        }
        match node {
            Node::Symbol(sym) => out.push_str(&sym.text),
            Node::Group(inner) => out.push_str(&pretty_nodes(inner)),
            Node::Frac { num, den, .. } => {
                out.push_str(&pretty_operand(num));
                out.push('/');
                out.push_str(&pretty_operand(den));
            }
            Node::Sqrt { index, body } => {
                if let Some(index) = index {
                    out.push_str(&pretty_node(index));
                }
                out.push('√');
                let text = pretty_node(body);
                if needs_parens_node(body) {
                    out.push('(');
                    out.push_str(&text);
                    out.push(')');
                } else {
                    out.push_str(&text);
                }
            }
            Node::Script { base, sup, sub, .. } => {
                out.push_str(&pretty_node(base));
                if let Some(sub) = sub {
                    out.push_str(&pretty_script(sub, false));
                }
                if let Some(sup) = sup {
                    out.push_str(&pretty_script(sup, true));
                }
            }
            Node::Delimited { left, right, body } => {
                if let Some(left) = left {
                    out.push_str(left);
                }
                out.push_str(&pretty_nodes(body));
                if let Some(right) = right {
                    out.push_str(right);
                }
            }
            Node::Matrix { open, close, rows } => {
                if let Some(open) = open {
                    out.push_str(open);
                }
                let rows: Vec<String> = rows
                    .iter()
                    .map(|row| row.iter().map(|cell| pretty_nodes(cell)).collect::<Vec<_>>().join(" "))
                    .collect();
                out.push_str(&rows.join(" ; "));
                if let Some(close) = close {
                    out.push_str(close);
                }
            }
            Node::Cases(rows) => {
                out.push_str("{ ");
                let rows: Vec<String> = rows
                    .iter()
                    .map(|row| row.iter().map(|cell| pretty_nodes(cell)).collect::<Vec<_>>().join(" "))
                    .collect();
                out.push_str(&rows.join(" ; "));
                out.push_str(" }");
            }
            Node::Aligned(rows) => {
                let rows: Vec<String> = rows
                    .iter()
                    .map(|row| row.iter().map(|cell| pretty_nodes(cell)).collect::<Vec<_>>().join(" "))
                    .collect();
                out.push_str(&rows.join(" ; "));
            }
            Node::Accent { kind, body } => {
                out.push_str(&pretty_node(body));
                if let Some(combining) = accent_combining(*kind) {
                    out.push(combining);
                }
            }
            Node::Space(_) | Node::Empty => {}
        }
        last = Some(cls);
    }
    out
}

fn pretty_node(node: &Node) -> String {
    pretty_nodes(std::slice::from_ref(node))
}

fn needs_parens_node(node: &Node) -> bool {
    match node {
        Node::Group(inner) => {
            let mut prev = None;
            for child in inner {
                if matches!(child, Node::Empty) {
                    continue;
                }
                if matches!(child, Node::Space(_)) {
                    return true;
                }
                let cls = effective_class(child, prev);
                if matches!(cls, AtomClass::Bin | AtomClass::Rel | AtomClass::Op) {
                    return true;
                }
                prev = Some(cls);
            }
            false
        }
        Node::Frac { .. } | Node::Delimited { .. } => true,
        _ => false,
    }
}

fn pretty_operand(node: &Node) -> String {
    let text = pretty_node(node);
    if needs_parens_node(node) {
        format!("({text})")
    } else {
        text
    }
}

fn pretty_script(node: &Node, sup: bool) -> String {
    let text = pretty_node(node);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(mapped) = map_script(&compact, sup) {
        return mapped;
    }
    let marker = if sup { '^' } else { '_' };
    if compact.chars().count() == 1 {
        format!("{marker}{compact}")
    } else {
        format!("{marker}({compact})")
    }
}

fn map_script(text: &str, sup: bool) -> Option<String> {
    let mut out = String::new();
    for ch in text.chars() {
        out.push(script_char(ch, sup)?);
    }
    Some(out)
}

fn script_char(c: char, sup: bool) -> Option<char> {
    if sup {
        Some(match c {
            '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴', '5' => '⁵',
            '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹', '+' => '⁺', '-' | '−' => '⁻',
            '=' => '⁼', '(' => '⁽', ')' => '⁾', 'a' => 'ᵃ', 'b' => 'ᵇ', 'c' => 'ᶜ',
            'd' => 'ᵈ', 'e' => 'ᵉ', 'f' => 'ᶠ', 'g' => 'ᵍ', 'h' => 'ʰ', 'i' => 'ⁱ',
            'j' => 'ʲ', 'k' => 'ᵏ', 'l' => 'ˡ', 'm' => 'ᵐ', 'n' => 'ⁿ', 'o' => 'ᵒ',
            'p' => 'ᵖ', 'r' => 'ʳ', 's' => 'ˢ', 't' => 'ᵗ', 'u' => 'ᵘ', 'v' => 'ᵛ',
            'w' => 'ʷ', 'x' => 'ˣ', 'y' => 'ʸ', 'z' => 'ᶻ', 'A' => 'ᴬ', 'B' => 'ᴮ',
            'D' => 'ᴰ', 'E' => 'ᴱ', 'G' => 'ᴳ', 'H' => 'ᴴ', 'I' => 'ᴵ', 'J' => 'ᴶ',
            'K' => 'ᴷ', 'L' => 'ᴸ', 'M' => 'ᴹ', 'N' => 'ᴺ', 'O' => 'ᴼ', 'P' => 'ᴾ',
            'R' => 'ᴿ', 'T' => 'ᵀ', 'U' => 'ᵁ', 'V' => 'ⱽ', 'W' => 'ᵂ', 'β' => 'ᵝ',
            'γ' => 'ᵞ', 'δ' => 'ᵟ', 'φ' => 'ᵠ', 'χ' => 'ᵡ', 'θ' => 'ᶿ',
            _ => return None,
        })
    } else {
        Some(match c {
            '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄', '5' => '₅',
            '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉', '+' => '₊', '-' | '−' => '₋',
            '=' => '₌', '(' => '₍', ')' => '₎', 'a' => 'ₐ', 'e' => 'ₑ', 'h' => 'ₕ',
            'i' => 'ᵢ', 'j' => 'ⱼ', 'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ',
            'o' => 'ₒ', 'p' => 'ₚ', 'r' => 'ᵣ', 's' => 'ₛ', 't' => 'ₜ', 'u' => 'ᵤ',
            'v' => 'ᵥ', 'x' => 'ₓ', 'β' => 'ᵦ', 'γ' => 'ᵧ', 'ρ' => 'ᵨ', 'φ' => 'ᵩ',
            'χ' => 'ᵪ',
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Vec<Node> {
        Parser::new(source).parse_all()
    }

    #[test]
    fn parser_groups_nested_braces_and_text() {
        let nodes = parse(r"\frac{S_{raster}}{8}");
        let Node::Frac { num, den, .. } = &nodes[0] else { panic!("fraction: {nodes:?}") };
        let Node::Group(inner) = &**num else { panic!("numerator group: {num:?}") };
        assert!(matches!(inner.as_slice(), [Node::Script { .. }]), "{num:?}");
        assert_eq!(pretty_node(den), "8");
        let nodes = parse(r"\frac{1{,}2\,\text{GB}}{8}");
        let Node::Frac { num, .. } = &nodes[0] else { panic!("fraction: {nodes:?}") };
        let text = pretty_node(num);
        assert!(text.contains("1,2") && text.contains("GB"), "{text}");
        assert!(!text.contains('{') && !text.contains('}'), "{text}");
    }

    #[test]
    fn parser_reads_scripts_and_big_operators() {
        let nodes = parse(r"\int_0^\infty x^2\,dx");
        let Node::Script { base, sup, sub, .. } = &nodes[0] else { panic!("script: {nodes:?}") };
        assert!(matches!(&**base, Node::Symbol(Sym { text, big: Some(BigOp::Integral), .. }) if text == "∫"));
        assert!(sub.is_some() && sup.is_some());
        assert_eq!(pretty(r"\sum_{i=1}^{n} i"), "∑ᵢ₌₁ⁿ i");
        assert_eq!(pretty(r"x^2 + y_1"), "x² + y₁");
    }

    #[test]
    fn parser_reads_matrices_cases_and_aligned() {
        let nodes = parse(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}");
        let Node::Matrix { open, close, rows } = &nodes[0] else { panic!("matrix: {nodes:?}") };
        assert_eq!(open.as_deref(), Some("("));
        assert_eq!(close.as_deref(), Some(")"));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(pretty_node(&Node::Group(rows[1][1].clone())), "d");

        let nodes = parse(r"f(x) = \begin{cases} 0 & x < 0 \\ x^2 & x \ge 0 \end{cases}");
        assert!(nodes.iter().any(|n| matches!(n, Node::Cases(rows) if rows.len() == 2)));
        let nodes = parse(r"\begin{aligned} a &= b + c \\ &= d \end{aligned}");
        assert!(nodes.iter().any(|n| matches!(n, Node::Aligned(rows) if rows.len() == 2 && rows[0].len() == 2)));
    }

    #[test]
    fn pretty_renders_common_tex_readably() {
        assert_eq!(pretty(r"E = mc^2"), "E = mc²");
        assert_eq!(pretty(r"\Delta t < 30\,\text{s}"), "Δt < 30 s");
        assert_eq!(pretty(r"\frac{a+b}{2}"), "(a + b)/2");
        assert_eq!(pretty(r"\sqrt{x} \leq \infty"), "√x ≤ ∞");
        assert_eq!(pretty(r"\left( x \right)"), "(x)");
        assert_eq!(
            pretty(r"S_{vektor} \approx \frac{S_{raster}}{8} = \frac{1{,}2\,\text{GB}}{8} \approx 150\,\text{MB}"),
            "Sᵥₑₖₜₒᵣ ≈ Sᵣₐₛₜₑᵣ/8 = (1,2 GB)/8 ≈ 150 MB"
        );
    }

    struct State {
        source: String,
    }

    fn view(s: &State, _: &mut rune::Cx<State>) -> El {
        row().items_center().child(
            row().key("eq").w_fit().items_center().child(super::view(&s.source, Pal::new(true))),
        )
    }

    fn rendered_size(source: &str) -> [f32; 2] {
        let mut rt = rune::Runtime::new(
            State { source: source.to_owned() },
            view,
            (900.0, 700.0),
            rune::Env::new(false, 1.0),
        );
        rt.frame(0.0);
        let rect = rt.presented("eq").map(|(rect, _)| rect).expect("equation laid out");
        [rect[2] - rect[0], rect[3] - rect[1]]
    }

    #[test]
    fn layout_stacks_fractions_roots_matrices_and_cases() {
        let simple = rendered_size("x");
        let fraction = rendered_size(r"\frac{S_{raster}}{8}");
        assert!(fraction[1] > simple[1] * 1.5, "fraction stacks: {fraction:?} vs {simple:?}");
        let matrix = rendered_size(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}");
        assert!(matrix[1] > simple[1] * 1.5, "matrix has two rows: {matrix:?}");
        assert!(matrix[0] > simple[0], "matrix is wide: {matrix:?}");
        let cases = rendered_size(r"\begin{cases} 0 & x < 0 \\ x^2 & x \ge 0 \end{cases}");
        assert!(cases[1] > simple[1] * 1.5, "cases has two rows: {cases:?}");
        let integral = rendered_size(r"\int_0^\infty x\,dx");
        assert!(integral[1] > simple[1], "integral limits are stacked: {integral:?}");
        let rich = rendered_size(r"S_{vektor} \approx \frac{S_{raster}}{8} = \frac{1{,}2\,\text{GB}}{8} \approx 150\,\text{MB}");
        assert!(rich[1] > simple[1] * 1.5, "nested fractions stack: {rich:?}");
        let delimited = rendered_size(r"\left( \frac{a}{b} \right)");
        assert!(delimited[1] > simple[1] * 1.5, "delimited fraction grows: {delimited:?}");
        let aligned = rendered_size(r"\begin{aligned} a &= b + c \\ &= d \end{aligned}");
        assert!(aligned[1] > simple[1] * 1.5, "aligned rows stack: {aligned:?}");
        // Malformed input must not panic or hang.
        let _ = rendered_size(r"\frac{1}{\sqrt[3]{x");
        let _ = rendered_size(r"\begin{pmatrix} a & b");
    }
}