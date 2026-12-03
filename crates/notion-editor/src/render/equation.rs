//! A readable rendering of a block equation's TeX source: Greek letters, operators,
//! super- and subscripts, fractions and roots as Unicode (no layout engine).

pub(super) fn pretty(source: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    render(&chars, &mut i, &mut out, false);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Render until the end, or until the closing brace when `group` is set.
fn render(chars: &[char], i: &mut usize, out: &mut String, group: bool) {
    while *i < chars.len() {
        let c = chars[*i];
        *i += 1;
        match c {
            '}' if group => return,
            '{' | '}' => {}
            '\\' => command(chars, i, out),
            '^' | '_' => {
                let mut inner = String::new();
                argument(chars, i, &mut inner);
                let mapped: Option<String> = inner.chars().map(|ch| script(ch, c == '^')).collect();
                match mapped {
                    Some(mapped) => out.push_str(&mapped),
                    None => {
                        out.push(c);
                        if inner.chars().count() > 1 { out.push_str(&format!("({inner})")) } else { out.push_str(&inner) }
                    }
                }
            }
            '&' => out.push(' '),
            '~' => out.push(' '),
            '-' => out.push('−'),
            '*' => out.push('∗'),
            c => out.push(c),
        }
    }
}

/// One argument: a {group} or a single (possibly commanded) character.
fn argument(chars: &[char], i: &mut usize, out: &mut String) {
    while *i < chars.len() && chars[*i] == ' ' {
        *i += 1;
    }
    match chars.get(*i) {
        Some('{') => {
            *i += 1;
            render(chars, i, out, true);
        }
        Some('\\') => {
            *i += 1;
            command(chars, i, out);
        }
        Some(&c) => {
            *i += 1;
            out.push(c);
        }
        None => {}
    }
}

fn command(chars: &[char], i: &mut usize, out: &mut String) {
    let start = *i;
    while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
        *i += 1;
    }
    let name: String = chars[start..*i].iter().collect();
    if name.is_empty() {
        // \\, \, \; \{ …
        if let Some(&c) = chars.get(*i) {
            *i += 1;
            match c {
                '{' | '}' | '%' | '$' | '#' | '&' | '_' => out.push(c),
                '\\' => out.push_str("  "),
                _ => out.push(' '),
            }
        }
        return;
    }
    let wrap = |s: &str| if s.chars().count() > 1 { format!("({s})") } else { s.to_owned() };
    match name.as_str() {
        "frac" | "dfrac" | "tfrac" => {
            let (mut a, mut b) = (String::new(), String::new());
            argument(chars, i, &mut a);
            argument(chars, i, &mut b);
            out.push_str(&format!("{}⁄{}", wrap(&a), wrap(&b)));
        }
        "sqrt" => {
            let mut a = String::new();
            argument(chars, i, &mut a);
            out.push('√');
            out.push_str(&wrap(&a));
        }
        "text" | "mathrm" | "mathit" | "mathbf" | "operatorname" | "textbf" | "mbox" => argument(chars, i, out),
        "mathbb" => {
            let mut a = String::new();
            argument(chars, i, &mut a);
            out.extend(a.chars().map(|c| match c {
                'R' => 'ℝ', 'N' => 'ℕ', 'Z' => 'ℤ', 'Q' => 'ℚ', 'C' => 'ℂ', 'P' => 'ℙ', c => c,
            }));
        }
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle" | "limits" => {}
        "begin" | "end" => {
            let mut a = String::new();
            argument(chars, i, &mut a);
        }
        "quad" | "qquad" => out.push_str("  "),
        _ => match symbol(&name) {
            Some(s) => {
                out.push_str(s);
                if name.len() > 1 && matches!(name.as_str(), "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "lim" | "max" | "min") {
                    out.push(' ');
                }
            }
            None => {
                out.push('\\');
                out.push_str(&name);
            }
        },
    }
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α", "beta" => "β", "gamma" => "γ", "delta" => "δ", "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ", "eta" => "η", "theta" => "θ", "vartheta" => "ϑ", "iota" => "ι", "kappa" => "κ",
        "lambda" => "λ", "mu" => "μ", "nu" => "ν", "xi" => "ξ", "pi" => "π", "rho" => "ρ",
        "sigma" => "σ", "tau" => "τ", "upsilon" => "υ", "phi" | "varphi" => "φ", "chi" => "χ",
        "psi" => "ψ", "omega" => "ω", "Gamma" => "Γ", "Delta" => "Δ", "Theta" => "Θ",
        "Lambda" => "Λ", "Xi" => "Ξ", "Pi" => "Π", "Sigma" => "Σ", "Phi" => "Φ", "Psi" => "Ψ",
        "Omega" => "Ω", "infty" => "∞", "sum" => "∑", "prod" => "∏", "int" => "∫", "iint" => "∬",
        "oint" => "∮", "partial" => "∂", "nabla" => "∇", "cdot" => "·", "times" => "×", "div" => "÷",
        "pm" => "±", "mp" => "∓", "leq" | "le" => "≤", "geq" | "ge" => "≥", "neq" | "ne" => "≠",
        "approx" => "≈", "equiv" => "≡", "sim" => "∼", "propto" => "∝", "to" | "rightarrow" => "→",
        "leftarrow" => "←", "Rightarrow" | "implies" => "⇒", "Leftarrow" => "⇐",
        "leftrightarrow" => "↔", "Leftrightarrow" | "iff" => "⇔", "mapsto" => "↦", "in" => "∈",
        "notin" => "∉", "subset" => "⊂", "subseteq" => "⊆", "supset" => "⊃", "cup" => "∪",
        "cap" => "∩", "emptyset" | "varnothing" => "∅", "forall" => "∀", "exists" => "∃",
        "neg" | "lnot" => "¬", "land" | "wedge" => "∧", "lor" | "vee" => "∨", "ldots" | "dots" => "…",
        "cdots" => "⋯", "circ" => "∘", "degree" => "°", "angle" => "∠", "perp" => "⊥",
        "hbar" => "ℏ", "ell" => "ℓ", "langle" => "⟨", "rangle" => "⟩", "lfloor" => "⌊",
        "rfloor" => "⌋", "lceil" => "⌈", "rceil" => "⌉", "sin" => "sin", "cos" => "cos",
        "tan" => "tan", "log" => "log", "ln" => "ln", "exp" => "exp", "lim" => "lim", "max" => "max",
        "min" => "min", "prime" => "′", "star" => "⋆", "ast" => "∗", "bullet" => "•",
        _ => return None,
    })
}

