//! Terminal and SVG rendering for the TypeScript chart command.
use crate::extensions::{get, js, records};
use serde_json::Value;
use std::io::{self, Write};

const ANSI: [u8; 6] = [36, 32, 33, 35, 31, 34];
const SVG: [&str; 6] = [
    "#0ea5e9", "#22c55e", "#eab308", "#a855f7", "#ef4444", "#3b82f6",
];
fn num(n: f64) -> String {
    if n.fract() == 0. {
        return js(n);
    }
    let p = if n.abs() >= 100. {
        0
    } else if n.abs() >= 10. {
        1
    } else {
        2
    };
    let mut s = format!("{n:.p$}");
    // JS toFixed rounds exact halfway values away from zero.
    let f = 10_f64.powi(p as i32);
    if (n.abs() * f).fract() == 0.5 && (n.abs() * 2_f64.powi(p as i32 + 1)).fract() == 0. {
        s = format!("{:.p$}", (n * f).round() / f);
    }
    s
}
fn bounds(data: impl Iterator<Item = f64>) -> (f64, f64, f64) {
    let (lo, hi) = data.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), x| {
        (min.min(x), max.max(x))
    });
    (lo, hi, if hi == lo { 1. } else { hi - lo })
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn pad(s: &str, width: usize) -> String {
    format!("{}{s}", " ".repeat(width.saturating_sub(len(s))))
}
struct Canvas {
    w: usize,
    h: usize,
    dots: Vec<u8>,
}
impl Canvas {
    fn set(&mut self, x: i32, y: i32) {
        if x < 0 || y < 0 || x as usize >= self.w * 2 || y as usize >= self.h * 4 {
            return;
        }
        let x = x as usize;
        let y = self.h * 4 - 1 - y as usize;
        self.dots[(y / 4) * self.w + x / 2] |= [[1, 8], [2, 16], [4, 32], [64, 128]][y % 4][x % 2];
    }
    fn line(&mut self, (mut x, mut y): (i32, i32), (end_x, end_y): (i32, i32)) {
        let dx = (end_x - x).abs();
        let dy = (end_y - y).abs();
        let mut err = dx - dy;
        while x != end_x || y != end_y {
            self.set(x, y);
            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                x += (end_x - x).signum();
            }
            if e2 < dx {
                err += dx;
                y += (end_y - y).signum();
            }
        }
    }
}
struct Chart<'a> {
    kind: &'a str,
    title: &'a str,
    label: &'a str,
    output: &'a str,
    w: usize,
    h: usize,
    color: bool,
    dump: bool,
    fields: Vec<String>,
    labels: Vec<String>,
    data: Vec<Vec<f64>>,
}
impl Chart<'_> {
    fn paint(&self, code: u8, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    }
    fn title(&self, out: &mut dyn Write) -> io::Result<()> {
        let text = format!(
            "{}{}",
            " ".repeat(self.w.saturating_sub(len(self.title)) / 2),
            self.title
        );
        writeln!(out, "{}", self.paint(1, &text))
    }
    fn legend(&self, skip: usize, symbol: &str, out: &mut dyn Write) -> io::Result<()> {
        for (s, name) in self.fields[skip..].iter().enumerate() {
            write!(out, "  {} {name}", self.paint(ANSI[s % 6], symbol))?;
        }
        writeln!(out)
    }
    fn spark(&self, out: &mut dyn Write) -> io::Result<()> {
        if !self.title.is_empty() {
            writeln!(out, "{}", self.paint(1, self.title))?;
        }
        for (i, vals) in self.data.iter().enumerate() {
            let (min, max, span) = bounds(vals.iter().copied());
            let spark = vals
                .iter()
                .map(|v| {
                    [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                        [(((v - min) / span * 8.).round() as usize).min(8)]
                })
                .collect::<String>();
            writeln!(
                out,
                "{} {}{}{}",
                self.fields[i],
                self.paint(2, &format!("{} ", num(min))),
                self.paint(ANSI[i % 6], &spark),
                self.paint(2, &format!(" {}", num(max)))
            )?;
        }
        Ok(())
    }
    fn bar(&self, out: &mut dyn Write) -> io::Result<()> {
        let max = self.data.iter().flatten().copied().fold(0., f64::max);
        let lw = self.labels.iter().map(|s| len(s)).max().unwrap();
        let vw = self
            .data
            .iter()
            .flatten()
            .map(|&n| num(n).len())
            .max()
            .unwrap();
        let area = self.w.saturating_sub(lw + vw + 3);
        if area < 3 {
            return writeln!(out, "Chart width too small for data");
        }
        if !self.title.is_empty() {
            self.title(out)?;
            writeln!(out)?;
        }
        if self.fields.len() > 1 {
            self.legend(0, "█", out)?;
            writeln!(out)?;
        }
        for (i, label) in self.labels.iter().enumerate() {
            for (s, values) in self.data.iter().enumerate() {
                let val = values[i];
                let label = if s == 0 {
                    self.paint(2, &pad(label, lw))
                } else {
                    " ".repeat(lw)
                };
                let n = if max > 0. {
                    val.max(0.) / max * area as f64
                } else {
                    0.
                };
                let mut bar = "█".repeat(n as usize);
                let frac = (n.fract() * 8.).round() as usize;
                if (1..8).contains(&frac) {
                    bar.push([' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'][frac]);
                }
                writeln!(
                    out,
                    "{label}  {} {}",
                    self.paint(ANSI[s % 6], &bar),
                    self.paint(2, &pad(&num(val), vw))
                )?;
            }
        }
        Ok(())
    }
    fn plot(&self, out: &mut dyn Write) -> io::Result<()> {
        let scatter = self.kind == "scatter";
        let skip = usize::from(scatter);
        let lines = &self.data[skip..];
        if lines.is_empty() {
            return writeln!(out, "Scatter chart requires at least 2 fields (x, y)");
        }
        let (lo, hi, dy) = bounds(lines.iter().flatten().copied());
        let (xmin, _, dx) = bounds(self.data[0].iter().copied());
        let axis = num(lo).len().max(num(hi).len()) + 1;
        let w = self.w.saturating_sub(axis + 1);
        let h = self
            .h
            .saturating_sub(if self.title.is_empty() { 1 } else { 3 });
        if w < 5 || h < 3 {
            return writeln!(out, "Chart dimensions too small");
        }
        if !self.title.is_empty() {
            self.title(out)?;
            if lines.len() > 1 {
                self.legend(skip, if scatter { "⣿" } else { "━━" }, out)?;
            }
        }
        let mut canvas = Canvas {
            w,
            h,
            dots: vec![0; w * h],
        };
        for vals in lines {
            let mut last = None;
            for (i, v) in vals.iter().enumerate() {
                let x = if scatter {
                    (self.data[0][i] - xmin) / dx
                } else if vals.len() == 1 {
                    0.5
                } else {
                    i as f64 / (vals.len() - 1) as f64
                };
                let p = (
                    (x * (2 * w - 1) as f64).round() as i32,
                    ((v - lo) / dy * (4 * h - 1) as f64).round() as i32,
                );
                if !scatter {
                    if let Some(q) = last {
                        canvas.line(q, p);
                    }
                }
                canvas.set(p.0, p.1);
                last = Some(p);
            }
        }
        for (i, row) in canvas.dots.chunks(w).enumerate() {
            let label = if i == 0 {
                num(hi)
            } else if i == h - 1 {
                num(lo)
            } else if i == h / 2 {
                num((hi + lo) / 2.)
            } else {
                String::new()
            };
            let marker = if label.is_empty() { "│" } else { "┤" };
            let dots = row
                .iter()
                .map(|&v| char::from_u32(0x2800 + v as u32).unwrap())
                .collect::<String>();
            writeln!(
                out,
                "{}{}",
                self.paint(2, &format!("{}{marker}", pad(&label, axis))),
                if lines.len() == 1 {
                    self.paint(ANSI[0], &dots)
                } else {
                    dots
                }
            )?;
        }
        writeln!(
            out,
            "{}",
            self.paint(2, &format!("{}└{}", " ".repeat(axis), "─".repeat(w)))
        )
    }
    fn svg(&self) -> io::Result<()> {
        let mut w = io::BufWriter::new(std::fs::File::create(self.output)?);
        w.write_all(
            br##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400" viewBox="0 0 800 400">
<rect width="800" height="400" fill="#1e1e2e" rx="8"/>
<style>text{fill:#cdd6f4;font-family:system-ui,sans-serif}</style>
"##,
        )?;
        if !self.title.is_empty() {
            writeln!(
                w,
                r#"<text x="400" y="30" text-anchor="middle" font-size="16" font-weight="bold">{}</text>"#,
                esc(self.title)
            )?;
        }
        w.write_all(
            br##"<line x1="60" y1="60" x2="60" y2="340" stroke="#585b70" stroke-width="1"/>
<line x1="60" y1="340" x2="740" y2="340" stroke="#585b70" stroke-width="1"/>
"##,
        )?;
        let n = self.labels.len();
        let (lo, hi, range) = bounds(self.data.iter().flatten().copied());
        if self.kind == "bar" {
            let group = 280. / n as f64;
            let bar = group / (self.fields.len() as f64 + 0.5);
            for (i, label) in self.labels.iter().enumerate() {
                let y = 60. + i as f64 * group;
                writeln!(
                    w,
                    r#"<text x="52" y="{}" text-anchor="end" font-size="11">{}</text>"#,
                    js(y + group / 2. + 4.),
                    esc(label)
                )?;
                for (s, vals) in self.data.iter().enumerate() {
                    let width = if hi > 0. {
                        vals[i].max(0.) / hi * 680.
                    } else {
                        0.
                    };
                    writeln!(
                        w,
                        r#"<rect x="61" y="{}" width="{}" height="{}" fill="{}" rx="3"/>"#,
                        js(y + s as f64 * bar + bar * 0.25),
                        js(width),
                        js(bar * 0.8),
                        SVG[s % 6]
                    )?;
                }
            }
        } else if self.kind == "scatter" && self.fields.len() >= 2 {
            let (xmin, _, dx) = bounds(self.data[0].iter().copied());
            let (ymin, _, dy) = bounds(self.data[1..].iter().flatten().copied());
            for (s, vals) in self.data[1..].iter().enumerate() {
                for (&x, &y) in self.data[0].iter().zip(vals) {
                    writeln!(
                        w,
                        r#"<circle cx="{}" cy="{}" r="4" fill="{}" opacity="0.8"/>"#,
                        js(60. + (x - xmin) / dx * 680.),
                        js(340. - (y - ymin) / dy * 280.),
                        SVG[s % 6]
                    )?;
                }
            }
        } else {
            for (s, vals) in self.data.iter().enumerate() {
                let color = SVG[s % 6];
                let xy = |i: usize| {
                    (
                        js(if n == 1 {
                            400.
                        } else {
                            60. + i as f64 / (n - 1) as f64 * 680.
                        }),
                        js(340. - (vals[i] - lo) / range * 280.),
                    )
                };
                write!(w, "<polyline points=\"")?;
                for i in 0..n {
                    let (x, y) = xy(i);
                    write!(w, "{}{x},{y}", if i > 0 { " " } else { "" })?;
                }
                writeln!(
                    w,
                    r#"" fill="none" stroke="{color}" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>"#
                )?;
                for i in 0..n {
                    let (x, y) = xy(i);
                    writeln!(w, r#"<circle cx="{x}" cy="{y}" r="3.5" fill="{color}"/>"#)?;
                }
            }
            for (y, v) in [(64, hi), (344, lo)] {
                writeln!(
                    w,
                    r#"<text x="52" y="{y}" text-anchor="end" font-size="11">{}</text>"#,
                    num(v)
                )?;
            }
        }
        if self.fields.len() > 1 || self.kind != "bar" {
            for (s, field) in self
                .fields
                .iter()
                .skip(usize::from(self.kind == "scatter"))
                .enumerate()
            {
                writeln!(
                    w,
                    r#"<rect x="728" y="{}" width="10" height="10" fill="{}" rx="2"/>"#,
                    54 + s * 20,
                    SVG[s % 6]
                )?;
                writeln!(
                    w,
                    r#"<text x="742" y="{}" font-size="11">{}</text>"#,
                    63 + s * 20,
                    esc(field)
                )?;
            }
        }
        write!(w, "</svg>")?;
        w.flush()
    }
}
struct Parsed<'a> {
    chart: Chart<'a>,
    specs: Vec<&'a str>,
    files: Vec<String>,
}

fn parse(flags: &[String]) -> io::Result<Parsed<'_>> {
    let mut c = Chart {
        kind: "bar",
        title: "",
        label: "",
        output: "",
        w: 80,
        h: 20,
        color: true,
        dump: false,
        fields: vec![],
        labels: vec![],
        data: vec![],
    };
    let mut specs = vec![];
    let mut files = vec![];
    let mut args = flags.iter();
    while let Some(arg) = args.next() {
        let (flag, mut inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(a, b)| (a, Some(b)));
        let mut value = || {
            inline
                .take()
                .or_else(|| args.next().map(String::as_str))
                .ok_or_else(|| io::Error::other(format!("Missing argument to {flag}")))
        };
        match flag {
            "-k" | "--key" | "-f" | "--fields" => specs.push(value()?),
            "--title" => c.title = value()?,
            "--width" => c.w = value()?.parse().unwrap_or(0),
            "--height" => c.h = value()?.parse().unwrap_or(0),
            "--type" => c.kind = value()?,
            "--output-file" => c.output = value()?,
            "--label-key" => c.label = value()?,
            "--color" => c.color = true,
            "--no-color" => c.color = false,
            "--dump-spec" => c.dump = true,
            "--" => {
                files.extend(args.cloned());
                break;
            }
            _ if flag.starts_with('-') && flag != "-" => {
                return Err(io::Error::other(format!("Unknown option: {flag}")))
            }
            _ => files.push(arg.clone()),
        }
    }
    if !matches!(c.kind, "bar" | "scatter" | "line" | "sparkline") {
        return Err(io::Error::other(format!(
            "Invalid chart type: {}. Must be one of: bar, line, scatter, sparkline",
            c.kind
        )));
    }
    if specs.is_empty() {
        return Err(io::Error::other(
            "Must specify at least one field with --key",
        ));
    }
    if c.w > 1_000_000 || c.h > 1_000_000 || c.w.saturating_mul(c.h) > 16_000_000 {
        return Err(io::Error::other("Chart dimensions too large"));
    }
    Ok(Parsed {
        chart: c,
        specs,
        files,
    })
}

