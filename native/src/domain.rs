//! Perl setup expressions construct a plan once, before record input.
//! The resulting calls are parsed by the same native operators as literal
//! syntax. No interpreter sees a row unless a deferred snippet needs it.
use crate::{
    snippets::Evaluator,
    value::{Row, Value},
};
use regex::Regex;
use std::{borrow::Cow, cell::RefCell, io, rc::Rc, sync::LazyLock};

const CALLS: &str = "count ct sum ord2uni ord2univariate ord2biv ord2bivariate avg average var variance stddev correlation corr correl covariance cov covar linearregression linreg max maximum min minimum first firstrec firstrecord _last lastrec lastrecord recformax recordformax recformaximum recordformaximum recformin recordformin recforminimum recordforminimum array records recs uarray concat concatenate uconcat uconcatenate mode countby cb dcount dct distinctcount distinctct valuestokeys vk percentile perc percentilemap percmap xform subset_agg subset_aggregator val valuation snip key field rec record unarray unhash _split window for_field mr_agg mr_aggregator map_reduce_agg map_reduce_aggregator ii_agg ii_aggregator inject_into_agg inject_into_aggregator";

static STRING_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*""#).unwrap());

fn render(value: &Value, snippets: &[&str]) -> Option<String> {
    match value {
        Value::Array(call) => {
            let (head, args) = call.split_first()?;
            // Arrays of literal percentile thresholds are ordinary data.
            // The worker tags calls so a list cannot be mistaken for one.
            if !matches!(
                head.as_str(),
                Some("__call" | "__regexp" | "__snippet" | "__closure")
            ) {
                let items = call
                    .iter()
                    .map(|v| render(v, snippets))
                    .collect::<Option<Vec<_>>>()?;
                return Some(format!("[{}]", items.join(",")));
            }
            let op = head.as_str()?;
            if op == "__closure" && args.len() == 1 {
                // No CLI argument can contain NUL. Ordinary values are
                // JSON-quoted, so even a NUL in a field name is escaped.
                let id = args[0].text().parse::<u64>().ok()?;
                return Some(format!("'\0{id}'"));
            }
            if op == "__regexp" && args.len() == 2 {
                let pattern = args[0].as_str()?;
                let flags = args[1].as_str()?;
                if pattern.contains('\'') {
                    return None;
                }
                return Some(format!("'qr{{{pattern}}}{flags}'"));
            }
            if op == "__snippet" && args.len() == 1 {
                return Some(
                    snippets
                        .get(args[0].text().parse::<usize>().ok()?)?
                        .to_string(),
                );
            }
            let (op, args) = args.split_first()?;
            let op = op.as_str()?;
            // A computed snip() has already evaluated its Perl string
            // argument. Do not interpolate that string a second time.
            if let ("snip", [Value::String(code)]) = (op, args) {
                return Some(format!("<<{code}>>"));
            }
            if !CALLS.split_whitespace().any(|name| name == op) {
                return None;
            }
            let args = args
                .iter()
                .map(|arg| render(arg, snippets))
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{op}({})", args.join(",")))
        }
        Value::Null => Some("undef".into()),
        Value::Object(_) => None,
        _ => Some(value.to_string()),
    }
}

// Recognize the directly supported literal grammar. Everything else is
// a Perl expression, including operators between two complete calls.
// Quoted strings have already been reduced to '' and deferred snippets
// to ['__snippet', index]. The delimiter parser ignores commas in both.
fn literal(text: &str, depth: usize) -> bool {
    let text = text.trim();
    if depth >= 64 {
        return false;
    }
    if text == "''"
        || text.is_empty()
        || text.parse::<f64>().is_ok()
        || text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return true;
    }
    if let Some(items) = text.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return crate::collate::arguments(items)
            .iter()
            .all(|x| literal(x, depth + 1));
    }
    if text.starts_with("qr") && text.as_bytes().get(2).is_some_and(u8::is_ascii_punctuation) {
        return true;
    }
    let Some((op, args)) = crate::collate::call(text, true) else {
        return false;
    };
    if !(CALLS
        .split_whitespace()
        .any(|name| name == op || op.strip_prefix('_') == Some(name))
        || matches!(
            op,
            "type_agg"
                | "type_scalar"
                | "type_valuation"
                | "snip"
                | "scalar"
                | "last"
                | "split"
                | "mr_agg"
                | "mr_aggregator"
                | "map_reduce_agg"
                | "map_reduce_aggregator"
                | "ii_agg"
                | "ii_aggregator"
                | "inject_into_agg"
                | "inject_into_aggregator"
        ))
    {
        return false;
    }
    args.iter().all(|arg| literal(arg, depth + 1))
}