fn script(c: char, sup: bool) -> Option<char> {
    let (from, sup_to, sub_to) = (
        "0123456789+-=()niaeoxhklmnpstijruvβγφχ−",
        "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱᵃᵉᵒˣʰᵏˡᵐⁿᵖˢᵗⁱʲʳᵘᵛᵝᵞᵠᵡ⁻",
        "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₙᵢₐₑₒₓₕₖₗₘₙₚₛₜᵢⱼᵣᵤᵥᵦᵧᵩᵪ₋",
    );
    let index = from.chars().position(|f| f == c)?;
    let target = if sup { sup_to } else { sub_to };
    target.chars().nth(index)
}

#[cfg(test)]
mod tests {
    #[test]
    fn common_tex_reads_well() {
        assert_eq!(super::pretty(r"e^{i\pi} + 1 = 0"), "e^(iπ) + 1 = 0");
        assert_eq!(super::pretty(r"x^2 + y_1"), "x² + y₁");
        assert_eq!(super::pretty(r"\frac{a+b}{2}"), "(a+b)⁄2");
        assert_eq!(super::pretty(r"\sum_{i=1}^{n} i"), "∑ᵢ₌₁ⁿ i");
        assert_eq!(super::pretty(r"\sqrt{x} \leq \infty"), "√x ≤ ∞");
    }
}
