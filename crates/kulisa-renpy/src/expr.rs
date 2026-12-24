//! Python expressions and simple statements as Luau: literals, operators, calls (keyword
//! arguments become a trailing table, as `Character("Eileen", { color = "#fff" })`), lists,
//! dicts and a few builtins. Anything else (indexing, comprehensions, methods, string
//! formatting) is reported as unsupported, so the line can be left for a person to port.

use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    /// A decoded string literal.
    Str(String),
    Num(String),
    Ident(String),
    Op(String),
    Open(char),
    Close(char),
    Comma,
    Colon,
}

pub(crate) type Result<T> = std::result::Result<T, String>;

/// Reads a Python string literal at `s[i..]` (prefixes `r`, `u`, `b`; single, double and
/// triple quotes). Returns the value and the index after it.
pub(crate) fn string_at(s: &[char], start: usize) -> Result<Option<(String, usize)>> {
    let mut i = start;
    while i < s.len() && i - start < 2 && "rRuUbBfF".contains(s[i]) {
        i += 1;
    }
    let Some(&q) = s.get(i).filter(|c| **c == '"' || **c == '\'') else { return Ok(None) };
    let prefix: String = s[start..i].iter().collect();
    if prefix.contains(['f', 'F']) {
        return Err("f-strings are not converted".into());
    }
    let raw = prefix.contains(['r', 'R']);
    let triple = s.get(i + 1) == Some(&q) && s.get(i + 2) == Some(&q);
    i += if triple { 3 } else { 1 };
    let mut out = String::new();
    loop {
        let Some(&c) = s.get(i) else { return Err("unterminated string".into()) };
        if c == q && (!triple || (s.get(i + 1) == Some(&q) && s.get(i + 2) == Some(&q))) {
            return Ok(Some((out, i + if triple { 3 } else { 1 })));
        }
        if c == '\\' && !raw {
            let n = s.get(i + 1).copied().unwrap_or('\\');
            match n {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '\n' => {}
                '\\' | '\'' | '"' => out.push(n),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
}

pub(crate) fn tokenize(src: &str) -> Result<Vec<Tok>> {
    let s: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if let Some((v, next)) = string_at(&s, i)? {
            out.push(Tok::Str(v));
            i = next;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && s.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == '.' || s[i] == '_') {
                i += 1;
            }
            out.push(Tok::Num(s[start..i].iter().filter(|c| **c != '_').collect()));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(s[start..i].iter().collect()));
            continue;
        }
        let two: String = s[i..(i + 2).min(s.len())].iter().collect();
        let three: String = s[i..(i + 3).min(s.len())].iter().collect();
        if ["**=", "//="].contains(&three.as_str()) {
            return Err(format!("`{three}` is not converted"));
        }
        if ["==", "!=", "<=", ">=", "**", "//", "+=", "-=", "*=", "/=", "%="].contains(&two.as_str()) {
            out.push(Tok::Op(two));
            i += 2;
            continue;
        }
        i += 1;
        out.push(match c {
            '(' | '[' | '{' => Tok::Open(c),
            ')' | ']' | '}' => Tok::Close(c),
            ',' => Tok::Comma,
            ':' => Tok::Colon,
            '+' | '-' | '*' | '/' | '%' | '<' | '>' | '=' | '.' => Tok::Op(c.to_string()),
            other => return Err(format!("`{other}` is not converted")),
        });
    }
    Ok(out)
}

/// A Luau string literal.
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The index of the bracket closing the one at `open`.
fn matching(toks: &[Tok], open: usize) -> Result<usize> {
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
    }
    Err("unbalanced brackets".into())
}