// Inline code first passes through a single-quoted Perl string in
// the domain-language compiler. Decode that layer exactly once, at
// the command boundary, before recursively parsing nested aggregates.
pub(crate) fn unescape_snippets(source: &str) -> Cow<'_, str> {
    // The real Perl program ends at these statement markers. Trim
    // before wrapping the expression in a subroutine, or the marker
    // would also discard the wrapper's closing brace.
    let mut source = source;
    if source.contains("__END__") || source.contains("__DATA__") {
        for stmt in crate::collate::split_terms(source, ';') {
            if matches!(stmt.split_whitespace().next(), Some("__END__" | "__DATA__")) {
                source = &source[..stmt.as_ptr() as usize - source.as_ptr() as usize];
                break;
            }
        }
    }
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)<<.*?>>|\bsnip\(\s*'(?:\\.|[^'\\])*'\s*\)").unwrap());
    if !source.contains(r"\\") && !source.contains(r"\'") {
        return Cow::Borrowed(source);
    }
    QUOTED.replace_all(source, |m: &regex::Captures| {
        let mut chars = m[0].chars().peekable();
        let mut code = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\\' && matches!(chars.peek(), Some('\\' | '\'')) {
                code.push(chars.next().unwrap());
            } else {
                code.push(ch);
            }
        }
        code
    })
}

pub fn expression(body: &str) -> Option<Cow<'_, str>> {
    let body = body
        .trim_end()
        .trim_end_matches(';')
        .trim_end()
        .trim_end_matches(',')
        .trim_end();
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<<.*?>>").unwrap());
    let mut snippets = vec![];
    let program = CODE.replace_all(body, |m: &regex::Captures| {
        let i = snippets.len();
        snippets.push(m.get(0).unwrap().range());
        format!("['__snippet',{i}]")
    });
    // Perl transforms <<...>> before evaluating the surrounding source.
    // A lone left shift starts an unterminated inline snippet. A closing
    // delimiter inside a snippet ends it even if it resembles a shift.
    if program.contains("<<") || (!snippets.is_empty() && program.contains(">>")) {
        return None;
    }
    for range in &snippets {
        // The Perl transformer interpolates the body into a single-quoted
        // constructor argument. Raw single quotes break that argument.
        let mut escaped = false;
        for c in body[range.clone()].chars() {
            if c == '\'' && !escaped {
                return None;
            }
            escaped = c == '\\' && !escaped;
        }
    }
    // A single-quoted for_field or fold template may itself contain
    // "$a + $b" or "sum($f)". Those variables are bound later, when the
    // aggregate runs. Only inspect operators outside literal strings.
    let syntax = STRING_LITERAL.replace_all(&program, |m: &regex::Captures| {
        let text = &m[0];
        if text.starts_with('"') && text.contains("{{") {
            // Perl interpolates key specs in double quotes during setup,
            // before a record exists. Single quotes defer evaluation.
            "{{"
        } else if text.starts_with('"') && text.contains(['$', '@']) {
            r#""$var""#
        } else {
            "''"
        }
    });
    // Outside a string or an inline snippet there is no record to
    // dereference during setup. Let the normal command parser reject it.
    if syntax.contains("{{") && crate::collate::setup_key(&program, true) {
        return None;
    }
    // Captured lexical variables are bound by the persistent valuation
    // worker. Keep their setup and that snippet in the same interpreter.
    static DEFERRED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:for_field\s*\(|\w+\s*\(\s*sub\s*\{|(?:mr|map_reduce|ii|inject_into)_agg(?:regator)?\s*\()",
        )
        .unwrap()
    });
    if DEFERRED.is_match(&syntax)
        || (syntax.contains("q(") && syntax.starts_with("xform(") && !syntax.contains("snip("))
        || literal(&syntax, 0)
        || syntax.starts_with("type_")
        || syntax.starts_with("split(")
        || syntax.starts_with("last(")
        || snippets.iter().any(|range| {
            body[range.clone()]
                .trim_start_matches("<<")
                .split_once('|')
                .is_some_and(|(names, _)| {
                    !names.is_empty()
                        && names
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ',')
                })
        })
    {
        return Some(Cow::Borrowed(body));
    }
    let mut vm = plan_worker(&program)?;
    let value = vm
        .apply("code", &Row::new(), &Value::Null, &Value::Null)
        .ok()?;
    let snippets = snippets
        .into_iter()
        .map(|range| &body[range])
        .collect::<Vec<_>>();
    render(&value, &snippets).map(Cow::Owned)
}

