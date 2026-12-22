//! A tolerant, non-recursive CSS reader: comments are blanked, top-level rules are split into selectors and declarations, at-rules are skipped whole (`sheet.rs` handles `@media` and the like before it calls this). It knows nothing about meaning; problems are only counted.
use crate::sheet::{MAX_DECLS, MAX_RULES};

/// Read a stylesheet into rules plus the number of problems skipped.
pub fn read_rules(source: &str) -> (Vec<Rule>, usize) {
    let mut chars: Vec<char> = source.chars().collect();
    let mut problems = 0;
    blank_comments(&mut chars, &mut problems);
    let rules = parse(&chars, &mut problems);
    (rules, problems)
}

pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

pub struct Rule {
    pub sels: Vec<String>,
    pub decls: Vec<Decl>,
}

fn skip_str(c: &[char], i: usize) -> usize {
    let q = c[i];
    let mut j = i + 1;
    while j < c.len() {
        match c[j] {
            '\\' => j += 2,
            ch if ch == q => return j + 1,
            '\n' => return j,
            _ => j += 1,
        }
    }
    c.len()
}

/// First index at or after `i` holding one of `targets` outside strings and `()`/`[]` nesting.
fn find(c: &[char], mut i: usize, targets: &[char]) -> usize {
    let mut depth = 0i32;
    while i < c.len() {
        match c[i] {
            '"' | '\'' => {
                i = skip_str(c, i);
                continue;
            }
            '\\' => {
                i += 2;
                continue;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            ch if depth == 0 && targets.contains(&ch) => return i,
            _ => {}
        }
        i += 1;
    }
    c.len()
}

/// Index of the `}` matching the `{` at `open`, or the input length if it never closes.
fn block_end(c: &[char], open: usize) -> usize {
    let (mut depth, mut i) = (0i32, open);
    while i < c.len() {
        match c[i] {
            '"' | '\'' => {
                i = skip_str(c, i);
                continue;
            }
            '\\' => {
                i += 2;
                continue;
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth <= 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    c.len()
}

/// Replace every comment with spaces (newlines kept so line numbers stay right).
fn blank_comments(c: &mut [char], w: &mut usize) {
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '"' | '\'' => i = skip_str(c, i),
            '\\' => i += 2,
            '/' if c.get(i + 1) == Some(&'*') => {
                let start = i;
                i += 2;
                let mut closed = false;
                while i < c.len() {
                    if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                let end = i.min(c.len());
                for ch in &mut c[start..end] {
                    if *ch != '\n' {
                        *ch = ' ';
                    }
                }
                if !closed {
                    *w += 1;
                }
            }
            _ => i += 1,
        }
    }
}

fn text(c: &[char], a: usize, b: usize) -> String {
    c[a.min(c.len())..b.min(c.len())].iter().collect()
}

fn decl(c: &[char], a: usize, b: usize, w: &mut usize) -> Option<Decl> {
    let raw = text(c, a, b);
    if raw.trim().is_empty() {
        return None;
    }
    let colon = find(&c[..b], a, &[':']);
    if colon >= b {
        *w += 1;
        return None;
    }
    let mut name = text(c, a, colon).trim().to_string();
    if !name.starts_with("--") {
        name.make_ascii_lowercase();
    }
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_')
    {
        *w += 1;
        return None;
    }
    let mut value = text(c, colon + 1, b).trim().to_string();
    let mut important = false;
    if let Some(p) = value.rfind('!')
        && value[p + 1..].trim().eq_ignore_ascii_case("important")
    {
        important = true;
        value.truncate(p);
        value = value.trim_end().to_string();
    }
    if value.is_empty() && !name.starts_with("--") {
        *w += 1;
        return None;
    }
    Some(Decl {
        name,
        value,
        important,
    })
}

fn decls(c: &[char], start: usize, end: usize, w: &mut usize) -> Vec<Decl> {
    let c = &c[..end.min(c.len())];
    let (mut out, mut i) = (vec![], start);
    while i < c.len() {
        let j = find(c, i, &[';', '{']);
        if j < c.len() && c[j] == '{' {
            *w += 1;
            i = block_end(c, j) + 1;
            continue;
        }
        out.extend(decl(c, i, j, w));
        i = j + 1;
    }
    out
}

fn selectors(c: &[char], a: usize, b: usize) -> Vec<String> {
    let c = &c[..b];
    let (mut out, mut s) = (vec![], a);
    while s <= b {
        let e = find(c, s, &[',']);
        let t = text(c, s, e).trim().to_string();
        if !t.is_empty() {
            out.push(t);
        }
        s = e + 1;
    }
    out
}

fn at_rule(c: &[char], i: usize, w: &mut usize) -> usize {
    *w += 1;
    let j = find(c, i, &[';', '{']);
    if j >= c.len() || c[j] == ';' {
        return j + 1;
    }
    block_end(c, j) + 1
}

fn parse(c: &[char], w: &mut usize) -> Vec<Rule> {
    let (mut rules, mut decl_total, mut i) = (vec![], 0usize, 0usize);
    loop {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        if i >= c.len() {
            break;
        }
        if rules.len() >= MAX_RULES || decl_total >= MAX_DECLS {
            *w += 1;
            break;
        }
        match c[i] {
            '}' => {
                *w += 1;
                i += 1;
            }
            '@' => i = at_rule(c, i, w),
            _ => {
                let open = find(c, i, &['{']);
                if open >= c.len() {
                    *w += 1;
                    break;
                }
                let end = block_end(c, open);
                let ds = decls(c, open + 1, end, w);
                decl_total += ds.len();
                rules.push(Rule {
                    sels: selectors(c, i, open),
                    decls: ds,
                });
                i = end + 1;
            }
        }
    }
    rules
}
