//! Only neighbours in this explicit chain can exchange owned rows. A pipe,
//! including one inherited by a shell command, is always a byte boundary.
use super::{Flow, Stage};
use crate::{
    delimited::Parsed,
    expr::{truth, Expr},
    json,
    value::{self, Number, Row, Value},
};
use std::io::{self, Write};

pub struct Transform {
    expr: Expr,
    invert: Option<bool>,
    line: u64,
    seen: bool,
}

pub(super) fn stage(cmd: &[String], first: bool) -> Option<Stage> {
    let (name, args) = cmd.split_first()?;
    match name.as_str() {
        "fromcsv" | "fromsplit" if first => {
            crate::delimited::input(args, name == "fromcsv", name == "fromcsv").map(Stage::Input)
        }
        "grep" | "xform" => {
            // Subset of ordered_snippet. Context windows, fast expressions,
            // interpreter state and other options keep their byte adapters.
            let (code, invert) = match args {
                [code] if !code.starts_with('-') => (code, false),
                [opt, code] if opt == "-e" => (code, false),
                [opt, code] if opt == "-v" && name == "grep" && !code.starts_with('-') => {
                    (code, true)
                }
                _ => return None,
            };
            Some(Stage::Transform(Box::new(Transform {
                expr: Expr::ordered(code)?,
                invert: (name == "grep").then_some(invert),
                line: 0,
                seen: false,
            })))
        }
        _ => None,
    }
}

impl Transform {
    fn apply(&mut self, row: &mut Row) -> Option<bool> {
        self.line += 1;
        let result = self.expr.run_at(row, self.line)?;
        let keep = self.invert.is_none_or(|invert| truth(&result) != invert);
        self.seen |= keep;
        Some(keep)
    }

    pub(super) fn status(&self) -> i32 {
        i32::from(self.invert.is_some() && !self.seen)
    }
}

// The private JSON reader can coerce whole decimals, signed zero, huge
// integers and lexical literals. Keep that reader for uncertain cases,
// including deeply nested values which may hit its depth limit.
fn stable(value: &Value, depth: u8) -> bool {
    match value {
        Value::Array(a) => depth > 0 && a.iter().all(|v| stable(v, depth - 1)),
        Value::Object(o) => depth > 0 && o.values().all(|v| stable(v, depth - 1)),
        Value::Number(Number::Int(i)) => {
            Number::integer(*i).is_some() && !(*value::JSON_XS && *i == i64::MIN as i128)
        }
        Value::Number(Number::Float(x)) => x.is_finite() && x.fract() != 0.,
        Value::Number(Number::NegativeZero) | Value::Literal(_) => false,
        Value::String(_) | Value::Bool(_) | Value::Comparison(_) | Value::Null => true,
        _ => false,
    }
}

fn accepts(stage: &Stage) -> bool {
    matches!(stage, Stage::Transform(_)) || matches!(stage, Stage::Bulk(b) if b.accepts_row())
}

pub(super) fn trace(stages: &[Stage]) {
    for (index, stage) in stages.iter().enumerate() {
        let mode = match stages.get(index + 1) {
            Some(next)
                if matches!(stage, Stage::Input(_) | Stage::Transform(_)) && accepts(next) =>
            {
                "row-or-json"
            }
            None => "stdout",
            Some(Stage::Program(..)) => "stdio",
            _ => "bytes",
        };
        eprintln!("recs-handoff={mode} stage={}", index + 1);
    }
}

pub(super) fn feed(
    head: &mut Stage,
    tail: &mut [Stage],
    line: &[u8],
    out: &mut impl Write,
    typed: bool,
) -> io::Result<Flow> {
    let failed = || crate::status_error(json::invalid(line, false));
    let mut row = match head {
        Stage::Input(read) => match read(Some(line)).ok_or_else(failed)? {
            Parsed::Row(row) => row,
            Parsed::Skip => return Ok(Flow::Next),
            Parsed::Exit(code) => return Err(crate::status_error(code)),
        },
        Stage::Transform(op) => {
            let mut row =
                json::internal_input(typed, || json::decode(line, false)).ok_or_else(failed)?;
            if !op.apply(&mut row).ok_or_else(failed)? {
                return Ok(Flow::Next);
            }
            row
        }
        _ => unreachable!(),
    };
    let mut rest = tail;
    while let Some(next) = rest.first() {
        if !accepts(next) || !row.values().all(|v| stable(v, 64)) {
            let internal = !matches!(next, Stage::Program(..));
            let mut buf = Vec::new();
            value::intermediate(internal, || value::write_row(&mut buf, &row))?;
            super::feed(rest, &buf, out, true)?;
            return Ok(Flow::Next);
        }
        let (next, after) = rest.split_first_mut().unwrap();
        match next {
            Stage::Transform(op) => {
                // A forwarded row was already validated. Preserve an operand
                // diagnostic, or the normal invalid-field error for an object.
                if !op
                    .apply(&mut row)
                    .ok_or_else(|| crate::status_error(json::invalid(b"{}", false)))?
                {
                    return Ok(Flow::Next);
                }
            }
            Stage::Bulk(b) => {
                let mut buf = Vec::new();
                let internal = !matches!(after.first(), None | Some(Stage::Program(..)));
                let flow = json::internal_input(true, || {
                    value::intermediate(internal, || b.push_tagged(&row, None, &mut buf))
                });
                if after.is_empty() {
                    out.write_all(&buf)?;
                } else {
                    for next in buf.split_inclusive(|b| *b == 10) {
                        super::feed(after, next.strip_suffix(b"\n").unwrap_or(next), out, true)?;
                    }
                }
                flow?;
                return Ok(Flow::Next);
            }
            _ => unreachable!(),
        }
        rest = after;
    }
    // Keep one write per complete line, including for broken-pipe handling.
    let mut buf = Vec::new();
    value::write_row(&mut buf, &row)?;
    buf.push(10);
    out.write_all(&buf)?;
    Ok(Flow::Next)
}