fn plan_source(program: &str) -> String {
    let mut code = String::from("package RecsPlan; use re (); sub type_scalar { $_[0] }\n");
    for op in CALLS.split_whitespace() {
        code.push_str(&format!("sub {op} {{ ['__call','{op}', map {{ ref($_) eq 'Regexp' ? ['__regexp', re::regexp_pattern($_)] : $_ }} @_] }}\n"));
        // Executor imports every registry token with an underscore
        // alias, including names that are not Perl keywords.
        if !op.starts_with('_') {
            code.push_str(&format!("sub _{op} {{ goto &{op} }}\n"));
        }
    }
    code.push_str(program);
    code
}

fn plan_worker(program: &str) -> Option<Evaluator> {
    Evaluator::aggregate("", &plan_source(program), "", false, "code").ok()
}

// A window argument is a scalar setup expression. Avoid starting an
// interpreter for the common literal case, including quoted integers.
pub(crate) fn window(body: &str) -> Option<usize> {
    let body = body.trim().trim_end_matches(';').trim_end();
    if let Some(("window", [arg])) = crate::collate::call(body, true)
        .as_ref()
        .map(|(op, args)| (*op, args.as_slice()))
    {
        if let Ok(n) = arg.trim_matches(['\'', '"']).parse() {
            return Some(n);
        }
    }
    // The key family is only registered for comma-style clumpers.
    // Reject literal calls without starting a setup interpreter.
    if let Some(("key" | "keylru" | "keyperfect", args)) = crate::collate::call(body, true) {
        if args
            .iter()
            .all(|arg| literal(&STRING_LITERAL.replace_all(arg, "''"), 0))
        {
            return None;
        }
    }
    let mut vm = plan_worker(body)?;
    let value = vm
        .apply("code", &Row::new(), &Value::Null, &Value::Null)
        .ok()?;
    let Value::Array(plan) = value else {
        return None;
    };
    let [_, op, n] = plan.as_slice() else {
        return None;
    };
    if op.as_str()? != "window" {
        return None;
    }
    n.num().integral()?.try_into().ok()
}

