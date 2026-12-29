//! Perl setup expressions construct a plan once, before record input.
//! The resulting calls are parsed by the same native operators as literal
//! syntax. No interpreter sees a row unless a deferred snippet needs it.
use crate::{
    snippets::Evaluator,
    value::{Row, Value},
};
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

const CALLS: &str = "count ct sum ord2uni ord2univariate ord2biv ord2bivariate avg average var variance stddev correlation corr correl covariance cov covar linearregression linreg max maximum min minimum first firstrec firstrecord _last lastrec lastrecord recformax recordformax recformaximum recordformaximum recformin recordformin recforminimum recordforminimum array records recs uarray concat concatenate uconcat uconcatenate mode countby cb dcount dct distinctcount distinctct valuestokeys vk percentile perc percentilemap percmap xform subset_agg subset_aggregator val valuation key field rec record unarray unhash _split";

fn render(value: &Value, snippets: &[&str]) -> Option<String> {
    match value {
        Value::Array(call) => {
            let (head, args) = call.split_first()?;
            let op = head.as_str()?;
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

pub fn expression(body: &str) -> Option<Cow<'_, str>> {
    let body = body
        .trim_end()
        .trim_end_matches(';')
        .trim_end()
        .trim_end_matches(',')
        .trim_end();
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<<.*?>>").unwrap());
    static DYNAMIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?x)
          ^\s*(?:my\b|our\b|use\b|if\b|unless\b|sub\b|for(?:each)?\b|return\b|[\$@%])
          | \?\s*\w | \bq[qw]?[({/\[] | ["']\s*\.
          | [\s(,]\s*\$\w | "[\@\$]\w | \)\s+(?:if|unless|for)\b
          | [0-9]\s*(?:[-+*/%]|\*\*)\s*[0-9]
          | ["']\s*x\s*\d | \b(?:int|chr|sprintf|uc|lc|substr|join|length)\s*\(
          | \)\s*(?:\|\||&&|//|or\b|and\b) | [(,]\s*\(\s*[-+0-9] "#,
        )
        .unwrap()
    });
    let mut snippets = vec![];
    let program = CODE.replace_all(body, |m: &regex::Captures| {
        let i = snippets.len();
        snippets.push(m.get(0).unwrap().range());
        format!("['__snippet',{i}]")
    });
    // A single-quoted for_field or fold template may itself contain
    // "$a + $b" or "sum($f)". Those variables are bound later, when the
    // aggregate runs. Only inspect operators outside literal strings.
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*""#).unwrap());
    let syntax = QUOTED.replace_all(&program, |m: &regex::Captures| {
        let text = &m[0];
        if text.starts_with('"') && text.contains(['$', '@']) {
            r#""$var""#
        } else {
            "''"
        }
    });
    // Captured lexical variables are bound by the persistent valuation
    // worker. Keep their setup and that snippet in the same interpreter.
    if program.contains("for_field(")
        || program.contains("val(sub")
        || program.contains("valuation(sub")
        || !DYNAMIC.is_match(&syntax)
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
    let mut code = String::from("package RecsPlan; use re ();\n");
    for op in CALLS.split_whitespace() {
        code.push_str(&format!("sub {op} {{ ['{op}', map {{ ref($_) eq 'Regexp' ? ['__regexp', re::regexp_pattern($_)] : $_ }} @_] }}\n"));
    }
    code.push_str(&program);
    let mut vm = Evaluator::aggregate("", &code, "", false, "code").ok()?;
    let value = vm
        .apply("code", &Row::new(), &Value::Null, &Value::Null)
        .ok()?;
    let snippets = snippets
        .into_iter()
        .map(|range| &body[range])
        .collect::<Vec<_>>();
    render(&value, &snippets).map(Cow::Owned)
}
