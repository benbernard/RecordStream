//! Nested clumpers. The insertion order of one level and recency of another
//! are independent, including when evicting a parent with active children.
mod moments;
mod projection;
use crate::expr::{lookup, path_mut, Expr};
use crate::snippets::Evaluator;
use crate::value::{Number, Row, Value, PURE};
use linked_hash_map::LinkedHashMap;
use std::cell::RefCell;
use std::{
    cmp::Ordering,
    collections::VecDeque,
    io::{self, Write},
};

pub(crate) enum Input {
    Key(String),
    Field(usize),
    FieldValuation(Box<crate::domain::FieldClosure>),
    Expression(Box<Expr>),
    Snippet(Box<RefCell<Evaluator>>),
    Record,
    Constant(Value),
    Empty,
}
impl Input {
    pub(crate) fn bind_closure(&mut self, factory: &crate::domain::FieldFactory) {
        if let Self::Key(key) = self {
            if let Some(closure) = factory.closure(key) {
                *self = Self::FieldValuation(Box::new(closure));
            }
        }
    }

    fn snippet(s: &str, js: bool) -> Option<Self> {
        if let Some(expr) = (!js && !crate::snippets::ChainPerl::has_interpreter())
            .then(|| Expr::parse(s, false))
            .flatten()
        {
            return Some(Self::Expression(Box::new(expr)));
        }
        Some(Self::Snippet(Box::new(RefCell::new(
            Evaluator::aggregate("", s, "", js, "code").ok()?,
        ))))
    }
    pub(crate) fn dlkey(code: &str, js: bool) -> Option<Self> {
        if js {
            return Self::parse(code, true, js);
        }
        let code = code.trim().trim_end_matches(';').trim_end();
        // Inline snippet delimiters are checked before Perl compiles the
        // key expression. Do not interpret an incomplete snippet as a key.
        if code.matches("<<").count() > code.matches(">>").count() {
            return None;
        }
        let body = *split_terms(code, ';').last()?;
        let init = code.strip_suffix(body)?.trim();
        if init.is_empty() {
            // A literal scalar alone is not a valuation for -K.
            if body.trim_start().starts_with(['\'', '"'])
                || (!matches!(body.trim(), "rec" | "record")
                    && body
                        .trim()
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '/')))
            {
                return None;
            }
            return Self::parse(body, true, false);
        }
        let body = body.trim();
        let body = body
            .strip_prefix("snip(")
            .and_then(|s| s.strip_suffix(')'))
            .map(str::trim)
            .unwrap_or(body);
        let call = if let Some(text) = body.strip_prefix("<<").and_then(|s| s.strip_suffix(">>")) {
            let expr = text
                .split_once('|')
                .filter(|(names, _)| {
                    !names.is_empty()
                        && names
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ',')
                })
                .map_or(text, |(_, expr)| expr);
            format!("sub {{ my ($r) = @_; {expr}\n }}")
        } else {
            let expr = body
                .strip_prefix("val(")
                .or_else(|| body.strip_prefix("valuation("))?
                .strip_suffix(')')?
                .trim();
            if !expr.starts_with("sub") {
                return None;
            }
            expr.to_owned()
        };
        let setup = format!("{init} $main::recs_key = {call}; 1");
        let mut vm =
            Evaluator::aggregate(&setup, "$main::recs_key->($r)", "", false, "code").ok()?;
        vm.apply("pre", &Row::new(), &Value::Null, &Value::Null)
            .ok()?;
        Some(Self::Snippet(Box::new(RefCell::new(vm))))
    }
    pub(crate) fn parse(s: &str, dl: bool, js: bool) -> Option<Self> {
        let field = |key: &str| {
            crate::expr::register_nested_key(key);
            Some(Self::Key(key.into()))
        };
        if !dl {
            return field(s);
        }
        let s = s.trim();
        // In the domain language bare rec is a valuation of the entire
        // record. A quoted 'rec' is still a field. Reject aggregators in
        // scalar and valuation positions before compiling any inner code.
        let mut s = s;
        let mut scalar = false;
        loop {
            if s.starts_with(['\'', '"']) {
                return field(unquote(s));
            }
            if matches!(s, "rec" | "record" | "rec()" | "record()") {
                return (!scalar).then_some(Self::Record);
            }
            if matches!(
                s,
                "firstrec"
                    | "firstrecord"
                    | "lastrec"
                    | "lastrecord"
                    | "count"
                    | "ct"
                    | "records"
                    | "recs"
            ) || s.starts_with(['$', '@', '%'])
            {
                return None;
            }
            if s.starts_with("<<")
                || s.strip_prefix("sub")
                    .is_some_and(|v| v.trim_start().starts_with('{'))
                || !s.contains('(')
            {
                break;
            }
            let (wrapper, arg) = s.split_once('(')?;
            let arg = arg.strip_suffix(')')?.trim();
            match wrapper.trim() {
                "type_valuation" if !scalar => {}
                "snip" if !scalar => return Self::snippet(&deferred_snippet(s, js)?, js),
                "val" | "valuation" if !scalar => scalar = true,
                // Perl's key() constructs a clumper. As a valuation
                // its stringified reference selects a missing field.
                "key" if !js => return Some(Self::Empty),
                "field" if !js => return None,
                "type_scalar" | "scalar" | "key" | "field" => scalar = true,
                _ => return None,
            }
            s = arg;
        }
        if let Some(code) = s.strip_prefix("<<").and_then(|s| s.strip_suffix(">>")) {
            return Self::snippet(code, js);
        }
        if let Some(code) = s
            .strip_prefix("sub")
            .and_then(|s| s.trim().strip_prefix('{'))
            .and_then(|s| s.strip_suffix('}'))
        {
            if scalar && !js {
                return Self::snippet(&format!("do {{ my $fn = {s}; $fn->($r) }}"), false);
            }
            let access = regex::Regex::new(r#"(?:shift|\$_\[0\])->\{['"]?([\w/]+)['"]?\}"#).ok()?;
            let text = access.replace_all(code, "{{$1}}");
            return Self::snippet(&text, js);
        }
        // A reference supplied as a valuation is a stringified key,
        // even if the array contains snippet objects. It is not code.
        if s.starts_with('[') && s.ends_with(']') && s.contains("<<") {
            return field(s);
        }
        if s.contains("{{") {
            return Self::snippet(s, js);
        }
        field(unquote(s))
    }
    fn evaluate(&self, row: &Row) -> io::Result<(Value, Option<Row>)> {
        match self {
            Self::Snippet(vm) => {
                vm.borrow_mut()
                    .apply_with_record("code", row, &Value::Null, &Value::Null)
            }
            Self::FieldValuation(vm) => vm.evaluate(row),
            _ => Ok((self.get(row)?.into_owned(), None)),
        }
    }
    pub(crate) fn get<'a>(&self, row: &'a Row) -> io::Result<std::borrow::Cow<'a, Value>> {
        self.get_for_fields(row, [None; 2])
    }
    fn get_for_fields<'a>(
        &self,
        row: &'a Row,
        names: [Option<&str>; 2],
    ) -> io::Result<std::borrow::Cow<'a, Value>> {
        use std::borrow::Cow::*;
        Ok(match self {
            Input::Field(i) => Borrowed(
                names[*i]
                    .and_then(|key| row.get(key))
                    .unwrap_or(&Value::Null),
            ),
            Input::FieldValuation(callback) => Owned(callback.get(row)?),
            Input::Snippet(vm) => {
                Owned(
                    vm.borrow_mut()
                        .apply("code", row, &Value::Null, &Value::Null)?,
                )
            }
            Input::Key(k) => {
                if k.starts_with('#') {
                    crate::groups::check_index(k, row)?;
                }
                let value = lookup(row, k);
                if value.is_none()
                    && k.contains('/')
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                {
                    // A missing parent yields undef. A defined parent of
                    // the wrong type must abort, even after successful use.
                    crate::groups::container_exists(row, k)?;
                }
                Borrowed(value.unwrap_or(&Value::Null))
            }
            Input::Expression(e) => {
                // Missing values are already represented by Value::Null.
                // None signals a failed evaluation, e.g. a path through
                // a scalar. Coercing that failure to zero corrupts totals.
                Owned(
                    e.json_result(&mut row.clone())
                        .ok_or_else(expression_error)?,
                )
            }
            Input::Record => Owned(Value::Record(row.clone())),
            Input::Constant(v) => Owned(v.clone()),
            Input::Empty => Borrowed(&Value::Null),
        })
    }
}
fn unquote(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with(['\'', '"']) && s.as_bytes().last() == s.as_bytes().first() {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

pub(crate) fn split_capture(s: &str) -> Option<(&str, &str)> {
    s.split_once('|').filter(|(names, _)| {
        names.split(',').all(|n| {
            !n.is_empty()
                && !n.as_bytes()[0].is_ascii_digit()
                && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    })
}

pub(crate) fn captured_body(s: &str) -> &str {
    split_capture(s).map_or(s, |(_, body)| body)
}

// The domain language captures all three sigils by reference. Keep these
// aliases in the interpreter that ran setup so mutations survive callbacks.
fn capture_setup(init: &str, names: &str, package: &str) -> String {
    // A dynamically localized symbol reverts when setup returns. Bind
    // the scoped value by reference before leaving that scope.
    let mut setup = init
        .strip_prefix("local ")
        .map_or_else(|| init.to_owned(), |decl| format!("my {decl}"));
    for name in names.split(',') {
        for sigil in ['$', '@', '%'] {
            setup.push_str(&format!(r"*{package}::{name} = \{sigil}{name};"));
        }
    }
    setup
}

// The executor installs explicit captures first, then overlays the
// arguments supplied to the particular phase. A map has no $a or $b,
// inject's combine and both finalizers have $a, reduce has both.
fn scoped_code(names: &str, code: &str, operands: &[&str]) -> String {
    let mut scoped = String::new();
    for name in names.split(',') {
        if !operands.contains(&name) {
            scoped.push_str(&format!("local *main::{name} = *RecsCapture::{name};"));
        }
    }
    scoped.push_str(code);
    scoped
}

fn fold_phase<'a>(
    arg: &'a str,
    init: &mut String,
    js: bool,
    operands: &[&str],
) -> Option<std::borrow::Cow<'a, str>> {
    let code = deferred_snippet(arg, js)?;
    if !js && !init.is_empty() {
        if let Some((names, _)) = split_capture(snippet_text(arg)) {
            *init = capture_setup(init, names, "RecsCapture");
            return Some(scoped_code(names, &code, operands).into());
        }
    }
    Some(code)
}

fn quoted_code(s: &str) -> bool {
    (s.starts_with('"') && s.ends_with('"'))
        || s.strip_prefix('q')
            .is_some_and(|tail| tail.len() >= 2 && tail.as_bytes()[0].is_ascii_punctuation())
}
fn deferred_snippet(s: &str, js: bool) -> Option<std::borrow::Cow<'_, str>> {
    // snip(...) is the explicit constructor for a deferred
    // expression. A quoted Perl argument is evaluated once at
    // setup, including escapes for the fold variables.
    if !js {
        if quoted_code(s) {
            return Some(crate::domain::interpolate(s)?.into());
        }
        if let Some(("snip", params)) = call(s, true) {
            let [arg] = params.as_slice() else {
                return None;
            };
            if quoted_code(arg) {
                let code = crate::domain::interpolate(arg)?;
                return Some(captured_body(&code).to_owned().into());
            }
            return Some(captured_body(snippet_text(arg)).into());
        }
    }
    Some(captured_body(snippet_text(s)).into())
}
/// The body of a JavaScript for_field factory, with its parameters
/// written $f1 and $f2 as a body names the matched fields. It reads
/// `f => sum(f)`, `(a, b) => cov(a, b)`, a braced body that returns the
/// aggregator, and the same written with `function`.
fn javascript_factory(template: &str) -> String {
    let template = template.trim();
    let (head, body) = if let Some(rest) = template.strip_prefix("function") {
        match rest.split_once(')') {
            Some((head, body)) => (head.trim_start_matches(|c| c != '('), body),
            None => return template.into(),
        }
    } else {
        match template.split_once("=>") {
            Some(parts) => parts,
            None => return template.into(),
        }
    };
    let names: Vec<&str> = head
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    let mut body = body.trim();
    if let Some(block) = body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
        let block = block.trim();
        body = block
            .strip_prefix("return")
            .unwrap_or(block)
            .trim()
            .trim_end_matches(';')
            .trim_end();
    }
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    let mut quote = None;
    let mut member = false;
    while let Some(c) = rest.chars().next() {
        if let Some(q) = quote {
            let len = if c == '\\' {
                c.len_utf8() + rest[1..].chars().next().map_or(0, char::len_utf8)
            } else {
                c.len_utf8()
            };
            if c == q {
                quote = None;
            }
            out.push_str(&rest[..len]);
            rest = &rest[len..];
        } else if word(c) {
            let len = rest.find(|c| !word(c)).unwrap_or(rest.len());
            match names.iter().position(|name| *name == &rest[..len]) {
                Some(at) if !member && at < 2 => out.push_str(["$f1", "$f2"][at]),
                _ => out.push_str(&rest[..len]),
            }
            member = false;
            rest = &rest[len..];
        } else {
            if matches!(c, '"' | '\'' | '`') {
                quote = Some(c);
            }
            member = c == '.';
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

#[test]
fn javascript_factories() {
    for (template, body) in [
        ("f => sum(f)", "sum($f1)"),
        ("(a, b) => cov(a,b)", "cov($f1,$f2)"),
        ("(f) => { return perc(90, f); }", "perc(90, $f1)"),
        ("function (f) { return sum(f) }", "sum($f1)"),
        ("f => concat(\"f\", f)", "concat(\"f\", $f1)"),
        ("sum('x')", "sum('x')"),
    ] {
        assert_eq!(javascript_factory(template), body, "{template}");
    }
}

fn snippet_text(s: &str) -> &str {
    let s = s.trim();
    s.strip_prefix("<<")
        .and_then(|s| s.strip_suffix(">>"))
        .unwrap_or_else(|| unquote(s))
}
/// A bare {{key}} has no record at domain-language compile time. Inside
/// quotes it belongs to a deferred snippet, including fold/valuation inputs.
fn unquoted_key(text: &str) -> bool {
    setup_key(text, false)
}
pub(crate) fn setup_key(text: &str, factory: bool) -> bool {
    if !text.contains("{{") || text.contains("<<") {
        return false;
    }
    // q(...) and q{...} can carry a key to a nested snippet. Match
    // balanced delimiters, including the braces of the key itself.
    let mut quote = None;
    let mut escaped = false;
    let mut paired = None;
    let mut comment = false;
    for (i, ch) in text.char_indices() {
        if comment {
            comment = ch != '\n';
        } else if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if let Some((open, close, depth)) = paired {
            paired = if ch == close && depth == 1 {
                None
            } else {
                Some((
                    open,
                    close,
                    depth + i32::from(ch == open) - i32::from(ch == close),
                ))
            };
        } else if quote == Some(ch) {
            quote = None;
        } else if factory && quote == Some('"') && text[i..].starts_with("{{") {
            // A double-quoted key interpolates before a factory has a row.
            return true;
        } else if quote.is_none() {
            if ch == '#' && (i == 0 || text[..i].ends_with(char::is_whitespace)) {
                comment = true;
            } else if text[..i].ends_with('q') && matches!(ch, '(' | '{' | '[' | '/' | '!') {
                let close = match ch {
                    '(' => ')',
                    '{' => '}',
                    '[' => ']',
                    other => other,
                };
                paired = Some((ch, close, 1));
            } else if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if text[i..].starts_with("{{") {
                return true;
            }
        }
    }
    false
}

pub(crate) fn arguments(s: &str) -> Vec<&str> {
    split_terms(s, ',')
}

pub(crate) fn split_terms(s: &str, separator: char) -> Vec<&str> {
    let mut result = vec![];
    let mut start = 0;
    let mut depth = 0i32;
    let mut quote = None;
    let mut escaped = false;
    let mut angle = false;
    for (i, ch) in s.char_indices() {
        if angle {
            if s[i..].starts_with(">>") {
                angle = false;
            }
            continue;
        }
        if quote.is_none() && s[i..].starts_with("<<") {
            angle = true;
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if q == ch {
                quote = None
            }
            continue;
        }
        // A qr/.../ delimiter can itself contain commas, quotes or
        // parentheses. Bracketed regexes already use the depth counter.
        if s[start..i].trim() == "qr"
            && !ch.is_alphanumeric()
            && !ch.is_whitespace()
            && !matches!(ch, '(' | '[' | '{' | '_')
        {
            quote = Some(ch);
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            c if c == separator && depth == 0 => {
                result.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        result.push(s[start..].trim())
    }
    result
}
pub fn call(s: &str, dl: bool) -> Option<(&str, Vec<&str>)> {
    if dl {
        let (op, params) = s.split_once('(').unwrap_or((s, ")"));
        Some((op.trim(), arguments(params.strip_suffix(')')?)))
    } else {
        let (op, params) = s.split_once(',').unwrap_or((s, ""));
        Some((
            op,
            if params.is_empty() {
                vec![]
            } else {
                params.split(',').collect()
            },
        ))
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Op {
    Count,
    Constant,
    Sum,
    Min,
    Max,
    First,
    Last,
    MinRow,
    MaxRow,
    Array,
    Unique,
    Concat,
    UniqueConcat,
    Mode,
    Histogram,
    Distinct,
    ToKeys,
    Percentile,
    Percentiles,
    Uni,
    Biv,
    Mean,
    Variance,
    Stddev,
    Covariance,
    Correlation,
    Regression,
    Reduce,
    Inject,
    Nested,
}
enum Composite {
    Subset(Input),
    Transform(Input),
    Fields(regex::Regex, Option<regex::Regex>),
}

// A literal child is shared by all buckets. A Perl factory constructs
// a separate child once per field or pair in each bucket.
enum Child {
    Fixed(Box<Function>),
    Factory(Box<crate::domain::FieldFactory>),
    InvalidFactory(&'static str),
}
impl Child {
    fn resolve<'a>(&'a self, generated: Option<&'a Function>) -> io::Result<&'a Function> {
        match self {
            Self::Fixed(plan) => Ok(plan),
            Self::Factory(_) => generated.ok_or_else(expression_error),
            Self::InvalidFactory(message) => {
                eprintln!("{message}");
                Err(crate::status_error(255))
            }
        }
    }
}
pub(crate) fn field_regex(text: &str, js: bool) -> Option<regex::Regex> {
    let val = unquote(text);
    let pattern = if let Some(body) = val
        .strip_prefix("qr")
        .or_else(|| (js && val.starts_with('/')).then_some(val))
    {
        let delim = body.chars().next()?;
        let (pat, flags) = body[delim.len_utf8()..].rsplit_once(match delim {
            '{' => '}',
            '(' => ')',
            '[' => ']',
            _ => delim,
        })?;
        if flags.is_empty() {
            pat.into()
        } else {
            format!("(?{flags}){pat}")
        }
    } else {
        val.to_owned()
    };
    regex::Regex::new(&pattern).ok()
}

struct Function {
    name: String,
    op: Op,
    x: Input,
    y: Input,
    param: String,
    percentiles: Vec<String>,
    reduce: Option<Box<[Expr; 2]>>,
    script: Option<Box<RefCell<Evaluator>>>,
    callbacks: Option<Box<[crate::domain::FieldClosure]>>,
    inner: Option<Box<(Composite, Child)>>,
}
fn expression_error() -> io::Error {
    eprintln!("Invalid field path or operation in aggregate expression");
    crate::status_error(255)
}
fn fold_expr(code: &str) -> Option<Expr> {
    Expr::parse(
        &code
            .replace("$a", "{{__accumulator}}")
            .replace("$b", "{{__mapped}}"),
        false,
    )
}
impl Function {
    fn fold(
        name: &str,
        map: &str,
        combine: &str,
        end: &str,
        inject: bool,
        js: bool,
    ) -> Option<Self> {
        let op = if inject { Op::Inject } else { Op::Reduce };
        // Perl only supplies $r to the map phase of a map/reduce fold
        // or the combine phase of inject. A reference in another phase
        // can fail, including on the second record rather than at startup.
        let unbound = |src: &str| src.contains("{{") || src.contains("$r");
        let recordless_read = unbound(end) || unbound(if inject { map } else { combine });
        if let (Some(map), Some(combine), Some(end)) = (
            (!js && !recordless_read).then(|| fold_expr(map)).flatten(),
            fold_expr(combine),
            fold_expr(end),
        ) {
            return Some(Self {
                name: name.into(),
                op,
                x: Input::Expression(Box::new(map)),
                y: Input::Empty,
                param: String::new(),
                percentiles: Vec::new(),
                reduce: Some(Box::new([combine, end])),
                script: None,
                callbacks: None,
                inner: None,
            });
        }
        let vm = Evaluator::aggregate(map, combine, end, js, if inject { "code" } else { "pre" })
            .ok()?;
        Some(Self {
            name: name.into(),
            op,
            x: Input::Empty,
            y: Input::Empty,
            param: String::new(),
            percentiles: Vec::new(),
            reduce: None,
            script: Some(Box::new(RefCell::new(vm))),
            callbacks: None,
            inner: None,
        })
    }
    fn constant(name: String, value: Value) -> Self {
        Self {
            name,
            op: Op::Constant,
            x: Input::Constant(value),
            y: Input::Empty,
            param: String::new(),
            percentiles: Vec::new(),
            reduce: None,
            script: None,
            callbacks: None,
            inner: None,
        }
    }

    fn domain(spec: &str) -> Option<Self> {
        let (name, body) = spec.split_once('=')?;
        let unescaped = crate::domain::unescape_snippets(body);
        let body = unescaped.trim().trim_end_matches(';').trim_end();
        if ((body.starts_with('{') && body.ends_with('}'))
            || (body.starts_with('[') && body.ends_with(']')))
            && !body.starts_with("{{")
            // A projection such as [ct(),sum("t")]->[1] selects an
            // aggregator. Arrows inside a literal are ordinary Perl.
            && split_terms(body, '-').len() == 1
        {
            return Some(Self::constant(name.into(), crate::domain::container(body)?));
        }
        // Bind closures while parsing the entire returned plan. A fold
        // or valuation can appear at any depth in a computed wrapper.
        let source = crate::domain::deferred_plan(body);
        if source.is_some() || crate::domain::has_valuation(body) {
            let factory = crate::domain::FieldFactory::new(source.as_deref().unwrap_or(body))?;
            let plan = factory.instantiate("", None)?;
            return Self::parse_bound(
                &format!("{name}={plan}"),
                true,
                false,
                false,
                Some(&factory),
            );
        }
        Self::parse(
            &format!("{name}={}", crate::domain::expression(body)?),
            true,
            false,
        )
    }
    fn parse(spec: &str, dl: bool, js: bool) -> Option<Self> {
        Self::parse_bound(spec, dl, js, false, None)
    }
    fn parse_bound(
        spec: &str,
        dl: bool,
        js: bool,
        fields: bool,
        factory: Option<&crate::domain::FieldFactory>,
    ) -> Option<Self> {
        let closure = |arg: &str| {
            factory?
                .closure(unquote(arg))
                .map(|callback| Input::FieldValuation(Box::new(callback)))
        };
        use Op::*;
        // Perl split drops trailing empty operands before deriving the name.
        let spec = if dl || js {
            spec
        } else {
            spec.trim_end_matches(',')
        };
        // make_aggregators uses a greedy name capture. The domain
        // language instead splits before code that may contain '='.
        let named = if !dl && !js {
            spec.rsplit_once('=')
        } else {
            spec.split_once('=')
                .filter(|(name, _)| !name.contains(['(', ',']))
        };
        let (name, s) = if let Some((name, s)) = named {
            (name.to_owned(), s)
        } else {
            (
                spec.split(',')
                    .map(|k| k.replacen('/', "_", 1))
                    .collect::<Vec<_>>()
                    .join("_"),
                spec,
            )
        };
        let (init, s) = if dl
            && (s.trim_start().starts_with(['$', '@', '%', '\\'])
                || s.trim_start().starts_with("my ")
                || s.trim_start().starts_with("our ")
                || s.trim_start().starts_with("local ")
                || s.trim_start().starts_with("use ")
                || s.trim_start().starts_with("state ")
                || s.trim_start().starts_with("($"))
        {
            let program = s.trim().trim_end_matches(';').trim_end();
            let parts = split_terms(program, ';');
            let body = *parts.last()?;
            let init = program.strip_suffix(body)?.trim_end();
            if init.is_empty() {
                return None;
            }
            if let Some((var, expr)) = init.trim_end_matches(';').split_once('=') {
                // A final reference to an aggregator assigned to a variable
                // names the aggregator itself, not a per-record operation.
                if var.trim().trim_start_matches("my ").trim() == body && body.starts_with('$') {
                    return Self::parse(&format!("{name}={}", expr.trim()), true, js);
                }
            }
            (init, body)
        } else {
            ("", s)
        };
        let mut s = if dl {
            s.trim()
        } else {
            s.trim_end_matches(',')
        };
        if dl && !js {
            if s.contains(';') {
                s = *split_terms(s, ';').last()?;
            }
            if unquoted_key(s) {
                return None;
            }
            if let Some((expr, _)) = s.split_once(") #") {
                s = &s[..expr.len() + 1];
            }
            while let Some(inner) = s.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
                s = inner.trim();
            }
        }
        let typed = dl && s.starts_with("type_agg(");
        while dl && s.starts_with("type_agg(") {
            s = s.strip_prefix("type_agg(")?.strip_suffix(')')?.trim();
        }
        if dl && !js {
            // The Perl domain language promotes scalar literals to constant
            // aggregators. A trailing expression supplies the return value.
            let literal = s
                .strip_prefix("type_scalar(")
                .and_then(|s| s.strip_suffix(')'))
                .map(str::trim)
                .or_else(|| {
                    s.rsplit_once(");")
                        .map(|(_, tail)| tail.trim())
                        .filter(|tail| !tail.is_empty())
                })
                .unwrap_or(s);
            let constant = if literal.is_empty() || literal == "undef" {
                Some(Value::Null)
            } else if literal.starts_with('\'') && literal.ends_with('\'') && literal.len() >= 2 {
                Some(Value::String(unquote(literal).into()))
            } else if literal.starts_with('"') && literal.ends_with('"') {
                serde_json::from_str::<String>(literal)
                    .ok()
                    .map(Value::String)
            } else if literal.parse::<f64>().is_ok() {
                Some(Value::Number(Number::coerce(literal)))
            } else {
                None
            };
            if let Some(value) = constant {
                return (!typed).then(|| Self::constant(name, value));
            }
        }
        let (op, args) = call(s, dl)?;
        // Bare s and y start substitution and transliteration operators.
        // Quoting the name makes it a field.
        // The Perl CLI also parses last(...) as a loop control statement.
        // _last(...) is the unambiguous domain language spelling.
        if dl && !js && (args.contains(&"s") || args.contains(&"y") || op == "last") {
            return None;
        }
        let op = if dl {
            op.strip_prefix('_').unwrap_or(op)
        } else {
            op
        };
        if dl
            && matches!(
                op,
                "for_field" | "xform" | "subset_aggregator" | "subset_agg"
            )
        {
            // A nested fold or factory can explicitly capture variables
            // from the same setup as its surrounding transform or filter.
            let nested = |child: &str| {
                let spec;
                let child =
                    if !js && !init.is_empty() && child.contains("<<") && child.contains('|') {
                        spec = format!("_={init} {child}");
                        &spec
                    } else {
                        child
                    };
                let child = Self::parse_bound(child, true, js, fields, factory)?;
                if !js && child.op == Constant {
                    return None;
                }
                Some(Child::Fixed(Box::new(child)))
            };
            let (wrapper, child) = match (op, args.as_slice()) {
                ("xform", [child, expr]) if unquote(expr).starts_with('\0') => {
                    (Composite::Transform(closure(expr)?), nested(child)?)
                }
                ("xform", [child, expr]) => {
                    let code = if js {
                        // TypeScript reads {{key}} from the aggregate's
                        // result, which is also $a.
                        snippet_text(expr)
                            .replace("{{", "{{__result/")
                            .replace("$a", "{{__result}}")
                    } else {
                        let body = deferred_snippet(expr, false)?;
                        // Binding the actual value keeps @$r, %$r, $#$r,
                        // string interpolation and lexical shadowing valid.
                        // Substituting a hash access for each occurrence of
                        // $r changes how Perl parses those expressions.
                        let direct = body.replace("{{", "{{__result/");
                        if !body.contains("$r") && Expr::parse(&direct, false).is_some() {
                            direct
                        } else {
                            format!("do {{ my $r = $r->{{__result}}; local @_ = (); {body}\n }}")
                        }
                    };
                    (
                        Composite::Transform(if !js && !init.is_empty() {
                            Input::dlkey(&format!("{init} <<{code}>>"), false)?
                        } else {
                            Input::snippet(&code, js)?
                        }),
                        nested(child)?,
                    )
                }
                ("subset_aggregator" | "subset_agg", [pred, child]) => (
                    Composite::Subset(if let Some(callback) = closure(pred) {
                        callback
                    } else if !js && !init.is_empty() {
                        Input::dlkey(&format!("{init} {pred}"), false)?
                    } else {
                        Input::snippet(&deferred_snippet(pred, js)?, js)?
                    }),
                    nested(child)?,
                ),
                ("for_field", [patterns @ .., template]) if (1..=2).contains(&patterns.len()) => {
                    if !js && patterns.iter().any(|pattern| pattern.starts_with('/')) {
                        // /.../ executes a match. qr/.../ constructs a regex.
                        return None;
                    }
                    let template = template.trim();
                    let bare_code =
                        !js && (template.starts_with("sub ") || template.starts_with("sub{"));
                    let captures = split_capture(snippet_text(template));
                    if !js && !init.is_empty() && captures.is_none() && !template.starts_with('"') {
                        // Even a template without explicit captures must
                        // compile and execute the preceding setup once.
                        crate::domain::interpolate(&format!("{init} 'ok'"))?;
                    }
                    let first = field_regex(patterns[0], js)?;
                    let second = if patterns.len() == 2 {
                        Some(field_regex(patterns[1], js)?)
                    } else {
                        None
                    };
                    // String templates interpolate at setup, whereas <<...>>
                    // and single quotes defer $f to the per-field factory.
                    let evaluated;
                    let body = if js {
                        evaluated = javascript_factory(template);
                        snippet_text(&evaluated)
                    } else if template.starts_with('"') && template.ends_with('"') {
                        evaluated = crate::domain::interpolate(&format!("{init} {template}"))?;
                        &evaluated
                    } else if quoted_code(template) {
                        evaluated = crate::domain::interpolate(template)?;
                        &evaluated
                    } else if template.starts_with("<<") || template.starts_with('\'') {
                        captured_body(snippet_text(template))
                    } else if bare_code {
                        template
                    } else {
                        // A preconstructed aggregate is not a factory.
                        return None;
                    };
                    let child = if unquote(template).starts_with('\0') {
                        Child::Factory(Box::new(factory?.nested(unquote(template))?))
                    } else if bare_code {
                        // Perl stringifies a bare code reference. The resulting
                        // call fails only when a matching field is encountered.
                        Child::InvalidFactory("Undefined subroutine CODE called in for_field")
                    } else if !js && setup_key(body, true) {
                        Child::InvalidFactory(
                            "Cannot look up a record during for_field factory evaluation",
                        )
                    } else if !js && !init.is_empty() && captures.is_some() {
                        let (names, _) = captures?;
                        let factory = crate::domain::FieldFactory::new(body)?;
                        factory.initialize(&capture_setup(init, names, "RecsPlan"))?;
                        Child::Factory(Box::new(factory))
                    } else if !js
                        && (body.contains("sub ")
                            || body.contains("sub{")
                            || body.starts_with("my "))
                    {
                        Child::Factory(Box::new(crate::domain::FieldFactory::new(body)?))
                    } else if let Some(child) = Self::parse_bound(body, true, js, true, factory) {
                        Child::Fixed(Box::new(child))
                    } else if !js {
                        let (op, args) = call(body, true).unwrap_or(("", vec![]));
                        if !op.is_empty()
                            && args.is_empty()
                            && body.ends_with("()")
                            && op.chars().all(|c| c.is_ascii_alphabetic())
                        {
                            Child::Fixed(Box::new(Self::parse(&format!("'{op}'"), true, false)?))
                        } else {
                            Child::Factory(Box::new(crate::domain::FieldFactory::new(body)?))
                        }
                    } else {
                        return None;
                    };
                    (Composite::Fields(first, second), child)
                }
                _ => return None,
            };
            return Some(Self {
                name,
                op: Nested,
                x: Input::Empty,
                y: Input::Empty,
                param: String::new(),
                percentiles: Vec::new(),
                reduce: None,
                script: None,
                callbacks: None,
                inner: Some(Box::new((wrapper, child))),
            });
        }
        if dl
            && matches!(
                op,
                "ii_agg"
                    | "ii_aggregator"
                    | "inject_into_agg"
                    | "inject_into_aggregator"
                    | "mr_agg"
                    | "mr_aggregator"
                    | "map_reduce_agg"
                    | "map_reduce_aggregator"
            )
        {
            if !(2..=3).contains(&args.len()) {
                return None;
            }
            let inject = op.starts_with('i');
            if args.iter().any(|arg| unquote(arg).starts_with('\0')) {
                let factory = factory?;
                let callbacks = args
                    .iter()
                    .map(|arg| factory.closure(unquote(arg)))
                    .collect::<Option<Vec<_>>>()?;
                let mut f = Self::constant(name, Value::Null);
                f.op = if inject { Inject } else { Reduce };
                f.callbacks = Some(callbacks.into_boxed_slice());
                return Some(f);
            }
            let mut setup = init.to_owned();
            let combine: &[&str] = if inject { &["a"] } else { &["a", "b"] };
            let mut f = Self::fold(
                &name,
                &fold_phase(args[0], &mut setup, js, &[])?,
                &fold_phase(args[1], &mut setup, js, combine)?,
                &fold_phase(
                    args.get(2).copied().unwrap_or("<<$a>>"),
                    &mut setup,
                    js,
                    &["a"],
                )?,
                op.starts_with('i'),
                js,
            )?;
            if !setup.is_empty() {
                if let Some(vm) = f.script.as_mut() {
                    vm.get_mut().initialize(&setup).ok()?;
                } else {
                    // Fully native fold operands do not require a worker,
                    // but the preceding user setup still runs once.
                    crate::domain::interpolate(&format!("{setup} 'ok'"))?;
                }
            }
            return Some(f);
        }
        let kind = match op {
            "count" | "ct" => Count,
            "sum" => Sum,
            "ord2uni" | "ord2univariate" => Uni,
            "ord2biv" | "ord2bivariate" => Biv,
            "avg" | "average" => Mean,
            "var" | "variance" => Variance,
            "stddev" => Stddev,
            "correlation" | "corr" | "correl" => Correlation,
            "covariance" | "cov" | "covar" => Covariance,
            "linearregression" | "linreg" => Regression,
            "max" | "maximum" => Max,
            "min" | "minimum" => Min,
            "first" | "firstrec" | "firstrecord" => First,
            "last" | "lastrec" | "lastrecord" => Last,
            "recformax" | "recordformax" | "recformaximum" | "recordformaximum" => MaxRow,
            "recformin" | "recordformin" | "recforminimum" | "recordforminimum" => MinRow,
            "array" | "records" | "recs" => Array,
            "uarray" => Unique,
            "concat" | "concatenate" => Concat,
            "uconcat" | "uconcatenate" => UniqueConcat,
            "mode" => Mode,
            "countby" | "cb" => Histogram,
            "dcount" | "dct" | "distinctcount" | "distinctct" => Distinct,
            "valuestokeys" | "vk" => ToKeys,
            "percentile" | "perc" => Percentile,
            "percentilemap" | "percmap" => Percentiles,
            _ => return None,
        };
        if dl
            && !js
            && args.is_empty()
            && !matches!(
                op,
                "records"
                    | "recs"
                    | "firstrec"
                    | "firstrecord"
                    | "lastrec"
                    | "lastrecord"
                    | "ct"
                    | "count"
            )
        {
            // The registry also exposes the zero-argument name of an
            // operator as a scalar. type_agg explicitly excludes scalars.
            return (!typed).then(|| Self::constant(name, op.into()));
        }
        let mut param = String::new();
        let mut percentiles = None;
        let mut y = Input::Empty;
        let argument = |raw: &str| {
            if let Some(input) = closure(raw) {
                return Some(input);
            }
            if fields {
                // Keep field bindings out of the record. Aggregators such
                // as recformax and recs return that record verbatim.
                let key = match call(raw, true) {
                    Some(("val" | "valuation" | "key" | "field", args)) if args.len() == 1 => {
                        args[0]
                    }
                    _ => raw,
                };
                match key {
                    "$f" | "$f1" | "\"$f\"" | "\"$f1\"" => return Some(Input::Field(0)),
                    "$f2" | "\"$f2\"" => return Some(Input::Field(1)),
                    _ => {}
                }
            }
            // Perl treats a bare CODE reference in an aggregate argument
            // as a field name. Only val(sub {...}) supplies the input row.
            // A dlkey, in contrast, accepts a subroutine directly.
            if dl
                && !js
                && raw
                    .trim()
                    .strip_prefix("sub")
                    .is_some_and(|body| body.trim_start().starts_with('{') && body.ends_with('}'))
            {
                return Some(Input::Empty);
            }
            if dl && !js {
                if let Some((names, body)) = raw
                    .strip_prefix("<<")
                    .and_then(|s| s.strip_suffix(">>"))
                    .and_then(split_capture)
                {
                    let code = scoped_code(names, body, &[]);
                    let mut vm = Evaluator::aggregate("", &code, "", false, "code").ok()?;
                    if !init.is_empty() {
                        vm.initialize(&capture_setup(init, names, "RecsCapture"))
                            .ok()?;
                    }
                    return Some(Input::Snippet(Box::new(RefCell::new(vm))));
                }
            }
            Input::parse(raw, dl, js)
        };
        let x = match kind {
            Count if args.is_empty() => Input::Empty,
            Count => return None,
            _ if matches!(
                op,
                "records" | "recs" | "firstrec" | "firstrecord" | "lastrec" | "lastrecord"
            ) && args.is_empty() =>
            {
                Input::Record
            }
            Concat | UniqueConcat | Percentile | Percentiles if args.len() == 2 => {
                let mut arg = args[0];
                if dl && !js {
                    while let Some(inner) = arg
                        .strip_prefix("type_scalar(")
                        .and_then(|v| v.strip_suffix(')'))
                    {
                        arg = inner.trim();
                    }
                }
                if dl && arg.starts_with("<<") {
                    return None;
                }
                param = if !dl {
                    arg.into()
                } else if !init.is_empty() && arg.starts_with('$') {
                    // A parameter and a deferred valuation can refer to the
                    // same setup variable. Literal assignments need no second eval.
                    let (_, value) = split_terms(init, ';')
                        .into_iter()
                        .rev()
                        .filter_map(|term| term.split_once('='))
                        .find(|(key, _)| key.trim().trim_start_matches("my ").trim() == arg)?;
                    let text = value.trim();
                    if text.starts_with('"') {
                        serde_json::from_str(text).ok()?
                    } else if text.starts_with('\'') || text.parse::<f64>().is_ok() {
                        unquote(text).into()
                    } else {
                        return None;
                    }
                } else if !js && arg.starts_with('q') && quoted_code(arg) {
                    crate::domain::interpolate(arg)?
                } else if kind == Percentiles && arg.starts_with('[') {
                    // An ARRAY preserves each key verbatim. Only scalar
                    // percentile lists use Perl's split(' ', ...) rules.
                    percentiles = Some(
                        arguments(arg.strip_prefix('[')?.strip_suffix(']')?)
                            .into_iter()
                            .map(|s| {
                                if s.starts_with('"') {
                                    serde_json::from_str::<String>(s).ok()
                                } else if let Ok(number) = s.parse::<f64>() {
                                    // Perl stringifies numeric array keys in scalar context.
                                    Some(crate::value::decimal(number, false))
                                } else {
                                    Some(unquote(s).to_owned())
                                }
                            })
                            .collect::<Option<Vec<_>>>()?,
                    );
                    String::new()
                } else if arg.starts_with('"') {
                    serde_json::from_str(arg).ok()?
                } else {
                    unquote(arg).into()
                };
                argument(args[1])?
            }
            Biv | Correlation | Covariance | Regression | ToKeys if args.len() == 2 => {
                y = argument(args[1])?;
                argument(args[0])?
            }
            Concat | UniqueConcat | Percentile | Percentiles | Biv | Correlation | Covariance
            | Regression | ToKeys
                if dl && !js =>
            {
                return None
            }
            _ if args.len() == 1 => argument(args[0])?,
            _ => return None,
        };
        Some(Self {
            name,
            op: kind,
            x,
            y,
            percentiles: if kind == Percentiles {
                percentiles.unwrap_or_else(|| param.split_whitespace().map(str::to_owned).collect())
            } else {
                Vec::new()
            },
            param,
            reduce: None,
            script: None,
            callbacks: None,
            inner: None,
        })
    }
}
#[derive(Default)]
struct FieldState {
    count: u64,
    cell: Cell,
    plan: Option<Box<Function>>,
}
#[derive(Default)]
struct Cell {
    value: Value,
    chosen: Value,
    values: Vec<Value>,
    incremental_array: Option<u64>,
    incremental_last: Option<u64>,
    shared_array: Option<u64>,
    counts: Row,
    moments: Option<Box<moments::Moments>>,
    decimal_operand: bool,
    quoted_extremum: bool,
    overloaded_moments: Option<Box<Value>>,
    observations: u64,
    nested: Option<Box<Cell>>,
    fields: std::collections::BTreeMap<String, FieldState>,
    fields_consumed: bool,
    seeded: bool,
}
fn arithmetic(v: &Value) -> Number {
    let n = v.num();
    n.integral().map(Number::Int).unwrap_or(n)
}
fn promote(v: &mut Value) {
    if let Value::String(s) = v {
        let n = Number::coerce(s);
        if !*PURE && n.float().is_finite() && n.to_string() == *s {
            *v = n.into()
        }
    }
}
fn exact(x: f64) -> Value {
    Number::Float(x)
        .integral()
        .map(Number::Int)
        .unwrap_or(Number::Float(x))
        .into()
}
impl Cell {
    // A map or injection sees the same input object as every other
    // aggregate in this bucket. A reducer has no current record.
    fn script_update(
        &mut self,
        f: &Function,
        vm: &RefCell<Evaluator>,
        row: &Row,
        n: u64,
    ) -> io::Result<Option<Row>> {
        if f.op == Op::Inject {
            self.seed(f)?;
        }
        let mut vm = vm.borrow_mut();
        if f.op == Op::Reduce {
            let (mapped, record) = vm.apply_with_record("pre", row, &Value::Null, &Value::Null)?;
            self.value = if n == 1 {
                mapped
            } else {
                vm.apply("code", row, &self.value, &mapped)?
            };
            Ok(record)
        } else {
            let (value, record) = vm.apply_with_record("code", row, &self.value, &Value::Null)?;
            self.value = value;
            Ok(record)
        }
    }
    fn update(
        &mut self,
        f: &Function,
        row: &Row,
        n: u64,
        id: u64,
        fields: [Option<&str>; 2],
        evaluated: Option<Value>,
    ) -> io::Result<()> {
        use Op::*;
        if let Some(inner) = &f.inner {
            let (wrapper, child) = inner.as_ref();
            let mut selected;
            let mut row = row;
            match wrapper {
                Composite::Subset(test) => {
                    // Perl passes the same record to the predicate and
                    // the selected aggregate. Numeric coercions and field
                    // assignments in the predicate are observable there.
                    let passed = match test {
                        Input::Expression(expr) => {
                            selected = row.clone();
                            let value = expr
                                .json_result(&mut selected)
                                .ok_or_else(expression_error)?;
                            row = &selected;
                            crate::expr::truth(&value)
                        }
                        Input::Snippet(vm)
                            if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() =>
                        {
                            let (value, updated) = vm.borrow_mut().apply_with_record(
                                "code",
                                row,
                                &Value::Null,
                                &Value::Null,
                            )?;
                            if let Some(updated) = updated {
                                selected = updated;
                                row = &selected;
                            }
                            crate::expr::truth(&value)
                        }
                        _ => crate::expr::truth(test.get(row)?.as_ref()),
                    };
                    if !passed {
                        return Ok(());
                    }
                }
                Composite::Fields(first, second) => {
                    for key in row.keys().filter(|k| first.is_match(k)) {
                        let mut add = |name: Option<&str>| -> io::Result<()> {
                            let field_id =
                                name.map_or_else(|| key.clone(), |name| format!("{key},{name}"));
                            let state = self.fields.entry(field_id).or_default();
                            if state.count == 0 {
                                if let Child::Factory(factory) = child {
                                    let plan = factory
                                        .instantiate(key, name)
                                        .ok_or_else(expression_error)?;
                                    let child_plan = Function::parse_bound(
                                        &plan,
                                        true,
                                        false,
                                        false,
                                        Some(factory),
                                    )
                                    .ok_or_else(expression_error)?;
                                    state.plan = Some(Box::new(child_plan));
                                }
                            }
                            state.count += 1;
                            state.cell.update(
                                child.resolve(state.plan.as_deref())?,
                                row,
                                state.count,
                                id,
                                [Some(key), name],
                                None,
                            )
                        };
                        if let Some(re) = second {
                            for name in row.keys().filter(|k| re.is_match(k)) {
                                add(Some(name))?;
                            }
                        } else {
                            add(None)?
                        }
                    }
                    return Ok(());
                }
                _ => {}
            }
            self.observations += 1;
            return self.nested.get_or_insert_with(Default::default).update(
                child.resolve(None)?,
                row,
                self.observations,
                id,
                fields,
                None,
            );
        }
        if f.op == Count {
            return Ok(());
        }
        if f.op == Inject {
            self.seed(f)?;
        }
        if let Some(callbacks) = &f.callbacks {
            let map = |row| callbacks[0].get(row);
            if f.op == Reduce {
                let mapped = map(row)?;
                self.value = if n == 1 {
                    mapped
                } else {
                    callbacks[1].fold(&Row::new(), vec![self.value.clone(), mapped])?
                };
            } else {
                self.value = callbacks[1].fold(row, vec![self.value.clone()])?;
            }
            return Ok(());
        }
        if let Some(vm) = &f.script {
            self.script_update(f, vm, row, n)?;
            return Ok(());
        }
        if f.op == Constant {
            return Ok(());
        }
        let snapshot = || {
            let value = Value::Record(row.clone());
            if id == 0 {
                value
            } else {
                Value::Shared(id, Box::new(value))
            }
        };
        let x = if let Some(value) = evaluated {
            std::borrow::Cow::Owned(value)
        } else if matches!(f.x, Input::Record) {
            std::borrow::Cow::Owned(snapshot())
        } else if f.op == Inject {
            std::borrow::Cow::Borrowed(&Value::Null)
        } else {
            f.x.get_for_fields(row, fields)?
        };
        // An aggregator that computes works on the number alone. One that
        // picks a value out hands on the value as it was written.
        let x = if matches!(
            f.op,
            First | Last | Array | Unique | Min | Max | Percentile | Percentiles
        ) || x.as_number().is_none()
        {
            x
        } else {
            match &*x {
                // The common case, without a copy of the token.
                Value::Literal(pair) if pair.2.is_some() && pair.1.is_empty() => {
                    std::borrow::Cow::Owned(Value::Number(pair.0))
                }
                Value::Literal(pair) if pair.2.is_some() => {
                    std::borrow::Cow::Owned(x.into_owned().unspelled())
                }
                _ => x,
            }
        };
        if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
            // These aggregators put the scalar into a hash, compare it or
            // stringify it. Unlike sum/count they warn for a missing value.
            if x.is_null() {
                match f.op {
                    Distinct | Unique | UniqueConcat => {
                        eprintln!("Use of uninitialized value $value in hash element")
                    }
                    ToKeys => eprintln!("Use of uninitialized value $key in anonymous hash"),
                    Concat => eprintln!("Use of uninitialized value in join or string"),
                    _ => (),
                }
            }
        }
        match f.op {
            Sum if !x.is_null() => {
                self.decimal_operand |= x.wide_decimal();
                self.value = if self.value.is_null() {
                    x.into_owned()
                } else if matches!(self.value, Value::PerlRef(_))
                    || matches!(x.as_ref(), Value::PerlRef(_))
                {
                    crate::snippets::ChainPerl::operand("add", &self.value, &x)?
                } else {
                    let bad =
                        self.value.warn_numeric("addition (+)") | x.warn_numeric("addition (+)");
                    let total = arithmetic(&self.value).math(arithmetic(&x), "+").unwrap();
                    // Adding a quoted decimal first converts it to an
                    // NV, even if its fractional part consists of zeros.
                    // Keep wide whole sums exact, independent of history.
                    let decimal = |v: &Value| matches!(v, Value::String(s) if s.contains('.'));
                    if (bad || decimal(&self.value) || decimal(&x)) && total.float().abs() < 1e15 {
                        total.float().into()
                    } else {
                        Value::arithmetic_result(total, self.decimal_operand)
                    }
                }
            }
            First if self.value.is_null() => self.value = x.into_owned(),
            Last if !x.is_null() => {
                if let Some(id) = self.incremental_last.take() {
                    crate::snippets::take_revision(id);
                }
                self.value = x.into_owned();
            }
            Min | Max | MaxRow | MinRow => {
                let record = matches!(f.op, MaxRow | MinRow);
                // A record without the field cannot hold its extreme
                // value. Perl compared the missing value as 0 for the
                // record forms, contradicting min and max beside them.
                if x.is_null() {
                    return Ok(());
                }
                // Undef inputs do not participate in extrema. The first
                // defined sample keeps its string type until compared.
                let compared = n > 1 && !self.value.is_null();
                if compared {
                    self.value.warn_numeric("numeric comparison");
                    x.warn_numeric("numeric comparison");
                }
                // A numeric comparison with a fraction or wide NV can
                // add a floating representation to either operand. XS
                // uses that spelling even if the old extremum wins.
                let floating = |v: &Value| {
                    v.wide_decimal()
                        || matches!(v, Value::String(s) if matches!(Number::coerce(s), Number::Float(f) if f.fract() != 0.))
                        || matches!(v, Value::Number(Number::Float(f)) if f.fract() != 0. || f.abs() >= 9_007_199_254_740_992.)
                };
                let floating_comparison = compared
                    && !record
                    && (!*PURE || *crate::value::JSON_XS)
                    && (floating(&self.value) || floating(&x));
                // rec() denotes the same reference across all the field
                // aggregators for this row. A clone's address changes as
                // it moves into the cell. Order whole-record references
                // by arrival, as for the synthetic labels in group_label.
                let cmp = if matches!(f.x, Input::Record) {
                    Some(Ordering::Less)
                } else {
                    self.value.num().cmp_numeric(x.num())
                };
                let better = if matches!(f.op, Max | MaxRow) {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
                if n == 1
                    || self.value.is_null()
                    || cmp == Some(better)
                    // Perl's record selectors keep the previous row only
                    // for a strict win. An unordered comparison picks the
                    // later row, just like a tie.
                    || (record && matches!(cmp, None | Some(Ordering::Equal)))
                {
                    self.quoted_extremum = false;
                    self.value = x.into_owned();
                    if record {
                        self.chosen = snapshot()
                    }
                }
                // A long quoted ID does not acquire an exact IV when
                // Perl had to compare it as a floating-point value.
                self.quoted_extremum |= floating_comparison
                    && matches!(&self.value,
                    Value::String(s) if Number::coerce(s).float().abs() >= 1e15);
                // The extreme value is the value its record has, with its
                // type and spelling. Comparing it does not make a quoted
                // number a number: Perl with an XS JSON module did.
                let retyped = crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
                if compared && !self.quoted_extremum && retyped {
                    promote(&mut self.value);
                }
                if floating_comparison && retyped {
                    self.value.cache_float();
                }
            }
            Array | Concat | Percentile | Percentiles => {
                if !x.is_null() || matches!(f.op, Array | Concat) {
                    self.values.push(x.into_owned())
                }
            }
            Unique | UniqueConcat | Histogram | Distinct | Mode => {
                if x.is_null() && !matches!(f.op, Unique | UniqueConcat | Distinct) {
                    return Ok(());
                }
                let slot = self
                    .counts
                    .entry(x.group_label(n))
                    .or_insert_with(|| 0.into());
                *slot = slot.num().math(Number::Int(1), "+").unwrap().into();
            }
            ToKeys => {
                self.counts.insert(
                    x.group_label(n),
                    f.y.get_for_fields(row, fields)?.into_owned(),
                );
            }
            Uni | Biv => {
                let y = f.y.get_for_fields(row, fields)?;
                if x.is_null() || (f.op == Biv && y.is_null()) {
                    return Ok(());
                }
                self.observations += 1;
                self.moments.get_or_insert_with(Default::default).push(
                    f.op,
                    self.observations,
                    x.num(),
                    y.num(),
                );
            }
            Mean | Variance | Stddev
                if matches!(x.as_ref(), Value::PerlRef(_)) || self.overloaded_moments.is_some() =>
            {
                // A chain can mix ordinary samples with Perl objects. Undo
                // the origin shift once when entering overloaded arithmetic.
                let prior = self
                    .overloaded_moments
                    .take()
                    .map(|s| *s)
                    .unwrap_or_else(|| {
                        match &self.moments {
                            Some(moments) => moments.perl_sums(self.observations),
                            None => Value::Null,
                        }
                    });
                self.overloaded_moments = Some(Box::new(crate::snippets::ChainPerl::operand(
                    "moments", &prior, &x,
                )?));
            }
            Mean | Variance | Stddev | Covariance | Correlation | Regression => {
                // A record without the value is not a sample. Perl added
                // it as 0, so an average could fall below the minimum
                // and a correlation could change sign.
                let y = f.y.get_for_fields(row, fields)?;
                let paired = matches!(f.op, Covariance | Correlation | Regression);
                if x.is_null() || (paired && y.is_null()) {
                    return Ok(());
                }
                x.warn_numeric("multiplication (*)");
                y.warn_numeric("multiplication (*)");
                self.decimal_operand |= x.wide_decimal();
                self.observations += 1;
                self.moments.get_or_insert_with(Default::default).push(
                    f.op,
                    self.observations,
                    x.num(),
                    y.num(),
                );
            }
            Reduce | Inject => {
                if n == 1 && f.op == Reduce {
                    self.value = x.into_owned();
                    return Ok(());
                }
                let mut input = row.clone();
                input.insert("__accumulator".into(), self.value.clone());
                input.insert("__mapped".into(), x.into_owned());
                self.value = f.reduce.as_ref().unwrap()[0]
                    .run(&mut input)
                    .ok_or_else(expression_error)?;
            }
            _ => {}
        }
        Ok(())
    }
    // An empty subset still has an inject accumulator. Incremental
    // output can finalize it repeatedly before the first matching row.
    fn seed(&mut self, f: &Function) -> io::Result<()> {
        if !self.seeded {
            let row = Row::new();
            self.value = if let Some(callbacks) = &f.callbacks {
                callbacks[0].get(&row)?
            } else if let Some(vm) = &f.script {
                vm.borrow_mut()
                    .apply("pre", &row, &Value::Null, &Value::Null)?
            } else {
                f.x.get(&row)?.into_owned()
            };
            self.seeded = true;
        }
        Ok(())
    }
    // Array reducers concatenate the previous result and the new item.
    // Perl code running after an incremental emission can mutate that
    // previous array before it is reused, including by removing items.
    fn resume_array(&mut self) {
        if let Some(values) = self
            .incremental_array
            .take()
            .and_then(crate::snippets::take_array)
        {
            self.values = values;
        }
    }
    fn result(&mut self, f: &Function, n: u64) -> io::Result<Value> {
        use Op::*;
        if let Some(inner) = &f.inner {
            let (wrapper, child) = inner.as_ref();
            if let Composite::Fields(..) = wrapper {
                // Perl's ForField::squish replaces each (plan, state)
                // pair with its result. Further finalization is invalid,
                // including the second original row under --no-bucket.
                if self.fields_consumed {
                    eprintln!("Cannot reuse a finalized for_field accumulator as an ARRAY ref");
                    return Err(crate::status_error(255));
                }
                self.fields_consumed = !self.fields.is_empty()
                    && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default();
                let mut values = Row::new();
                for (key, state) in &mut self.fields {
                    values.insert(
                        key.clone(),
                        state
                            .cell
                            .result(child.resolve(state.plan.as_deref())?, state.count)?,
                    );
                }
                return Ok(values.into());
            }
            let v = self
                .nested
                .get_or_insert_with(Default::default)
                .result(child.resolve(None)?, self.observations)?;
            if let Composite::Transform(Input::FieldValuation(callback)) = wrapper {
                return callback.transform(v);
            }
            if let Composite::Transform(expr) = wrapper {
                return Ok(expr.get(&Row::from([("__result".into(), v)]))?.into_owned());
            }
            return Ok(v);
        }
        if f.op == Inject {
            self.seed(f)?;
        }
        if n == 0
            && matches!(
                f.op,
                Concat
                    | Mean
                    | Variance
                    | Stddev
                    | Covariance
                    | Correlation
                    | Regression
                    | MaxRow
                    | MinRow
            )
        {
            return Err(io::Error::other(
                "Can't use an undefined value as an ARRAY reference",
            ));
        }
        if let Some(callbacks) = &f.callbacks {
            return match callbacks.get(2) {
                Some(end) => end.fold(&Row::new(), vec![self.value.clone()]),
                None => Ok(self.value.clone()),
            };
        }
        if let Some(vm) = &f.script {
            return vm
                .borrow_mut()
                .apply("post", &Row::new(), &self.value, &Value::Null);
        }
        if f.op == Mode && self.counts.is_empty() {
            eprintln!("Use of uninitialized value $max_key in hash element");
        }
        Ok(match f.op {
            Constant => f.x.get(&Row::new())?.into_owned(),
            Count if n > 0 => n.into(),
            MaxRow | MinRow => self.chosen.clone(),
            Array if n > 0 => Value::Array(self.values.clone()),
            Concat => self
                .values
                .iter()
                .map(Value::text)
                .collect::<Vec<_>>()
                .join(&f.param)
                .into(),
            Unique => Value::Array(self.counts.keys().cloned().map(Value::String).collect()),
            UniqueConcat => self
                .counts
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(&f.param)
                .into(),
            Distinct => self.counts.len().into(),
            Histogram | ToKeys => self.counts.clone().into(),
            Mode => self
                .counts
                .iter()
                .max_by_key(|(_, v)| v.num().integral())
                .map(|(k, _)| k.clone())
                .into(),
            Percentile | Percentiles => {
                for value in &self.values {
                    value.warn_numeric("sort");
                }
                self.values
                    .sort_by(|a, b| a.num().cmp_numeric(b.num()).unwrap_or(Ordering::Equal));
                let at = |p: &str| {
                    let len = self.values.len();
                    if p.trim_ascii().parse::<f64>().is_err() {
                        Value::String(p.to_owned()).warn_numeric("division (/)");
                    }
                    let index = (len as f64 * (Number::coerce(p).float() / 100.)) as isize;
                    let i = if index < 0 {
                        len.wrapping_add_signed(index)
                    } else {
                        index as usize
                    };
                    let mut v = self
                        .values
                        .get(if i == len { i.saturating_sub(1) } else { i })
                        .cloned()
                        .unwrap_or_default();
                    // A percentile is one of the values, with its type and
                    // spelling. Sorting does not make a quoted number a
                    // number: Perl with an XS JSON module did.
                    if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                        // A whole number a snippet computed is an integer.
                        let computed = !matches!(f.x, Input::Key(_) | Input::Field(_));
                        return match v {
                            Value::Number(Number::Float(x)) if len > 1 && computed => exact(x),
                            v => v,
                        };
                    }
                    if len > 1 {
                        if let Value::Number(Number::Float(x)) = v {
                            v = exact(x);
                        } else {
                            promote(&mut v)
                        }
                    } else if let Value::String(s) = &v {
                        // Perl's numeric sort still inspects the sole
                        // element. XS writes a canonical numeric string
                        // through its floating point slot in that case.
                        let number = Number::coerce(s);
                        if !*PURE && number.to_string() == *s {
                            v = number.float().into();
                        }
                    }
                    v
                };
                if f.op == Percentile {
                    at(&f.param)
                } else {
                    Value::Object(f.percentiles.iter().map(|k| (k.clone(), at(k))).collect())
                }
            }
            Uni | Biv if self.observations == 0 => Value::Null,
            Uni | Biv => self.moments.as_ref().unwrap().result(
                f.op,
                self.observations,
                self.decimal_operand,
            )?,
            Mean | Variance | Stddev if self.overloaded_moments.is_some() => {
                let moments = self.overloaded_moments.as_deref().unwrap();
                let Value::Array(values) = moments else {
                    return Err(expression_error());
                };
                let (op, argument) = match f.op {
                    Mean => ("divide", &values[0]),
                    Stddev => ("stddev", moments),
                    _ => ("variance", moments),
                };
                crate::snippets::ChainPerl::operand(op, argument, &n.into())?
            }
            Mean | Variance | Stddev | Covariance | Correlation | Regression => {
                match &self.moments {
                    Some(moments) => {
                        match moments.result(f.op, self.observations, self.decimal_operand) {
                            // Too few of the group's records had the
                            // values for this statistic. That is no
                            // result, as when none had them.
                            Err(e)
                                if self.observations < n
                                    && e.to_string().starts_with("Illegal division by zero") =>
                            {
                                Value::Null
                            }
                            value => value?,
                        }
                    }
                    None => Value::Null,
                }
            }
            Reduce | Inject => f.reduce.as_ref().unwrap()[1]
                .run(&mut Row::from([(
                    "__accumulator".into(),
                    self.value.clone(),
                )]))
                .ok_or_else(expression_error)?,
            _ => self.value.clone(),
        })
    }
}

enum Level {
    Keys(String),
    Key {
        name: String,
        source: Input,
        capacity: Option<usize>,
        cube: bool,
    },
    Window(usize),
    Dedup(crate::dedup::Spec),
    Session {
        time: String,
        gap: f64,
        field: String,
    },
}
impl Level {
    fn parse(s: &str, dl: bool, js: bool) -> Option<Self> {
        if dl && !js {
            return crate::domain::window(s).map(Self::Window);
        }
        let (op, args) = call(s, dl)?;
        // Only window is callable as a typed clumper in Perl's registry.
        // The key family works through -c (comma syntax) and -k.
        if dl && op != "window" {
            return None;
        }
        match (op, args.as_slice()) {
            ("session", [key, limit, ..]) if args.len() <= 3 => {
                let field = args
                    .get(2)
                    .copied()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("session");
                if key.is_empty()
                    || key.starts_with(['@', '!'])
                    || limit.starts_with('-')
                    || limit.trim() != *limit
                    || field.starts_with(['@', '!', '#'])
                    || matches!(field, "" | "constructor" | "prototype" | "__proto__")
                    || field.contains(['/', '\\'])
                {
                    return None;
                }
                let gap = serde_json::from_str::<serde_json::Number>(limit)
                    .ok()?
                    .as_f64()?;
                Some(Self::Session {
                    time: key.to_string(),
                    gap,
                    field: field.into(),
                })
            }
            ("window", [n]) => Some(Self::Window(n.trim().parse().ok()?)),
            ("dedup", args) => Some(Self::Dedup(crate::dedup::Spec::parse(args)?)),
            ("keyperfect" | "key" | "cubekeyperfect" | "cubekey", [k]) => {
                let source = Input::parse(k, dl, js)?;
                let Input::Key(name) = &source else {
                    return None;
                };
                Some(Self::Key {
                    name: name.clone(),
                    source,
                    capacity: (op == "key" && !dl).then_some(1),
                    cube: op.starts_with("cube"),
                })
            }
            ("keylru" | "key", [k, n]) if !dl => Some(Self::Key {
                name: (*k).into(),
                source: Input::parse(k, dl, js)?,
                capacity: Some(n.trim().parse().ok()?),
                cube: false,
            }),
            _ => None,
        }
    }
}
#[derive(Default)]
struct Plan {
    subcommand: Option<crate::pipeline::Factory>,
    functions: Vec<Function>,
    replaced: Vec<String>,
    nested_keys: Vec<String>,
    incremental: bool,
    originals: bool,
    release_window: bool,
}
#[derive(Clone, PartialEq, Eq, Hash)]
enum GroupKey {
    Text(String),
    Reference(u64),
}

#[derive(Default)]
struct Bucket {
    stage: Option<Box<crate::pipeline::Stage>>,
    keys: Row,
    conflicting_key: bool,
    count: u64,
    state: Vec<Cell>,
    history: VecDeque<(u64, Row)>,
    groups: LinkedHashMap<GroupKey, Bucket>,
    seen: Option<Box<crate::dedup::Seen>>,
    session: Option<Box<Session>>,
}

struct Session {
    last: f64,
    number: u64,
    child: Bucket,
}
impl Bucket {
    fn emit(&mut self, plan: &Plan, out: &mut impl Write) -> io::Result<()> {
        if self.conflicting_key {
            eprintln!("Can't use string as a HASH ref in collate grouping keys");
            return Err(crate::status_error(255));
        }
        self.state.resize_with(plan.functions.len(), Cell::default);
        let mut emit = |base: &Row, source: Option<u64>| -> io::Result<()> {
            // BaseClumperCallback runs finalizers once per output row.
            // In particular they can mutate captured variables.
            let mut result = Vec::with_capacity(plan.functions.len());
            for (f, cell) in plan.functions.iter().zip(&mut self.state) {
                // Incremental output repeats the final accumulator at
                // EOF. Buffered consumers see two references to that
                // array, even when neither had been edited on emission.
                let repeated_array = cell.incremental_array;
                cell.resume_array();
                // A callback can return its accumulator directly. Keep
                // the live value across updates to intervening groups.
                if plan.incremental && crate::value::is_intermediate() && f.op == Op::Inject {
                    if let Value::Shared(id, _) = &mut cell.value {
                        *id |= 1 << 50;
                    }
                }
                if plan.incremental && crate::value::is_intermediate() && f.op == Op::First {
                    cell.value.share_tree(true);
                }
                // Last changes on each non-null input. Carry the last
                // consumer's edits until the next emission without
                // retaining every superseded object in the interpreter.
                if plan.incremental && crate::value::is_intermediate() && f.op == Op::Last {
                    if let Some(id) = cell.incremental_last.take() {
                        if let Some(previous) = crate::snippets::take_revision(id) {
                            if cell.value.is_container() {
                                cell.value = previous;
                            }
                        }
                    }
                }
                let mut value = cell.result(f, self.count)?;
                if plan.incremental
                    && crate::value::is_intermediate()
                    && f.op == Op::Last
                    && matches!(value, Value::Array(_) | Value::Object(_))
                {
                    let id = Value::new_id(false) | (1 << 48);
                    cell.incremental_last = Some(id);
                    value = Value::Shared(id, Box::new(value));
                } else if plan.incremental
                    && crate::value::is_intermediate()
                    && matches!(f.op, Op::Array)
                    && value.as_array().is_some()
                {
                    let id = repeated_array.unwrap_or_else(|| Value::new_id(false) | (1 << 48));
                    cell.incremental_array = Some(id);
                    value = Value::Shared(id, Box::new(value));
                } else if plan.originals
                    && crate::value::is_intermediate()
                    && f.op == Op::Array
                    && matches!(value, Value::Array(_))
                {
                    // All original records in a bucket see the same
                    // array. A downstream pop must affect the next copy.
                    let id = *cell.shared_array.get_or_insert_with(|| Value::new_id(true));
                    value = Value::Shared(id, Box::new(value));
                }
                result.push((&f.name, value));
            }
            let mut row = base.clone();
            // With --no-bucket, Perl also treats original field names as
            // output key specs when constructing the result record.
            if plan.originals && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                for name in base.keys().filter(|k| k.contains('/')) {
                    if let Some(value) = row.remove(name) {
                        let slot = path_mut(&mut row, name).ok_or_else(|| {
                            io::Error::other(format!("Cannot expand output key {name}"))
                        })?;
                        *slot = value;
                    }
                }
            }
            // Perl first combines the aggregate record and the literal
            // group names, then expands nested group paths. Thus n/z
            // replaces a group named n, but coexists with a group n/q.
            for parent in &plan.replaced {
                row.remove(parent);
            }
            for (name, value) in &result {
                let Some(slot) = path_mut(&mut row, name) else {
                    return Err(crate::key_error(format!(
                        "Cannot look for {name} in scalar"
                    )));
                };
                *slot = value.clone();
            }
            // Perl merges the aggregate roots first, then expands the
            // literal nested group names. A group at n/p therefore wins
            // over an aggregate at n/p, and cannot descend through n=ct.
            for name in &plan.nested_keys {
                if let Some(value) = lookup(base, name) {
                    let Some(slot) = path_mut(&mut row, name) else {
                        eprintln!("Cannot expand group key {name} through a scalar");
                        return Err(crate::status_error(255));
                    };
                    *slot = value.clone();
                }
            }
            crate::snippets::refresh_row(&mut row, None);
            // A no-bucket row is a fresh hash of the original fields
            // plus results. A previous callback may already have changed
            // its source through an aggregate such as recs.
            crate::value::write_tagged(out, &row, source.map(|id| id | (1 << 49)))?;
            writeln!(out)
        };
        if plan.originals {
            for (id, row) in &mut self.history {
                crate::snippets::refresh_row(row, Some(*id));
                emit(row, Some(*id))?
            }
        } else {
            emit(&self.keys, None)?
        }
        Ok(())
    }
    fn child(
        &mut self,
        plan: &Plan,
        name: &str,
        value: &Value,
        capacity: Option<usize>,
        cube: bool,
    ) -> &mut Bucket {
        // Each decoded object or array is a distinct Perl
        // reference. The parser can reuse the same allocation
        // for the next record, so its address is not a group ID.
        let k = if value.is_fresh_container() {
            self.count += 1;
            GroupKey::Reference(self.count)
        } else {
            GroupKey::Text(value.key_text())
        };
        let build = || {
            let mut keys = self.keys.clone();
            // A cube can put the scalar ALL where another key
            // expects an object. Perl diagnoses it at emission.
            let mut conflicting_key = self.conflicting_key;
            // multiplex adds a top-level field named by the
            // group spec. Interpreting it as a destination path
            // here would replace the child's entire parent.
            let slot = if plan.subcommand.is_some()
                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
            {
                Some(keys.entry(name.to_owned()).or_default())
            } else {
                path_mut(&mut keys, name)
            };
            if let Some(slot) = slot {
                if cube && slot.is_container() && matches!(value, Value::String(s) if s=="ALL") {
                    conflicting_key = true;
                }
                *slot = if value.is_null() {
                    "".into()
                } else if capacity.is_none()
                    && (matches!(value, Value::Compared(_) | Value::ExactKey(_))
                        || matches!(value, Value::Number(Number::Float(x)) if !x.is_finite()))
                {
                    value.text().into()
                } else {
                    value.clone()
                };
            } else {
                conflicting_key = true;
            }
            Bucket {
                keys,
                conflicting_key,
                ..Default::default()
            }
        };
        if capacity.is_none() {
            // Plain groups retain insertion order. An occupied entry gives
            // us the existing child after just one hash and lookup.
            return self.groups.entry(k).or_insert_with(build);
        }
        if !self.groups.contains_key(&k) {
            self.groups.insert(k.clone(), build());
        }
        self.groups.get_refresh(&k).unwrap()
    }
    fn push(
        &mut self,
        plan: &Plan,
        levels: &[Level],
        id: u64,
        row: &Row,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let Some((first, rest)) = levels.split_first() else {
            if let Some(factory) = &plan.subcommand {
                if self.stage.is_none() {
                    self.stage = Some(Box::new(factory.stage()?))
                }
                return factory.feed(self.stage.as_deref_mut().unwrap(), row, id, &self.keys, out);
            }
            self.count += 1;
            if plan.originals {
                self.history.push_back((id, row.clone()))
            }
            if self.count == 1 {
                self.state.resize_with(plan.functions.len(), Cell::default)
            }
            // A Perl valuation can change the record seen by later
            // aggregators. A record already selected by an earlier
            // aggregate is a reference to that same row.
            let mut current = std::borrow::Cow::Borrowed(row);
            let mut selected = false;
            let mut assigned = false;
            for (f, state) in plan.functions.iter().zip(&mut self.state) {
                if let Some(vm) = &f.script {
                    if let Some(changed) = state.script_update(f, vm, &current, self.count)? {
                        current = std::borrow::Cow::Owned(changed);
                        assigned = true;
                    }
                    continue;
                }
                let evaluated = match &f.x {
                    Input::Snippet(_) | Input::FieldValuation(_)
                        if f.inner.is_none()
                            && f.script.is_none()
                            && !matches!(f.op, Op::Constant | Op::Count | Op::Inject)
                            && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() =>
                    {
                        let (value, changed) = f.x.evaluate(&current)?;
                        if let Some(changed) = changed {
                            current = std::borrow::Cow::Owned(changed);
                            assigned = true;
                        }
                        Some(value)
                    }
                    _ => None,
                };
                state.resume_array();
                state.update(f, &current, self.count, id, [None; 2], evaluated)?;
                if matches!(f.x, Input::Record) || matches!(f.op, Op::MinRow | Op::MaxRow) {
                    selected = true;
                }
            }
            if assigned {
                if let Some((_, last)) = self.history.back_mut() {
                    last.clone_from(&current);
                }
                if selected {
                    for cell in &mut self.state {
                        for value in [
                            Some(&mut cell.value),
                            Some(&mut cell.chosen),
                            cell.values.last_mut(),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            if let Value::Shared(source, record) = value {
                                if id == *source {
                                    **record = Value::Record(current.clone().into_owned());
                                }
                            }
                        }
                    }
                }
            }
            if plan.incremental {
                self.emit(plan, out)?
            }
            return Ok(());
        };
        match first {
            Level::Keys(_) => unreachable!(),
            Level::Dedup(spec) => {
                if self
                    .seen
                    .get_or_insert_with(Default::default)
                    .first(spec, row)?
                {
                    let mut inner = Bucket {
                        keys: self.keys.clone(),
                        ..Default::default()
                    };
                    inner.push(plan, rest, id, row, out)?;
                    inner.finish(plan, rest, out)?;
                }
            }
            Level::Session { time, gap, field } => {
                if row.contains_key(field) || self.keys.contains_key(field) {
                    return Err(io::Error::other("Session field already exists"));
                }
                let t = crate::expr::path(row, time)
                    .and_then(Value::as_number)
                    .map(Number::float)
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| io::Error::other("Expected a numeric timestamp"))?;
                if self.session.as_ref().is_some_and(|s| t < s.last) {
                    return Err(io::Error::other("Decreasing timestamp"));
                }
                if self.session.as_ref().is_none_or(|s| t - s.last > *gap) {
                    let number = if let Some(previous) = self.session.take() {
                        previous.child.finish(plan, rest, out)?;
                        previous.number + 1
                    } else {
                        1
                    };
                    let mut child = Bucket {
                        keys: self.keys.clone(),
                        ..Default::default()
                    };
                    child.keys.insert(field.clone(), number.into());
                    self.session = Some(Box::new(Session {
                        last: t,
                        number,
                        child,
                    }));
                }
                let session = self.session.as_mut().unwrap();
                session.last = t;
                let mut event = row.clone();
                event.insert(field.clone(), session.number.into());
                // The session label belongs to a new top-level record. Refreshing
                // the input ID would replace this copy and discard the label.
                // Cloned nested fields retain their own shared identities.
                let event_id = if id == 0 {
                    0
                } else {
                    Value::new_id(plan.originals || plan.incremental)
                };
                session.child.push(plan, rest, event_id, &event, out)?;
            }
            Level::Window(n) => {
                let mut member = row.clone();
                if crate::value::is_intermediate() {
                    // A field aggregate can expose a nested hash or array
                    // without ever exporting the containing record.
                    Value::share_fields(&mut member, !plan.release_window);
                }
                self.history.push_back((id, member));
                if self.history.len() > *n {
                    if let Some((expired, mut dropped)) =
                        self.history.pop_front().filter(|_| plan.release_window)
                    {
                        crate::snippets::consume_revision(&mut dropped, Some(expired));
                    }
                }
                if self.history.len() == *n {
                    let mut inner = Bucket {
                        keys: self.keys.clone(),
                        ..Default::default()
                    };
                    crate::snippets::ChainPerl::refresh_window(&self.history)?;
                    if let Some(factory) = plan.subcommand.as_ref().filter(|_| rest.is_empty()) {
                        if factory.delta_window(&mut self.history, &self.keys, out)? {
                            return Ok(());
                        }
                    }
                    for (source, r) in &mut self.history {
                        crate::snippets::refresh_row(r, Some(*source));
                        inner.push(plan, rest, *source, r, out)?
                    }
                    inner.finish(plan, rest, out)?;
                }
            }
            Level::Key {
                name,
                source,
                capacity,
                cube,
            } => {
                let (key, changed) = source.evaluate(row)?;
                let row = changed.as_ref().unwrap_or(row);
                let mut add = |value: &Value| -> io::Result<()> {
                    let next = self.child(plan, name, value, *capacity, *cube);
                    next.push(plan, rest, id, row, out)?;
                    if capacity.is_some_and(|n| self.groups.len() > n) {
                        self.groups.pop_front().unwrap().1.finish(plan, rest, out)?;
                    }
                    Ok(())
                };
                add(&key)?;
                if *cube {
                    add(&"ALL".into())?
                }
            }
        }
        Ok(())
    }
    fn finish(mut self, plan: &Plan, levels: &[Level], out: &mut impl Write) -> io::Result<()> {
        if let Some((_, rest)) = levels.split_first() {
            if let Some(session) = self.session.take() {
                session.child.finish(plan, rest, out)?;
            }
            for (_, child) in self.groups {
                child.finish(plan, rest, out)?
            }
            Ok(())
        } else {
            if let Some(factory) = &plan.subcommand {
                let stage = match self.stage {
                    Some(s) => *s,
                    None => factory.stage()?,
                };
                return factory.finish(stage, &self.keys, out);
            }
            self.emit(plan, out)
        }
    }
}
#[derive(Default)]
pub struct Aggregate {
    plan: Plan,
    root: Bucket,
    levels: Vec<Level>,
    size: Option<usize>,
    cube: bool,
    bound: bool,
    record_keys: Vec<String>,
    mutable_valuations: bool,
}
impl Aggregate {
    pub fn link_window(&mut self, buffered: bool) {
        self.plan.release_window = !buffered;
    }
    pub fn requires_record(&self) -> bool {
        self.levels
            .iter()
            .any(|l| matches!(l, Level::Keys(_) | Level::Key { .. }))
            || self
                .plan
                .functions
                .iter()
                .any(|f| matches!(f.x, Input::Key(_)))
    }
    pub fn retains_values(&self) -> bool {
        self.plan.originals
            || !self.levels.is_empty()
            || self.plan.functions.iter().any(|f| {
                matches!(
                    f.op,
                    Op::MinRow
                        | Op::MaxRow
                        | Op::Min
                        | Op::Max
                        | Op::First
                        | Op::Last
                        | Op::Array
                        | Op::Unique
                        | Op::Nested
                        | Op::ToKeys
                )
            })
    }
    // Snippets and their children can read the same fd 0 as the aggregate.
    // A multiplex factory can construct such a stage lazily on the first row.
    #[cfg(target_os = "linux")]
    pub fn shares_stdin(&self) -> bool {
        fn scripted(f: &Function) -> bool {
            f.script.is_some()
                || f.callbacks.is_some()
                || matches!(f.x, Input::Snippet(_) | Input::FieldValuation(_))
                || matches!(f.y, Input::Snippet(_) | Input::FieldValuation(_))
                || f.inner.as_deref().is_some_and(|(wrapper, inner)| {
                    matches!(
                        wrapper,
                        Composite::Subset(Input::Snippet(_) | Input::FieldValuation(_))
                            | Composite::Transform(Input::Snippet(_) | Input::FieldValuation(_))
                    ) || match inner {
                        Child::Fixed(child) => scripted(child),
                        Child::Factory(_) | Child::InvalidFactory(_) => true,
                    }
                })
        }
        self.plan.subcommand.is_some()
            || self.plan.functions.iter().any(scripted)
            || self.levels.iter().any(|level| {
                matches!(
                    level,
                    Level::Key {
                        source: Input::Snippet(_) | Input::FieldValuation(_),
                        ..
                    }
                )
            })
    }

    pub fn multiplex(opts: &[String]) -> Option<Self> {
        let mut i = 0;
        let mut clump = vec![];
        let mut line_key = None;
        let mut filename = None;
        let mut destination = None;
        while i < opts.len() {
            let flag = opts[i].as_str();
            if flag == "--" {
                i += 1;
                break;
            }
            if !flag.starts_with('-') {
                break;
            }
            if matches!(
                flag,
                "--output-file-key" | "-o" | "--output-file-eval" | "-O"
            ) {
                let value = opts.get(i + 1)?.clone();
                destination = Some(if matches!(flag, "--output-file-key" | "-o") {
                    crate::pipeline::Destination::Key(value)
                } else {
                    crate::pipeline::Destination::Template(value)
                });
                i += 2;
                continue;
            }
            if matches!(flag, "--fk" | "--filename-key") {
                filename = Some(opts.get(i + 1)?.clone());
                i += 2;
                continue;
            }
            if matches!(flag, "-L" | "--line-key") {
                let field = opts.get(i + 1)?;
                crate::expr::register_nested_key(field);
                line_key = Some(field.clone());
                i += 2;
                continue;
            }
            clump.push(opts[i].clone());
            i += 1;
            if !matches!(flag, "-1" | "--adjacent" | "--cube") {
                clump.push(opts.get(i)?.clone());
                i += 1;
            }
        }
        let mut a = Self::parse(&clump)?;
        a.plan.subcommand = Some(crate::pipeline::Factory::new(
            &opts[i..],
            line_key,
            filename,
            destination,
        )?);
        Some(a)
    }

    pub fn parse(args: &[String]) -> Option<Self> {
        let mut a = Self::default();
        let mut computed = vec![];
        let js = matches!(args,[flag,lang,..] if flag=="--lang" && matches!(lang.as_str(),"js"|"javascript"|"ts"|"typescript"));
        let mut it = args[if js { 2 } else { 0 }..].iter().map(String::as_str);
        while let Some(opt) = it.next() {
            match opt {
                "-k" | "--key" | "--k" => {
                    let spec = crate::groups::key_list(it.next()?);
                    if spec.is_empty()
                        && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                    {
                        continue;
                    }
                    for key in spec.split(',').filter(|k| !k.starts_with('!')) {
                        crate::expr::register_nested_key(key);
                    }
                    a.levels.push(Level::Keys(spec.into()));
                }
                "-K" | "--dlkey" => {
                    let (name, code) = it.next()?.split_once('=')?;
                    if !js
                        && (unquoted_key(code)
                            || (code.contains(r"\/") && !code.contains(['(', '{', '"', '\'']))
                            || (code.trim_start().starts_with('"') && code.contains("{{")))
                    {
                        return None;
                    }
                    computed.push(a.levels.len());
                    a.levels.push(Level::Key {
                        name: name.into(),
                        source: if js {
                            Input::dlkey(code, true)?
                        } else {
                            let code = crate::domain::unescape_snippets(code);
                            if let Some(source) = crate::domain::deferred_plan(&code) {
                                let factory = crate::domain::FieldFactory::new(&source)?;
                                Input::FieldValuation(Box::new(factory.key()?))
                            } else {
                                Input::dlkey(&code, false)?
                            }
                        },
                        capacity: None,
                        cube: false,
                    });
                }
                "-a" | "--a" | "--aggregator" | "-A" | "--dlaggregator" => {
                    let spec = it.next()?;
                    let dl = matches!(opt, "-A" | "--dlaggregator");
                    let f = if dl && !js {
                        Function::domain(spec)?
                    } else {
                        Function::parse(spec, dl, js)?
                    };
                    a.plan.functions.retain(|v| v.name != f.name);
                    a.plan.functions.push(f);
                }
                "--mr-agg" | "--ii-agg" => a.plan.functions.push(Function::fold(
                    it.next()?,
                    it.next()?,
                    it.next()?,
                    it.next()?,
                    opt == "--ii-agg",
                    js,
                )?),
                "-c" | "--clumper" | "-C" | "--dlclumper" => a.levels.push(Level::parse(
                    it.next()?,
                    matches!(opt, "-C" | "--dlclumper"),
                    js,
                )?),
                "--perfect" => a.size = None,
                "--cube" => a.cube = true,
                "--size" | "--sz" | "-n" => a.size = Some(it.next()?.parse().ok()?),
                "--adjacent" | "-1" => a.size = Some(1),
                "-i" | "--incremental" => a.plan.incremental = true,
                "--bucket" => a.plan.originals = false,
                "--nobucket" | "--no-bucket" => a.plan.originals = true,
                _ => return None,
            }
        }
        for index in computed {
            if let Level::Key { capacity, cube, .. } = &mut a.levels[index] {
                *capacity = a.size;
                *cube = a.cube;
            }
        }
        Some(a)
    }
    pub fn push(&mut self, row: &Row, out: &mut impl Write) -> io::Result<()> {
        self.push_tagged(row, None, out)
    }
    pub fn push_tagged(
        &mut self,
        row: &Row,
        source: Option<u64>,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let mut record = std::borrow::Cow::Borrowed(row);
        if !self.bound {
            let retain = !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                && (self.plan.originals
                    || self.plan.subcommand.is_some()
                    || self.plan.functions.iter().any(|f| {
                        matches!(f.x, Input::Record) || matches!(f.op, Op::MinRow | Op::MaxRow)
                    }));
            for level in std::mem::take(&mut self.levels) {
                match level {
                    Level::Keys(spec) => {
                        // Binding a nested group reads its prefixes by
                        // reference even if the field is then dropped.
                        let mut fields = crate::groups::written_out(|| {
                            if retain && spec.contains('/') {
                                crate::groups::select(&spec, record.to_mut())
                            } else {
                                crate::groups::available(&spec, &record)
                            }
                        })?;
                        crate::groups::annotation_keys(&record, &mut fields, source);
                        for name in fields.into_iter().rev() {
                            if name.is_empty()
                                && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default()
                            {
                                eprintln!("Use of uninitialized value $key in hash element");
                            }
                            crate::expr::bind_chain_key(&name, &name);
                            let name = if self.plan.subcommand.is_some() {
                                name
                            } else {
                                crate::expr::chain_alias(&name).unwrap_or(name)
                            };
                            crate::groups::check_index(&name, row)?;
                            self.levels.push(Level::Key {
                                source: Input::Key(name.clone()),
                                name,
                                capacity: self.size,
                                cube: self.cube,
                            });
                        }
                    }
                    Level::Key {
                        name,
                        source: Input::Key(key),
                        capacity,
                        cube,
                    } => {
                        // Both callbacks use the bound accessor to read.
                        // Multiplex adds a literal label to each child
                        // record. Collate writes through the accessor.
                        crate::expr::bind_chain_key(&key, &key);
                        let name = if self.plan.subcommand.is_some() {
                            name
                        } else {
                            crate::expr::chain_alias(&name).unwrap_or(name)
                        };
                        self.levels.push(Level::Key {
                            name,
                            source: Input::Key(key),
                            capacity,
                            cube,
                        });
                    }
                    level => self.levels.push(level),
                }
            }
            // The Perl CLI rejects incompatible key options when it
            // actually constructs a grouping level on the first row.
            if self.cube
                && self.size.is_some()
                && self.levels.iter().any(|v| matches!(v, Level::Key { .. }))
            {
                eprintln!("--cube with --size (or --adjacent) is no longer a thing (and it never made sense)");
                return Err(crate::status_error(255));
            }
            if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                if !self.plan.originals {
                    for level in &self.levels {
                        if let Level::Key { name, .. } = level {
                            let mut path = crate::expr::components(name);
                            let Some(root) = path.next() else { continue };
                            if path.next().is_some()
                                && self.plan.functions.iter().any(|f| {
                                    crate::expr::components(&f.name).next().as_deref()
                                        == Some(root.as_ref())
                                })
                            {
                                self.plan.nested_keys.push(name.clone());
                            }
                        }
                    }
                }
                for f in &self.plan.functions {
                    if !f.name.contains('/') {
                        continue;
                    }
                    let mut parts = crate::expr::components(&f.name);
                    let Some(parent) = parts.next() else { continue };
                    if parts.next().is_some()
                        && (self.plan.originals
                            || self.levels.iter().any(
                                |level| matches!(level, Level::Key { name, .. } if *name == parent),
                            ))
                    {
                        self.plan.replaced.push(parent.into_owned());
                    }
                }
                let probe = std::borrow::Cow::Borrowed(row);
                for f in &mut self.plan.functions {
                    for value in [&mut f.x, &mut f.y] {
                        if let Input::Key(k) = value {
                            let key = crate::groups::canonical_key(k);
                            if let Some(spec) = key.strip_prefix('@') {
                                let name = crate::expr::fuzzy(&probe, spec);
                                crate::expr::bind_chain_key(spec, &name);
                                *k = name;
                            } else {
                                crate::expr::bind_chain_key(key, key);
                                if key.len() != k.len() {
                                    k.pop();
                                }
                            }
                        }
                    }
                }
            }
            // Scalar lookups in the Perl aggregate take references. Only
            // collect them if a retained record can expose that side effect.
            if !retain && !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                for level in &self.levels {
                    if let Level::Key {
                        source: Input::Key(key),
                        ..
                    } = level
                    {
                        if self.plan.functions.iter().any(|f| matches!(&f.x, Input::Key(parent)
                            if key.strip_prefix(parent).is_some_and(|suffix| suffix.starts_with('/')))) {
                            self.record_keys.push(key.clone());
                        }
                    }
                }
            }
            if retain {
                for level in &self.levels {
                    if let Level::Key {
                        source: Input::Key(k),
                        ..
                    } = level
                    {
                        self.record_keys.push(k.clone());
                    }
                }
                for f in &self.plan.functions {
                    for value in [&f.x, &f.y] {
                        if let Input::Key(k) = value {
                            self.record_keys.push(k.clone());
                        }
                    }
                }
            }
            self.mutable_valuations = retain
                && self.plan.functions.iter().any(|f| {
                    f.script.is_some()
                        || matches!(f.x, Input::Snippet(_) | Input::FieldValuation(_))
                });
            self.bound = true;
        }
        // An aggregator reads its field. A record that lacks the field
        // stays as it is, also where firstrec or records prints it.
        for key in &self.record_keys {
            if lookup(&record, key).is_none() {
                let name = key
                    .strip_prefix('@')
                    .map(|k| crate::expr::fuzzy(&record, k));
                let path = name.as_deref().unwrap_or(key);
                crate::expr::read(&record, path)
                    .ok_or_else(|| crate::key_error(format!("Cannot look for {key} in scalar")))?;
            }
        }
        // One record can be selected by several aggregates or visited
        // through multiple cube levels. Retain its identity in a chain.
        let reordered_window = !self.plan.release_window
            && self
                .levels
                .iter()
                .any(|level| matches!(level, Level::Window(_)));
        // The same nested value may be selected both directly and
        // inside a record, or by more than one cube group.
        if crate::value::is_intermediate()
            && (self.plan.originals || self.cube || self.plan.functions.len() > 1)
        {
            Value::share_fields(record.to_mut(), self.plan.originals || self.cube);
        }
        let id = if let Some(source) = source {
            if reordered_window
                || self.plan.incremental
                    && self
                        .plan
                        .functions
                        .iter()
                        .any(|f| matches!(f.op, Op::Array))
            {
                source | (1 << 50)
            } else {
                source
            }
        } else if self.mutable_valuations || crate::value::is_intermediate() {
            Value::new_id(
                self.plan.originals || self.cube || self.plan.incremental || reordered_window,
            )
        } else {
            0
        };
        self.root.push(&self.plan, &self.levels, id, &record, out)
    }
    pub fn finish(self, out: &mut impl Write) -> io::Result<()> {
        self.root.finish(
            &self.plan,
            if self.bound
                || self
                    .levels
                    .iter()
                    .any(|l| matches!(l, Level::Dedup(_) | Level::Session { .. }))
            {
                &self.levels
            } else {
                &[]
            },
            out,
        )?;
        if let Some(factory) = self.plan.subcommand {
            factory.flush()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_record_extrema_follow_reference_order_across_fields() {
        for (expr, expected) in [("min(rec())", 1u64), ("max(rec())", 3)] {
            let plan = Function::parse(expr, true, false).unwrap();
            for key in ["ta", "tb"] {
                let mut cell = Cell::default();
                for n in 1..=3 {
                    let row = Row::from([
                        ("ta".into(), Value::from(n)),
                        ("tb".into(), Value::from(4 - n)),
                    ]);
                    cell.update(&plan, &row, n, 0, [Some(key), None], None)
                        .unwrap();
                }
                let wanted = Row::from([
                    ("ta".into(), Value::from(expected)),
                    ("tb".into(), Value::from(4 - expected)),
                ]);
                // A subsequent transform must still be able to call
                // record methods. At the CLI boundary the class is invisible.
                assert_eq!(cell.value, Value::Record(wanted.clone()));
                let mut actual = Vec::new();
                let mut plain = Vec::new();
                cell.value.write(&mut actual).unwrap();
                Value::Object(wanted).write(&mut plain).unwrap();
                assert_eq!(actual, plain);
            }
        }
    }
}