pub(crate) fn input_files(flags: &[String]) -> io::Result<Vec<String>> {
    Ok(parse(flags)?.files)
}

pub fn run(flags: &[String], out: &mut dyn Write) -> io::Result<i32> {
    render(flags, out, |files, emit| {
        records(files, |row| emit(row, None))?;
        Ok(0)
    })
}

pub(crate) fn render(
    flags: &[String],
    out: &mut dyn Write,
    produce: impl FnOnce(
        &[String],
        &mut dyn FnMut(Value, Option<crate::value::Row>) -> io::Result<()>,
    ) -> io::Result<i32>,
) -> io::Result<i32> {
    let Parsed {
        chart: mut c,
        specs,
        files,
    } = parse(flags)?;
    if c.dump {
        writeln!(out, "type: {}\nwidth: {}\nheight: {}", c.kind, c.w, c.h)?;
        if !c.title.is_empty() {
            writeln!(out, "title: {}", c.title)?;
        }
        if !c.label.is_empty() {
            writeln!(out, "label-key: {}", c.label)?;
        }
        writeln!(out, "color: {}", c.color)?;
        if !c.output.is_empty() {
            writeln!(out, "output-file: {}", c.output)?;
        }
    }
    let mut count = 0;
    let code = produce(&files, &mut |row, native| {
        if count == 0 {
            let first = match native {
                Some(first) => first,
                None => crate::json::driver(&serde_json::to_vec(&row)?).unwrap_or_default(),
            };
            for spec in &specs {
                c.fields.extend(crate::groups::expand(spec, &first)?);
            }
            for name in &c.fields {
                if c.dump {
                    writeln!(out, "field: {name}")?;
                }
                c.data.push(vec![]);
            }
        }
        count += 1;
        let label = get(&row, c.label)
            .filter(|v| !v.is_null() && !c.label.is_empty())
            .map_or_else(
                || count.to_string(),
                |v| {
                    v.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.to_string())
                },
            );
        let mut text = vec![];
        if c.dump {
            if !c.label.is_empty() {
                text.push(label);
            }
        } else {
            c.labels.push(label);
        }
        for (field, series) in c.fields.iter().zip(&mut c.data) {
            let val = match get(&row, field) {
                Some(Value::String(s)) => crate::value::Number::coerce(s).float(),
                Some(v) => v.as_f64().unwrap_or(0.),
                None => 0.,
            };
            let val = if val.is_finite() { val } else { 0. };
            if c.dump {
                text.push(js(val));
            } else {
                series.push(val);
            }
        }
        if c.dump {
            writeln!(out, "{}", text.join(" "))?;
        }
        Ok(())
    })?;
    if code != 0 {
        return Ok(code);
    }
    if c.dump || c.data.is_empty() {
        return Ok(0);
    }
    if !c.output.is_empty() {
        c.svg()?;
        writeln!(out, "Wrote chart: {}", c.output)?;
    } else {
        match c.kind {
            "bar" => c.bar(out)?,
            "sparkline" => c.spark(out)?,
            _ => c.plot(out)?,
        }
    }
    Ok(0)
}
