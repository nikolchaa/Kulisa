//! Python expressions and simple statements as Luau: literals, operators, calls (keyword
//! arguments become a trailing table, as `Character("Eileen", { color = "#fff" })`), lists,
//! dicts and a few builtins. Anything else (indexing, comprehensions, methods, string
//! formatting) is reported as unsupported, so the line can be left for a person to port.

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
        IN_HELPER => IN_HELPER,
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

const UNARY_MINUS_TOKEN: &str = "-\u{1}";
const UNARY_MINUS: &str = "-\u{1} ";

/// Whether the token before `i` ends an operand (so a `-` there subtracts).
fn after_operand(toks: &[Tok], i: usize) -> bool {
    match i.checked_sub(1).map(|p| &toks[p]) {
        Some(Tok::Ident(k)) => !["and", "or", "not"].contains(&k.as_str()),
        Some(Tok::Num(_) | Tok::Str(_) | Tok::Close(_)) => true,
        _ => false,
    }
}

/// Converts a Python expression to Luau.
pub(crate) fn expr(src: &str) -> Result<String> {
    expr_toks(&tokenize(src)?)
}

/// The helper `x in c` becomes (Python's membership: an item of a list, a key of a dict, or
/// part of a string). The import writes it into the game when a story uses it.
pub(crate) const IN_HELPER: &str = "renpy_in";

/// Rewrites the first top-level `a in b` / `a not in b` as `renpy_in(a, b)` /
/// `not renpy_in(a, b)`, or returns None when there is none (or it is a `for ... in`).
fn membership(toks: &[Tok]) -> Option<Vec<Tok>> {
    let ident = |t: &Tok, w: &str| matches!(t, Tok::Ident(n) if n == w);
    let mut depth = 0;
    let mut at = None;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => depth -= 1,
            Tok::Ident(n) if depth == 0 && n == "for" => return None,
            Tok::Ident(n) if depth == 0 && n == "in" && at.is_none() => at = Some(i),
            _ => {}
        }
    }
    let at = at?;
    let negated = at > 0 && ident(&toks[at - 1], "not");
    let left_end = if negated { at - 1 } else { at };
    // Operands stop at what binds more loosely: `and`, `or`, `not`, `if`, `else`, `,`, `:`.
    let stop = |t: &Tok| {
        matches!(t, Tok::Comma | Tok::Colon)
            || ["and", "or", "not", "if", "else", "lambda"].iter().any(|w| ident(t, w))
    };
    let mut start = left_end;
    let mut d = 0;
    while start > 0 {
        match &toks[start - 1] {
            Tok::Close(_) => d += 1,
            Tok::Open(_) => d -= 1,
            t if d == 0 && stop(t) => break,
            _ => {}
        }
        start -= 1;
    }
    let mut end = at + 1;
    let mut d = 0;
    while end < toks.len() {
        match &toks[end] {
            Tok::Open(_) => d += 1,
            Tok::Close(_) => d -= 1,
            t if d == 0 && stop(t) => break,
            _ => {}
        }
        end += 1;
    }
    let (left, right) = (&toks[start..left_end], &toks[at + 1..end]);
    if left.is_empty() || right.is_empty() {
        return None;
    }
    let mut out = toks[..start].to_vec();
    if negated {
        out.push(Tok::Ident("not".into()));
    }
    out.push(Tok::Ident(IN_HELPER.into()));
    out.push(Tok::Open('('));
    out.extend_from_slice(left);
    out.push(Tok::Comma);
    out.extend_from_slice(right);
    out.push(Tok::Close(')'));
    out.extend_from_slice(&toks[end..]);
    Some(out)
}