// When Perl computes the surrounding aggregate, its snippets must stay
// attached to the setup environment. Return references to the callbacks
// in the plan instead of rendering their source with unresolved variables.
pub(crate) fn deferred_plan(body: &str) -> Option<String> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<<(.+?)>>").unwrap());
    if !body.contains("<<") {
        return None;
    }
    // A literal factory already defers its template until the field is
    // known. Computed control flow and parameter expressions, on the
    // other hand, must be evaluated by Perl as a single setup program.
    let outside = CODE.replace_all(body, "0");
    if outside.contains("<<") {
        // Let the expression parser reject unterminated snippets,
        // including a left shift anywhere in the setup program.
        return None;
    }
    let result = crate::collate::split_terms(&outside, ';').pop()?.trim();
    // A plain registry call can be planned directly. Perl must select
    // the actual aggregate for every other expression, regardless of
    // which operator, block or combination of expressions it uses.
    let shape = STRING_LITERAL.replace_all(&outside, "''");
    let computed = (!outside.contains(';') && !literal(&shape, 0))
        || outside.contains(" #")
        || outside.contains('?')
        || outside.contains("->(")
        || outside.contains("sub ")
        || outside.contains("sub{")
        || outside.contains("q(")
        || outside.contains("q{")
        || body.starts_with("BEGIN")
        || body.starts_with('#')
        || body.starts_with("no ")
        || (!outside.contains(';')
            && body.contains('$')
            && !body.contains("for_field")
            && crate::collate::call(&outside, true).is_some_and(|(_, args)| args == ["0"]));
    if !computed && (!outside.contains(';') || result.starts_with("for_field")) {
        return None;
    }
    if !computed
        && (result.starts_with("mr_")
            || result.starts_with("ii_")
            || result.starts_with("map_reduce_")
            || result.starts_with("inject_into_"))
        && crate::collate::call(result, true)
            .is_some_and(|(_, args)| args.iter().any(|arg| *arg != "0"))
    {
        return None;
    }
    let mut invalid = false;
    let plan = CODE.replace_all(body, |m: &regex::Captures| {
        let snippet = &m[1];
        let (names, code) = crate::collate::split_capture(snippet).unwrap_or(("", snippet));
        invalid |= code.contains("<<") || code.contains('\'');
        // Compile outside the setup's lexical scope, like Executor. Save
        // references while the block is active. An unlisted lexical must
        // not leak into the callback merely because a plan is computed.
        let mut refs = String::new();
        let mut bindings = String::new();
        for name in names.split(',').filter(|name| !name.is_empty()) {
            refs.push_str(&format!(r"[\${name},\@{name},\%{name}],"));
            bindings.push_str(&format!("local *{name}; *{name}=$_ for @{{shift()}};"));
        }
        let code = code.replace('\\', r"\\");
        format!(
            "val(main::domain_valuation([{refs}], '{bindings}', '{code}', '{CALLS} type_scalar'))"
        )
    });
    (!invalid).then(|| plan.into_owned())
}