/// Splits at top-level commas.
pub(crate) fn split_commas(toks: &[Tok]) -> Vec<&[Tok]> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => depth -= 1,
            Tok::Comma if depth == 0 => {
                parts.push(&toks[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < toks.len() {
        parts.push(&toks[start..]);
    }
    parts
}

/// Python names with a Luau counterpart, called as functions.
fn builtin(name: &str) -> Option<&'static str> {
    Some(match name {
        "str" => "tostring",
        "float" => "tonumber",
        "int" => "math.floor",
        "abs" => "math.abs",
        "max" => "math.max",
        "min" => "math.min",
        "round" => "math.round",
        "renpy.random.randint" | "renpy.random.random" => "math.random",
        "Character" | "DynamicCharacter" => "Character",
        _ => return None,
    })
}

fn is_ident(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Luau's reserved words that are ordinary names in Python (`and`, `or`, `not`, `if`, ... are
/// keywords in both and handled where they appear).
const LUAU_KEYWORDS: &[&str] =
    &["break", "do", "elseif", "end", "false", "function", "local", "nil", "repeat", "then", "true", "until"];

/// Python's constants, which mean the same as conditions in Luau.
const CONSTANTS: &[&str] = &["True", "False", "None"];

/// What the game's names hold, as far as conditions care. Python counts 0, `""` and empty lists
/// as false and Luau as true, so a name only reads the same in both when it is only ever given
/// `True`, `False`, `None` or a comparison.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flags {
    flags: BTreeSet<String>,
    others: BTreeSet<String>,
}

impl Flags {
    /// Takes note of an assignment anywhere in the game (`value` is empty for `+=` and the like).
    pub(crate) fn assign(&mut self, name: &str, value: &str) {
        let set = if tokenize(value).is_ok_and(|t| boolean(&t)) { &mut self.flags } else { &mut self.others };
        set.insert(name.to_string());
    }

    fn has(&self, name: &str) -> bool {
        self.flags.contains(name) && !self.others.contains(name)
    }
}

/// Whether an expression can only give `True`, `False` or `None`.
fn boolean(toks: &[Tok]) -> bool {
    match toks {
        [] => false,
        [Tok::Ident(c)] => CONSTANTS.contains(&c.as_str()),
        [first, ..] => {
            !toks.iter().any(|t| ["and", "or", "if", "lambda"].iter().any(|w| word(t, w)))
                && (word(first, "not") || !comparisons(toks).1.is_empty())
        }
    }
}

fn word(t: &Tok, w: &str) -> bool {
    matches!(t, Tok::Ident(n) if n == w)
}

/// The helper `x in c` becomes (Python's membership: an item of a list, a key of a dict, or
/// part of a string). The import writes it into the game when a story uses it.
pub(crate) const IN_HELPER: &str = "renpy_in";
/// The helper that gives a value back when Python counts it as true, and `false` otherwise.
pub(crate) const TRUE_HELPER: &str = "renpy_true";

/// Converts a Python expression to Luau.
pub(crate) fn expr(src: &str, flags: &Flags) -> Result<String> {
    expr_toks(&tokenize(src)?, flags)
}

/// The same for the condition of an `if` or a choice, where only its truth matters.
pub(crate) fn condition(src: &str, flags: &Flags) -> Result<String> {
    logic(&tokenize(src)?, flags, true)
}

pub(crate) fn expr_toks(toks: &[Tok], flags: &Flags) -> Result<String> {
    logic(toks, flags, false)
}

/// Converts the operators from the loosest in: `or`, `and`, `not`, comparisons, then what they
/// work on. With `cond`, only whether the result is true matters.
fn logic(toks: &[Tok], flags: &Flags, cond: bool) -> Result<String> {
    for op in ["or", "and"] {
        let mut depth = 0;
        let parts: Vec<&[Tok]> = toks
            .split(|t| {
                match t {
                    Tok::Open(_) => depth += 1,
                    Tok::Close(_) => depth -= 1,
                    _ => {}
                }
                depth == 0 && word(t, op)
            })
            .collect();
        if parts.len() > 1 {
            // Every operand but the last only decides which one is the result.
            let last = parts.len() - 1;
            let parts: Result<Vec<String>> =
                parts.iter().enumerate().map(|(k, p)| logic(p, flags, cond || k < last)).collect();
            return Ok(parts?.join(&format!(" {op} ")));
        }
    }
    let [first, rest @ ..] = toks else { return Err("empty expression".into()) };
    if !word(first, "not") {
        return comparison(toks, flags, cond);
    }
    let inner = logic(rest, flags, true)?;
    // Python's `not` takes a whole comparison (`not a == b`), Luau's only the value after it.
    Ok(match comparisons(rest).1.as_slice() {
        [] | ["in" | "not in"] => format!("not {inner}"),
        _ => format!("not ({inner})"),
    })
}

/// Splits `a < b <= c` at its comparisons: the operands, and the operators between them.
fn comparisons(toks: &[Tok]) -> (Vec<&[Tok]>, Vec<&'static str>) {
    let (mut operands, mut ops) = (Vec::new(), Vec::new());
    let (mut depth, mut start, mut i) = (0, 0, 0);
    while i < toks.len() {
        let then = |w: &str| toks.get(i + 1).is_some_and(|t| word(t, w));
        let found = match &toks[i] {
            Tok::Open(_) => {
                depth += 1;
                None
            }
            Tok::Close(_) => {
                depth -= 1;
                None
            }
            _ if depth != 0 => None,
            Tok::Op(op) => ["==", "!=", "<", ">", "<=", ">="].into_iter().find(|c| c == op).map(|c| (c, 1)),
            Tok::Ident(w) => match w.as_str() {
                "is" if then("not") => Some(("is not", 2)),
                "is" => Some(("is", 1)),
                "not" if then("in") => Some(("not in", 2)),
                "in" => Some(("in", 1)),
                _ => None,
            },
            _ => None,
        };
        match found {
            Some((op, len)) => {
                operands.push(&toks[start..i]);
                ops.push(op);
                i += len;
                start = i;
            }
            None => i += 1,
        }
    }
    operands.push(&toks[start..]);
    (operands, ops)
}

fn comparison(toks: &[Tok], flags: &Flags, cond: bool) -> Result<String> {
    let (operands, ops) = comparisons(toks);
    if ops.is_empty() {
        return value(toks, flags, cond);
    }
    // A chain (`1 < x < 5`) holds when each of its comparisons does.
    let mut parts = Vec::new();
    for (pair, op) in operands.windows(2).zip(ops) {
        let (a, b) = (value(pair[0], flags, false)?, value(pair[1], flags, false)?);
        parts.push(match op {
            "in" => format!("{IN_HELPER}({a}, {b})"),
            "not in" => format!("not {IN_HELPER}({a}, {b})"),
            // There is one of each constant, so identity is equality.
            "is" | "is not" => match pair[1] {
                [Tok::Ident(c)] if CONSTANTS.contains(&c.as_str()) => {
                    format!("{a} {} {b}", if op == "is" { "==" } else { "~=" })
                }
                _ => {
                    return Err(
                        "`is` expressions are not converted (only `is None`, `is True`, `is False`)".into()
                    );
                }
            },
            // Luau compares tables by which one they are, not by what is in them.
            "==" | "!=" if a.starts_with('{') || b.starts_with('{') => match pair {
                [[Tok::Ident(_)], [Tok::Open('['), Tok::Close(']')]] => {
                    format!("#{a} {} 0", if op == "==" { "==" } else { "~=" })
                }
                _ => return Err("comparing with a list or dict is not converted".into()),
            },
            "!=" => format!("{a} ~= {b}"),
            op => format!("{a} {op} {b}"),
        });
    }
    Ok(parts.join(" and "))
}

/// What `and`, `or`, `not` and comparisons work on.
fn value(toks: &[Tok], flags: &Flags, cond: bool) -> Result<String> {
    // Brackets around a whole expression (a tuple has commas).
    if let [Tok::Open('('), inner @ .., Tok::Close(')')] = toks
        && matching(toks, 0)? == toks.len() - 1
        && split_commas(inner).len() == 1
        && inner.last() != Some(&Tok::Comma)
    {
        return Ok(format!("({})", logic(inner, flags, cond)?));
    }
    let out = arithmetic(toks, flags)?;
    let same = matches!(toks, [Tok::Ident(c)] if CONSTANTS.contains(&c.as_str())) || flags.has(&out);
    Ok(if cond && !same { format!("{TRUE_HELPER}({out})") } else { out })
}

/// Names, numbers, text, calls, lists and the arithmetic between them.
fn arithmetic(toks: &[Tok], flags: &Flags) -> Result<String> {
    if toks.is_empty() {
        return Err("empty expression".into());
    }
    let mut out = String::new();
    let mut unary = false;
    let mut i = 0;
    while i < toks.len() {
        // What came before decides whether `(` calls, `[` indexes and `-` subtracts.
        let before = i.checked_sub(1).map(|p| &toks[p]);
        let after_value = matches!(before, Some(Tok::Ident(_) | Tok::Str(_) | Tok::Close(_)));
        let mut next = i + 1;
        let piece = match &toks[i] {
            Tok::Str(s) => quote(s),
            Tok::Num(n) if n.contains(|c: char| c.is_ascii_alphabetic() && !"eExX".contains(c)) => {
                return Err(format!("number `{n}` is not converted"));
            }
            Tok::Num(n) => n.clone(),
            Tok::Ident(name) => match name.as_str() {
                "True" => "true".into(),
                "False" => "false".into(),
                "None" => "nil".into(),
                "not" | "lambda" | "for" | "if" | "else" | "yield" | "await" => {
                    return Err(format!("`{name}` expressions are not converted"));
                }
                _ if LUAU_KEYWORDS.contains(&name.as_str()) => {
                    return Err(format!("`{name}` is a Luau keyword and cannot name a variable"));
                }
                _ => {
                    // A dotted name: a.b.c (a field named like a Luau keyword is a["end"]).
                    let mut path = name.clone();
                    while let (Some(Tok::Op(dot)), Some(Tok::Ident(part))) =
                        (toks.get(next), toks.get(next + 1))
                        && dot == "."
                    {
                        path = if LUAU_KEYWORDS.contains(&part.as_str()) {
                            format!("{path}[\"{part}\"]")
                        } else {
                            format!("{path}.{part}")
                        };
                        next += 2;
                    }
                    let path = path.strip_prefix("store.").map(str::to_string).unwrap_or(path);
                    if matches!(toks.get(next), Some(Tok::Open('('))) {
                        let close = matching(toks, next)?;
                        let call = call_expr(&path, &toks[next + 1..close], flags)?;
                        next = close + 1;
                        call
                    } else if path.starts_with("renpy.") || path.starts_with("config.") {
                        return Err(format!("`{path}` is Ren'Py's own and is not converted"));
                    } else if path.starts_with('_') {
                        // Ren'Py reserves names starting with `_` (`_return`, `_preferences`).
                        return Err(format!(
                            "`{path}` is Ren'Py's own (it reserves names starting with `_`) and is not converted"
                        ));
                    } else {
                        // `persistent.x` reads the story's `persistent` table as it is (unset
                        // fields are nil there, as they are `None` in Ren'Py).
                        path
                    }
                }
            },
            Tok::Op(op) => match op.as_str() {
                "**" => "^".into(),
                "=" => return Err("assignment inside an expression".into()),
                "." => return Err("method calls are not converted".into()),
                // Joining strings: Luau uses `..`.
                "+" if matches!(before, Some(Tok::Str(_))) || matches!(toks.get(next), Some(Tok::Str(_))) => {
                    "..".into()
                }
                "%" if matches!(before, Some(Tok::Str(_))) => {
                    return Err("`%` string formatting is not converted".into());
                }
                other => other.to_string(),
            },
            Tok::Open(b) => {
                let close = matching(toks, i)?;
                let inner = &toks[i + 1..close];
                next = close + 1;
                match b {
                    '(' if after_value => return Err("calling a computed value is not converted".into()),
                    '[' if after_value => {
                        return Err("indexing is not converted (Python counts from 0, Luau from 1)".into());
                    }
                    '(' if split_commas(inner).len() == 1 && inner.last() != Some(&Tok::Comma) => {
                        format!("({})", expr_toks(inner, flags)?)
                    }
                    '(' | '[' => table(&split_commas(inner), flags)?,
                    _ => dict(inner, flags)?,
                }
            }
            Tok::Close(_) => return Err("unbalanced brackets".into()),
            Tok::Comma => return Err("a tuple is not converted here".into()),
            Tok::Colon => return Err("`:` is not converted here".into()),
        };
        // A unary minus sticks to what follows it (two of them would start a Luau comment).
        if !out.is_empty() && (!unary || piece.starts_with('-')) {
            out.push(' ');
        }
        out.push_str(&piece);
        unary = piece == "-" && !after_value && !matches!(before, Some(Tok::Num(_)));
        i = next;
    }
    Ok(out)
}

/// A list or tuple as a Luau array.
fn table(parts: &[&[Tok]], flags: &Flags) -> Result<String> {
    let items: Result<Vec<String>> =
        parts.iter().filter(|p| !p.is_empty()).map(|p| expr_toks(p, flags)).collect();
    Ok(braces(&items?))
}

fn braces(items: &[String]) -> String {
    if items.is_empty() { "{}".into() } else { format!("{{ {} }}", items.join(", ")) }
}

fn dict(inner: &[Tok], flags: &Flags) -> Result<String> {
    let mut items = Vec::new();
    for part in split_commas(inner).into_iter().filter(|p| !p.is_empty()) {
        let colon = part.iter().position(|t| *t == Tok::Colon).ok_or("sets are not converted")?;
        let value = expr_toks(&part[colon + 1..], flags)?;
        match &part[..colon] {
            [Tok::Str(k)] if is_ident(k) => items.push(format!("{k} = {value}")),
            key => items.push(format!("[{}] = {value}", expr_toks(key, flags)?)),
        }
    }
    Ok(braces(&items))
}

/// A call: keyword arguments go into a trailing table.
fn call_expr(name: &str, args: &[Tok], flags: &Flags) -> Result<String> {
    let (mut positional, mut keywords) = (Vec::new(), Vec::new());
    for part in split_commas(args).into_iter().filter(|p| !p.is_empty()) {
        match part {
            [Tok::Ident(k), Tok::Op(eq), rest @ ..] if eq == "=" => {
                keywords.push(format!("{k} = {}", expr_toks(rest, flags)?));
            }
            [Tok::Op(star), ..] if star == "*" || star == "**" => {
                return Err("`*args` calls are not converted".into());
            }
            _ => positional.push(expr_toks(part, flags)?),
        }
    }
    match name {
        // Translation markers: the text itself.
        "_" | "__" | "_p" if positional.len() == 1 && keywords.is_empty() => return Ok(positional.remove(0)),
        "len" if positional.len() == 1 => return Ok(format!("#{}", positional[0])),
        "renpy.random.random" if positional.is_empty() => return Ok("math.random()".into()),
        // Empty containers are tables.
        "list" | "dict" | "set" if positional.is_empty() && keywords.is_empty() => return Ok("{}".into()),
        _ => {}
    }
    let func = match builtin(name) {
        Some(f) => f.to_string(),
        None if name.starts_with("renpy.") => {
            return Err(format!("`{name}` is Ren'Py's own and is not converted"));
        }
        // `list.append(x)`, `s.upper()`: Python methods have no Luau equivalent here.
        None if name.contains('.') => {
            return Err(format!("`{name}(...)` (a Python method or module call) is not converted"));
        }
        // The game's own Python functions and classes (and Ren'Py's, like `Fade`) do not
        // exist in Luau: calling them would stop the game.
        None => {
            return Err(format!(
                "`{name}(...)` calls Python code (the game's or Ren'Py's), which is not converted"
            ));
        }
    };
    // Kulisa's Character takes the name first: Ren'Py's `None` or no name at all is "".
    if func == "Character" && positional.first().is_none_or(|p| p == "nil") {
        if positional.is_empty() {
            positional.push(String::new());
        }
        positional[0] = "\"\"".into();
    }
    if !keywords.is_empty() {
        positional.push(format!("{{ {} }}", keywords.join(", ")));
    }
    Ok(format!("{func}({})", positional.join(", ")))
}

/// Converts a Python statement (a `$` line or a line of a `python:` block) to Luau.
pub(crate) fn statement(src: &str, flags: &Flags) -> Result<String> {
    let toks = tokenize(src)?;
    if let [Tok::Ident(kw), ..] = toks.as_slice()
        && [
            "import", "from", "def", "class", "for", "while", "if", "elif", "else", "try", "with", "global",
            "del", "return", "raise", "assert",
        ]
        .contains(&kw.as_str())
    {
        return Err(format!("Python `{kw}` statements are not converted"));
    }
    if toks == [Tok::Ident("pass".into())] {
        return Ok(String::new());
    }
    // `target = value` or `target op= value`, with a plain (dotted) name as the target. An `=`
    // inside brackets is a keyword argument (`f(a=1)`), not an assignment.
    let mut depth = 0;
    let assign = toks.iter().position(|t| {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => depth -= 1,
            _ => {}
        }
        depth == 0 && matches!(t, Tok::Op(op) if ["=", "+=", "-=", "*=", "/=", "%="].contains(&op.as_str()))
    });
    if let Some(at) = assign {
        let target = &toks[..at];
        let simple = !target.is_empty()
            && target.iter().enumerate().all(|(k, t)| match t {
                Tok::Ident(_) => k % 2 == 0,
                Tok::Op(dot) => dot == "." && k % 2 == 1,
                _ => false,
            });
        if !simple {
            return Err("only assignments to plain names are converted".into());
        }
        let name = expr_toks(target, flags)?;
        // `obj.field = x`: only Python objects (the game's classes, Ren'Py's modules) have
        // attributes, and none of them exist in the converted story. `persistent.x` is the
        // story's own `persistent` table.
        let persistent = name.strip_prefix("persistent.").is_some_and(is_ident);
        if name.contains(['.', '[']) && !persistent {
            return Err(format!("assigning to `{name}` (an attribute of a Python object) is not converted"));
        }
        let Tok::Op(op) = &toks[at] else { unreachable!() };
        let value = expr_toks(&toks[at + 1..], flags)?;
        let op = if op == "+=" && value.starts_with('"') { "..=" } else { op.as_str() };
        return Ok(format!("{name} {op} {value}"));
    }
    expr_toks(&toks, flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game where these names only ever hold True or False.
    fn flags() -> Flags {
        let mut flags = Flags::default();
        for name in ["flag", "met", "a", "b", "c", "persistent.visited_site"] {
            flags.assign(name, "True");
        }
        flags
    }

    fn expr(src: &str) -> Result<String> {
        super::expr(src, &flags())
    }

    fn condition(src: &str) -> Result<String> {
        super::condition(src, &flags())
    }

    fn statement(src: &str) -> Result<String> {
        super::statement(src, &flags())
    }

    #[test]
    fn expressions() {
        assert_eq!(expr("True and not flag").unwrap(), "true and not flag");
        assert_eq!(expr("points != 3 or x >= 2**3").unwrap(), "points ~= 3 or x >= 2 ^ 3");
        assert_eq!(expr("'Hi, ' + name").unwrap(), "\"Hi, \" .. name");
        assert_eq!(expr("[1, 2, 3]").unwrap(), "{ 1, 2, 3 }");
        assert_eq!(expr("{'a': 1, 2: 'b'}").unwrap(), "{ a = 1, [2] = \"b\" }");
        assert_eq!(expr("len(bag) > 0").unwrap(), "#bag > 0");
        assert_eq!(expr("_(\"Hello\")").unwrap(), "\"Hello\"");
        assert_eq!(expr("renpy.random.randint(1, 6)").unwrap(), "math.random(1, 6)");
        assert_eq!(expr("store.money - 5").unwrap(), "money - 5");
        assert_eq!(
            expr("Character(\"Eileen\", color=\"#c8ffc8\", who_bold=True)").unwrap(),
            "Character(\"Eileen\", { color = \"#c8ffc8\", who_bold = true })"
        );
        assert_eq!(expr("Character(None, kind=nvl)").unwrap(), "Character(\"\", { kind = nvl })");
        assert_eq!(expr("-1").unwrap(), "-1");
        assert_eq!(expr("(a + b) * 2").unwrap(), "(a + b) * 2");
        assert_eq!(expr("quiz.end + quiz.true").unwrap(), "quiz[\"end\"] + quiz[\"true\"]");
        assert_eq!(expr("a - -1 * -(b + 2)").unwrap(), "a - -1 * -(b + 2)");
        assert_eq!(expr("'a ( b )' + name").unwrap(), "\"a ( b )\" .. name");
        assert_eq!(expr("set()").unwrap(), "{}");
        assert_eq!(expr("_p(\"Para\")").unwrap(), "\"Para\"");
        assert_eq!(expr("Character(what_italic=True)").unwrap(), "Character(\"\", { what_italic = true })");
        assert!(expr("end + 1").is_err());
    }

    #[test]
    fn persistent_data_and_identity() {
        assert_eq!(expr("not persistent.visited_site").unwrap(), "not persistent.visited_site");
        assert_eq!(
            expr("not badge_garden in persistent.achievements").unwrap(),
            "not renpy_in(badge_garden, persistent.achievements)"
        );
        assert_eq!(expr("persistent.reminder is None").unwrap(), "persistent.reminder == nil");
        assert_eq!(expr("x is not None and y").unwrap(), "x ~= nil and y");
        assert_eq!(expr("not x is not None").unwrap(), "not (x ~= nil)");
        assert_eq!(expr("done is True").unwrap(), "done == true");
        assert!(expr("a is b").unwrap_err().contains("only `is None`"));
        assert_eq!(expr("not x is None").unwrap(), "not (x == nil)");
        assert_eq!(expr("not a == b and not c").unwrap(), "not (a == b) and not c");
        assert_eq!(expr("not (a < b) or x").unwrap(), "not (a < b) or x");
        assert_eq!(statement("persistent.seen_ending = True").unwrap(), "persistent.seen_ending = true");
        assert_eq!(statement("persistent.runs += 1").unwrap(), "persistent.runs += 1");
        assert!(statement("persistent.scores.best = 1").is_err());
        assert!(expr("config.name").is_err());
    }

    #[test]
    fn python_truth() {
        // Names that may hold 0, "" or a list need Python's idea of true; flags do not.
        for (python, luau) in [
            ("points", "renpy_true(points)"),
            ("met", "met"),
            ("not points", "not renpy_true(points)"),
            ("not met and points", "not met and renpy_true(points)"),
            ("a and (b or c)", "a and (b or c)"),
            (
                "(met or name) and not (points or c)",
                "(met or renpy_true(name)) and not (renpy_true(points) or c)",
            ),
            ("points > 3 and len(bag)", "points > 3 and renpy_true(#bag)"),
            ("points % 2", "renpy_true(points % 2)"),
            ("renpy.random.randint(0, 1)", "renpy_true(math.random(0, 1))"),
            ("True or None", "true or nil"),
        ] {
            assert_eq!(condition(python).unwrap(), luau, "{python}");
        }
        // As a value, the last operand is what it is.
        assert_eq!(expr("name or 'Sam'").unwrap(), "renpy_true(name) or \"Sam\"");
        assert_eq!(expr("points").unwrap(), "points");
        assert_eq!(statement("ready = not bag").unwrap(), "ready = not renpy_true(bag)");

        let mut flags = Flags::default();
        for (name, value) in [
            ("won", "False"),
            ("won", "points > 3"),
            ("won", "not lost"),
            ("score", "None"),
            ("score", "10"),
            ("bag", ""),
        ] {
            flags.assign(name, value);
        }
        assert_eq!(super::condition("won or score", &flags).unwrap(), "won or renpy_true(score)");
        assert_eq!(super::condition("bag", &flags).unwrap(), "renpy_true(bag)");
    }

    #[test]
    fn comparisons_chain_and_lists_compare_by_length() {
        assert_eq!(condition("5 <= points < 10").unwrap(), "5 <= points and points < 10");
        assert_eq!(condition("not 0 < points < 5").unwrap(), "not (0 < points and points < 5)");
        assert_eq!(condition("a == b != c").unwrap(), "a == b and b ~= c");
        assert_eq!(condition("bag == [] or bag != []").unwrap(), "#bag == 0 or #bag ~= 0");
        for src in ["bag == ['rope']", "place == (1, 2)", "bag == {}"] {
            assert_eq!(condition(src).unwrap_err(), "comparing with a list or dict is not converted");
        }
    }

    #[test]
    fn membership() {
        assert_eq!(expr("'key' in bag").unwrap(), "renpy_in(\"key\", bag)");
        assert_eq!(expr("x not in bag and y").unwrap(), "not renpy_in(x, bag) and y");
        assert_eq!(expr("not a in b or c").unwrap(), "not renpy_in(a, b) or c");
        assert_eq!(
            expr("a and len(s) in [1, 2] and b in c").unwrap(),
            "a and renpy_in(#s, { 1, 2 }) and renpy_in(b, c)"
        );
        assert_eq!(
            expr("f(x in y)").unwrap_err(),
            "`f(...)` calls Python code (the game's or Ren'Py's), which is not converted"
        );
        assert!(expr("[x for x in bag]").is_err());
    }

    #[test]
    fn unsupported_expressions() {
        for src in [
            "[x for x in bag]",
            "bag[0]",
            "f'{x}'",
            "'%d' % n",
            "a if b else c",
            "s.upper()",
            "renpy.showing('x')",
        ] {
            assert!(expr(src).is_err(), "{src}");
        }
    }

    #[test]
    fn statements() {
        assert_eq!(statement("points += 1").unwrap(), "points += 1");
        assert_eq!(statement("name = 'Sam'").unwrap(), "name = \"Sam\"");
        assert_eq!(statement("log += ' and more'").unwrap(), "log ..= \" and more\"");
        assert_eq!(statement("pass").unwrap(), "");
        assert!(statement("import random").is_err());
        assert!(statement("a, b = 1, 2").is_err());
        assert!(statement("bag[0] = 1").is_err());
        assert!(statement("hero.mood = 1").is_err());
        assert_eq!(statement("store.mood = 1").unwrap(), "mood = 1");
        assert_eq!(
            statement("award(name=\"First\")").unwrap_err(),
            "`award(...)` calls Python code (the game's or Ren'Py's), which is not converted"
        );
    }

    #[test]
    fn strings() {
        let s: Vec<char> = r#"r"a\n" 'it\'s' """x"y""" "#.chars().collect();
        let (a, i) = string_at(&s, 0).unwrap().unwrap();
        assert_eq!(a, "a\\n");
        let (b, j) = string_at(&s, i + 1).unwrap().unwrap();
        assert_eq!(b, "it's");
        let (c, _) = string_at(&s, j + 1).unwrap().unwrap();
        assert_eq!(c, "x\"y");
        assert_eq!(quote("say \"hi\"\n"), r#""say \"hi\"\n""#);
    }
}