/// Python's `not` binds more loosely than comparisons (`not a == b` is `not (a == b)`), Luau's
/// more tightly: brackets the first top-level `not` whose operand compares. None when there is
/// none to bracket.
fn negated_comparison(toks: &[Tok]) -> Option<Vec<Tok>> {
    let word = |t: &Tok, w: &[&str]| matches!(t, Tok::Ident(n) if w.contains(&n.as_str()));
    let mut depth = 0;
    for (k, t) in toks.iter().enumerate() {
        match t {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) => depth -= 1,
            _ if depth == 0 && word(t, &["not"]) => {
                let mut d = 0;
                let mut end = k + 1;
                let mut compares = false;
                while end < toks.len() {
                    match &toks[end] {
                        Tok::Open(_) => d += 1,
                        Tok::Close(_) => d -= 1,
                        t if d == 0
                            && (matches!(t, Tok::Comma | Tok::Colon)
                                || word(t, &["and", "or", "not", "if", "else", "lambda"])) =>
                        {
                            break;
                        }
                        Tok::Op(op)
                            if d == 0 && ["==", "!=", "<", ">", "<=", ">="].contains(&op.as_str()) =>
                        {
                            compares = true
                        }
                        t if d == 0 && word(t, &["is"]) => compares = true,
                        _ => {}
                    }
                    end += 1;
                }
                if compares {
                    let mut out = toks[..=k].to_vec();
                    out.push(Tok::Open('('));
                    out.extend_from_slice(&toks[k + 1..end]);
                    out.push(Tok::Close(')'));
                    out.extend_from_slice(&toks[end..]);
                    return Some(out);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn expr_toks(toks: &[Tok]) -> Result<String> {
    if toks.is_empty() {
        return Err("empty expression".into());
    }
    if let Some(rewritten) = membership(toks) {
        return expr_toks(&rewritten);
    }
    if let Some(rewritten) = negated_comparison(toks) {
        return expr_toks(&rewritten);
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        // What came before decides whether `(` calls and `[` indexes.
        let after_value = match i.checked_sub(1).map(|p| &toks[p]) {
            Some(Tok::Ident(w)) => !["not", "and", "or", "in", "is", "if", "else"].contains(&w.as_str()),
            prev => matches!(prev, Some(Tok::Str(_) | Tok::Close(_))),
        };
        match t {
            Tok::Str(s) => out.push(quote(s)),
            Tok::Num(n) => {
                if n.contains(|c: char| c.is_ascii_alphabetic() && !"eExX".contains(c)) {
                    return Err(format!("number `{n}` is not converted"));
                }
                out.push(n.clone());
            }
            Tok::Ident(name) => match name.as_str() {
                "True" => out.push("true".into()),
                "False" => out.push("false".into()),
                "None" => out.push("nil".into()),
                "and" | "or" => out.push(name.clone()),
                "not" if matches!(toks.get(i + 1), Some(Tok::Ident(n)) if n == "in") => {
                    return Err("`not in` is not converted".into());
                }
                "not" => out.push("not".into()),
                // `x is None` / `x is not None` (and True, False): there is one of each, so
                // identity is equality.
                "is" => {
                    let negated = matches!(toks.get(i + 1), Some(Tok::Ident(n)) if n == "not");
                    let constant = toks.get(i + 1 + negated as usize);
                    if !matches!(constant, Some(Tok::Ident(c)) if ["None", "True", "False"].contains(&c.as_str()))
                    {
                        return Err(
                            "`is` expressions are not converted (only `is None`, `is True`, `is False`)"
                                .into(),
                        );
                    }
                    out.push(if negated { "~=" } else { "==" }.into());
                    i += 1 + negated as usize;
                    continue;
                }
                "in" | "lambda" | "for" | "if" | "else" | "yield" | "await" => {
                    return Err(format!("`{name}` expressions are not converted"));
                }
                _ => {
                    if LUAU_KEYWORDS.contains(&name.as_str()) {
                        return Err(format!("`{name}` is a Luau keyword and cannot name a variable"));
                    }
                    // A dotted name: a.b.c (a field named like a Luau keyword is a["end"]).
                    let mut path = name.clone();
                    let mut j = i + 1;
                    while let (Some(Tok::Op(dot)), Some(Tok::Ident(part))) = (toks.get(j), toks.get(j + 1))
                        && dot == "."
                    {
                        path = if LUAU_KEYWORDS.contains(&part.as_str()) {
                            format!("{path}[\"{part}\"]")
                        } else {
                            format!("{path}.{part}")
                        };
                        j += 2;
                    }
                    let path = path.strip_prefix("store.").map(str::to_string).unwrap_or(path);
                    let call = matches!(toks.get(j), Some(Tok::Open('(')));
                    if call {
                        let close = matching(toks, j)?;
                        out.push(call_expr(&path, &toks[j + 1..close])?);
                        i = close + 1;
                        continue;
                    }
                    // `persistent.x` reads the story's `persistent` table as it is (unset fields are
                    // nil there, as they are `None` in Ren'Py).
                    if path.starts_with("renpy.") || path.starts_with("config.") {
                        return Err(format!("`{path}` is Ren'Py's own and is not converted"));
                    }
                    // Ren'Py reserves names starting with `_` (`_return`, `_preferences`).
                    if path.starts_with('_') {
                        return Err(format!(
                            "`{path}` is Ren'Py's own (it reserves names starting with `_`) and is not converted"
                        ));
                    }
                    out.push(path);
                    i = j;
                    continue;
                }
            },
            Tok::Op(op) => out.push(match op.as_str() {
                "!=" => "~=".into(),
                // A unary minus sticks to what follows (marked here, joined at the end).
                "-" if !after_operand(toks, i) => UNARY_MINUS_TOKEN.into(),
                "**" => "^".into(),
                "=" => return Err("assignment inside an expression".into()),
                "." => return Err("method calls are not converted".into()),
                // Joining strings: Luau uses `..`.
                "+" if matches!(toks.get(i + 1), Some(Tok::Str(_)))
                    || matches!(i.checked_sub(1).map(|p| &toks[p]), Some(Tok::Str(_))) =>
                {
                    "..".into()
                }
                "%" if matches!(i.checked_sub(1).map(|p| &toks[p]), Some(Tok::Str(_))) => {
                    return Err("`%` string formatting is not converted".into());
                }
                other => other.to_string(),
            }),
            Tok::Open(b) => {
                let close = matching(toks, i)?;
                let inner = &toks[i + 1..close];
                match b {
                    '(' if after_value => return Err("calling a computed value is not converted".into()),
                    '(' => {
                        let parts = split_commas(inner);
                        if parts.len() > 1 || matches!(inner.last(), Some(Tok::Comma)) {
                            out.push(table(&parts)?);
                        } else {
                            out.push(format!("({})", expr_toks(inner)?));
                        }
                    }
                    '[' if after_value => {
                        return Err("indexing is not converted (Python counts from 0, Luau from 1)".into());
                    }
                    '[' => out.push(table(&split_commas(inner))?),
                    _ => out.push(dict(inner)?),
                }
                i = close + 1;
                continue;
            }
            Tok::Close(_) => return Err("unbalanced brackets".into()),
            Tok::Comma => return Err("a tuple is not converted here".into()),
            Tok::Colon => return Err("`:` is not converted here".into()),
        }
        i += 1;
    }
    Ok(out.join(" ").replace("( ", "(").replace(" )", ")").replace(UNARY_MINUS, "-"))
}

/// A list or tuple as a Luau array.
fn table(parts: &[&[Tok]]) -> Result<String> {
    let items: Result<Vec<String>> = parts.iter().filter(|p| !p.is_empty()).map(|p| expr_toks(p)).collect();
    Ok(format!("{{ {} }}", items?.join(", ")).replace("{  }", "{}"))
}

fn dict(inner: &[Tok]) -> Result<String> {
    let mut items = Vec::new();
    for part in split_commas(inner).into_iter().filter(|p| !p.is_empty()) {
        let colon = part.iter().position(|t| *t == Tok::Colon).ok_or("sets are not converted")?;
        let value = expr_toks(&part[colon + 1..])?;
        match &part[..colon] {
            [Tok::Str(k)] if is_ident(k) => items.push(format!("{k} = {value}")),
            key => items.push(format!("[{}] = {value}", expr_toks(key)?)),
        }
    }
    Ok(format!("{{ {} }}", items.join(", ")).replace("{  }", "{}"))
}

/// A call: keyword arguments go into a trailing table.
fn call_expr(name: &str, args: &[Tok]) -> Result<String> {
    let (mut positional, mut keywords) = (Vec::new(), Vec::new());
    for part in split_commas(args).into_iter().filter(|p| !p.is_empty()) {
        match part {
            [Tok::Ident(k), Tok::Op(eq), rest @ ..] if eq == "=" => {
                keywords.push(format!("{k} = {}", expr_toks(rest)?));
            }
            [Tok::Op(star), ..] if star == "*" || star == "**" => {
                return Err("`*args` calls are not converted".into());
            }
            _ => positional.push(expr_toks(part)?),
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
pub(crate) fn statement(src: &str) -> Result<String> {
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
        let name = expr_toks(target)?;
        // `obj.field = x`: only Python objects (the game's classes, Ren'Py's modules) have
        // attributes, and none of them exist in the converted story. `persistent.x` is the
        // story's own `persistent` table.
        let persistent = name.strip_prefix("persistent.").is_some_and(is_ident);
        if name.contains(['.', '[']) && !persistent {
            return Err(format!("assigning to `{name}` (an attribute of a Python object) is not converted"));
        }
        let Tok::Op(op) = &toks[at] else { unreachable!() };
        let value = expr_toks(&toks[at + 1..])?;
        let op = if op == "+=" && value.starts_with('"') { "..=" } else { op.as_str() };
        return Ok(format!("{name} {op} {value}"));
    }
    expr_toks(&toks)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(expr("quiz.end and quiz.true").unwrap(), "quiz[\"end\"] and quiz[\"true\"]");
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
        assert_eq!(expr("done is True").unwrap(), "done == true");
        assert!(expr("a is b").unwrap_err().contains("only `is None`"));
        assert_eq!(expr("not x is None").unwrap(), "not (x == nil)");
        assert_eq!(expr("not a == b and not c").unwrap(), "not (a == b) and not c");
        assert_eq!(expr("not (a < b) or x").unwrap(), "not (a < b) or x");
        assert_eq!(expr("a and (b or c)").unwrap(), "a and (b or c)");
        assert_eq!(statement("persistent.seen_ending = True").unwrap(), "persistent.seen_ending = true");
        assert_eq!(statement("persistent.runs += 1").unwrap(), "persistent.runs += 1");
        assert!(statement("persistent.scores.best = 1").is_err());
        assert!(expr("config.name").is_err());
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