// A for_field factory gets the names as values, never as interpolated
// source. Its result is a plan. Only the plan runs on subsequent rows.
pub(crate) struct FieldFactory(Rc<RefCell<Evaluator>>, Option<FieldClosure>);
impl FieldFactory {
    pub(crate) fn new(body: &str) -> Option<Self> {
        // Only save closures actually returned in the plan. Lexical
        // captures stay in Perl and each group owns its own callbacks.
        let program = format!(
            r#"
my ($f, $f1, $f2) = @_[6,6,7];
my $plan = ref($f) eq 'ARRAY'
    ? $RecsPlan::closures{{$f->[0]}}->(undef, $f->[1], $f2, 1)
    : (sub {{ {body}
}})->();
my @pending = ($plan);
while (@pending) {{
    my $node = pop @pending;
    next unless ref($node) eq 'ARRAY';
    if ($node->[0] eq '__call' && ($node->[1] eq 'val' || $node->[1] eq 'valuation')
        && ref($node->[2]) eq 'CODE') {{
        $RecsPlan::closures{{++$RecsPlan::next}} = $node->[2];
        @$node = ('__closure', $RecsPlan::next);
    }} else {{
        push @pending, grep {{ ref($_) eq 'ARRAY' }} @$node;
    }}
}}
$plan"#
        );
        let vm = Evaluator::aggregate(
            &plan_source(&program),
            r"my $call=$RecsPlan::closures{$_[6]}; local ($a,$b);
              ref($_[7]) eq 'HASH' ? $call->($_[7]->{value}) : $call->($r, @{$_[7] // []})",
            "delete $RecsPlan::closures{$_[6]}; 1",
            false,
            "code",
        )
        .ok()?;
        Some(Self(Rc::new(RefCell::new(vm)), None))
    }
    pub(crate) fn initialize(&self, setup: &str) -> Option<()> {
        self.0
            .borrow_mut()
            .initialize(&format!("package RecsPlan; {setup}"))
            .ok()
    }
    pub(crate) fn nested(&self, id: &str) -> Option<Self> {
        Some(Self(Rc::clone(&self.0), Some(self.closure(id)?)))
    }
    pub(crate) fn key(&self) -> Option<FieldClosure> {
        let result = self
            .0
            .borrow_mut()
            .apply("pre", &Row::new(), &Value::Null, &Value::Null)
            .ok()?;
        let Value::Array(plan) = result else {
            return None;
        };
        // snip(<<...>>) also accepts an already constructed valuation.
        let plan = match plan.as_slice() {
            [tag, op, Value::Array(inner)]
                if tag.as_str() == Some("__call") && op.as_str() == Some("snip") =>
            {
                inner
            }
            _ => &plan,
        };
        let [name, id] = plan.as_slice() else {
            return None;
        };
        (name.as_str() == Some("__closure")).then(|| FieldClosure(Rc::clone(&self.0), id.clone()))
    }
    pub(crate) fn instantiate(&self, first: &str, second: Option<&str>) -> Option<String> {
        let input = match &self.1 {
            None => first.into(),
            Some(callback) => Value::Array(vec![callback.1.clone(), first.into()]),
        };
        let result = self
            .0
            .borrow_mut()
            .apply("pre", &Row::new(), &input, &Value::from(second))
            .ok()?;
        // A valuation supplies an input to an operator. On its own it
        // cannot aggregate or expand rows. Keep its handle out of output.
        if matches!(&result, Value::Array(parts) if parts.first().and_then(Value::as_str) == Some("__closure"))
        {
            return None;
        }
        render(&result, &[])
    }
    pub(crate) fn closure(&self, key: &str) -> Option<FieldClosure> {
        let id = key.strip_prefix('\0')?.parse::<u64>().ok()?;
        Some(FieldClosure(Rc::clone(&self.0), id.into()))
    }
}

pub(crate) struct FieldClosure(Rc<RefCell<Evaluator>>, Value);
impl FieldClosure {
    // A transform receives the child aggregate as $r. Keep a null,
    // scalar or array distinct from an input record and fold operands.
    pub(crate) fn transform(&self, value: Value) -> io::Result<Value> {
        let argument = Row::from([("value".into(), value)]).into();
        self.0
            .borrow_mut()
            .apply("code", &Row::new(), &self.1, &argument)
    }
    pub(crate) fn fold(&self, row: &Row, operands: Vec<Value>) -> io::Result<Value> {
        self.0
            .borrow_mut()
            .apply("code", row, &self.1, &Value::Array(operands))
    }
    pub(crate) fn evaluate(&self, row: &Row) -> io::Result<(Value, Option<Row>)> {
        self.0
            .borrow_mut()
            .apply_with_record("code", row, &self.1, &Value::Null)
    }
    pub(crate) fn get(&self, row: &Row) -> io::Result<Value> {
        self.0
            .borrow_mut()
            .apply("code", row, &self.1, &Value::Null)
    }
}
impl Drop for FieldClosure {
    fn drop(&mut self) {
        // Streaming and LRU groups must release captured lexical state.
        let _ = self
            .0
            .borrow_mut()
            .apply("post", &Row::new(), &self.1, &Value::Null);
    }
}

pub(crate) fn has_valuation(body: &str) -> bool {
    static VAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bval(?:uation)?\s*\(").unwrap());
    !body.contains("<<")
        && !body.contains("for_field")
        && body.contains("sub")
        && VAL.is_match(body)
}

// A reference as the complete domain expression is a constant. Perl
// serializes any aggregator objects nested in that data as null.
pub(crate) fn container(body: &str) -> Option<Value> {
    let mut program = String::from("package RecsConstant;\n");
    for name in CALLS.split_whitespace() {
        program.push_str(&format!("sub {name} {{ bless {{}}, 'RecsConstant' }}\n"));
    }
    program.push_str(&format!("scalar({body})"));
    let mut vm = Evaluator::aggregate("", &program, "", false, "pre").ok()?;
    vm.apply("code", &Row::new(), &Value::Null, &Value::Null)
        .ok()
}

pub(crate) fn interpolate(template: &str) -> Option<String> {
    let mut vm = Evaluator::aggregate("", template, "", false, "code").ok()?;
    vm.apply("code", &Row::new(), &Value::Null, &Value::Null)
        .ok()?
        .as_str()
        .map(str::to_owned)
}
