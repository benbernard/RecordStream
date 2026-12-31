//! Native palette plots for togdgraph. The tognuplot command emits a script
//! or invokes the explicitly selected gnuplot renderer.
use crate::value::Value;
use crate::{expr::scalar, stream::keys};

use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

#[derive(Default)]
pub struct Graph {
    fields: Vec<String>,
    inputs: Vec<String>,
    file: String,
    title: String,
    supplied_title: bool,
    dump: bool,
    bar: bool,
    lines: bool,
    command: String,
    labels: Vec<String>,
    plots: Vec<String>,
    pre: Vec<String>,
    using: Vec<String>,
    gd: bool,
    kind: String,
    width: u32,
    height: u32,
    x: Option<String>,
    y: Option<String>,
    options: Vec<(String, String)>,
}

impl Graph {
    pub(crate) fn input_files(self) -> Vec<String> {
        self.inputs
    }

    pub fn parse(cmd: &str, args: &[String]) -> Option<Self> {
        let gd = cmd == "togdgraph";
        let mut g = Self {
            gd,
            file: format!("{cmd}.png"),
            command: "gnuplot".into(),
            kind: "scatter".into(),
            width: 600,
            height: 300,
            ..Default::default()
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--key" | "-k" | "--fields" | "-f" => g.fields.extend(keys(it.next()?)?),
                "--filename-key" | "--fk" => {
                    it.next()?;
                }
                "--file" if !gd => g.file = it.next()?.clone(),
                "--title" if !gd => g.title = it.next()?.clone(),
                "--dump-to-screen" if !gd => g.dump = true,
                "--bargraph" if !gd => g.bar = true,
                "--lines" if !gd => g.lines = true,
                "--gnuplot-command" if !gd => g.command = it.next()?.clone(),
                "--using" if !gd => g.using.push(it.next()?.clone()),
                "--label" | "--plot" | "--precommand" if !gd => {
                    let list = match a.as_str() {
                        "--label" => &mut g.labels,
                        "--plot" => &mut g.plots,
                        _ => &mut g.pre,
                    };
                    list.extend(it.next()?.split(',').map(str::to_owned));
                }
                "--dump-use-spec" if gd => g.dump = true,
                "--png-file" if gd => g.file = it.next()?.clone(),
                "--graph-title" if gd => {
                    g.title = it.next()?.clone();
                    g.supplied_title = true;
                }
                "--type" if gd => g.kind = it.next()?.clone(),
                "--width" if gd => g.width = it.next()?.parse().ok()?,
                "--height" if gd => g.height = it.next()?.parse().ok()?,
                "--label-x" if gd => g.x = it.next().cloned(),
                "--label-y" if gd => g.y = it.next().cloned(),
                "--option" | "-o" if gd => {
                    let (k, v) = it.next()?.split_once('=')?;
                    g.options.push((k.into(), v.into()));
                }
                "--" => {
                    g.inputs.extend(it.cloned());
                    break;
                }
                _ if a == "-" || !a.starts_with('-') || (gd && a == "--keys") => {
                    g.inputs.push(a.clone());
                    g.inputs.extend(it.cloned());
                    break;
                }
                _ => return None,
            }
        }
        if (!gd && g.fields.is_empty())
            || g.bar && g.lines
            || !matches!(g.kind.as_str(), "scatter" | "bar" | "line")
        {
            return None;
        }
        if !gd && !g.file.ends_with(".png") {
            g.file.push_str(".png");
        }
        if !gd && g.command.contains(char::is_whitespace) {
            return None;
        }
        Some(g)
    }

    fn script(&mut self, name: &str) -> String {
        let label = self.fields.join(", ");
        if self.title.is_empty() {
            self.title = label.clone();
        }
        let mut script = format!(
            "set terminal png\nset output '{}'\nset title '{}'\n",
            self.file, self.title
        );
        if self.bar {
            script.push_str("set style data histogram\nset style histogram cluster gap 1\nset style fill solid border -1\n");
        }
        if self.lines {
            script.push_str("set style data linespoints\n");
        }
        for s in &self.pre {
            script.push_str(s);
            script.push('\n');
        }
        if self.using.is_empty() && !self.fields.is_empty() {
            self.using.push(if self.bar || self.lines {
                self.fields
                    .iter()
                    .enumerate()
                    .map(|(i, k)| format!("{} title \"{k}\"", i + 1))
                    .collect::<Vec<_>>()
                    .join(", '' using ")
            } else if self.fields.len() == 1 {
                "1".into()
            } else {
                "1:2".into()
            });
        }
        let mut plots = vec![];
        for (i, spec) in self.using.iter().enumerate() {
            let mut s = format!("'{name}' using {spec} ");
            if !spec.contains("title") {
                s.push_str(&format!("title '{}'", self.labels.get(i).unwrap_or(&label)));
            }
            plots.push(s);
        }
        plots.extend(self.plots.clone());
        if plots.is_empty() {
            // Perl chops the final comma and space even if no fields
            // survived expansion and no plots were requested.
            script.push_str("plo");
        } else {
            script.push_str("plot ");
            script.push_str(&plots.join(", "));
        }
        script
    }
    pub(crate) fn available(&self) -> bool {
        // The reference probes the renderer before opening input files.
        if !self.gd && !self.dump {
            match Command::new(&self.command).stdin(Stdio::null()).status() {
                Ok(_) => {}
                Err(err) => {
                    eprintln!("Could not run gnuplot command: {}: {err}\nMay want to specify a binary with --gnuplot-command",self.command);
                    return false;
                }
            }
        }
        true
    }
    pub(crate) fn run_with(self, input: impl BufRead, out: &mut impl Write) -> io::Result<i32> {
        if !self.available() {
            return Ok(0);
        }
        self.render(input.split(b'\n'), out)
    }
    pub fn run(mut self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        if !self.available() {
            return Ok(0);
        }
        if self.inputs.is_empty() {
            self.inputs.push("-".into());
        }
        // Each file starts a new line stream. A missing final newline
        // must not join the last JSON object to the next file's first.
        let lines = std::mem::take(&mut self.inputs)
            .into_iter()
            .filter_map(|path| {
                let input: Box<dyn BufRead> = if path == "-" {
                    Box::new(io::stdin().lock())
                } else {
                    match std::fs::File::open(&path) {
                        Ok(file) => Box::new(BufReader::new(file)),
                        Err(error) => {
                            crate::files::cannot_open(&path, error);
                            return None;
                        }
                    }
                };
                Some(input.split(b'\n').enumerate().map(|(i, line)| {
                    line.map(|mut line| {
                        if i == 0 && line.starts_with(b"\xef\xbb\xbf") {
                            line.drain(..3);
                        }
                        line
                    })
                }))
            })
            .flatten();
        self.render(lines, out)
    }
    fn render(
        self,
        input: impl Iterator<Item = io::Result<Vec<u8>>>,
        out: &mut impl Write,
    ) -> io::Result<i32> {
        let gd = self.gd;
        self.render_rows(out, |emit| {
            for line in input {
                let line = line?;
                let Some(row) = crate::json::driver(&line) else {
                    let code = crate::json::invalid(&line, false);
                    return Ok(if gd || code == 2 { code } else { 25 });
                };
                emit(row)?;
            }
            Ok(0)
        })
    }
    pub(crate) fn render_rows(
        mut self,
        out: &mut impl Write,
        produce: impl FnOnce(&mut dyn FnMut(crate::value::Row) -> io::Result<()>) -> io::Result<i32>,
    ) -> io::Result<i32> {
        if self.gd && self.dump {
            if !self.supplied_title && (self.x.is_some() || self.y.is_some()) {
                eprintln!("Use of uninitialized value $title in concatenation (.) or string");
            }
            if self.x.is_some() {
                writeln!(out, "x label: {}", self.title)?;
            }
            if self.y.is_some() {
                writeln!(out, "y label: {}", self.title)?;
            }
            writeln!(
                out,
                "type: {}\nwidth: {}\nheight: {}\noutput file: {}",
                self.kind, self.width, self.height, self.file
            )?;
        }
        // GD stores data by field name. Repeated selectors append to
        // the same column, though the dump still lists every selector.
        let mut series: Vec<Vec<Value>> = Vec::new();
        let mut columns = Vec::new();
        let mut file = if self.gd || self.dump {
            None
        } else {
            Some(NamedTempFile::new()?)
        };
        let mut first = true;
        let result = produce(&mut |row| {
            if first && !self.fields.is_empty() {
                self.fields = crate::groups::available(&self.fields.join(","), &row)?;
                if !self.gd
                    && !self.bar
                    && !self.lines
                    && self.fields.len() > 2
                    && self.using.is_empty()
                {
                    eprintln!("Must specify using if more than 2 fields");
                    return Err(crate::status_error(25));
                }
                if self.gd {
                    let mut indices = std::collections::HashMap::new();
                    for field in &self.fields {
                        let next = indices.len();
                        columns.push(*indices.entry(field).or_insert(next));
                    }
                    series.resize_with(indices.len(), Vec::new);
                }
            }
            if first && self.gd && self.dump {
                for field in &self.fields {
                    writeln!(out, "field: {field}")?;
                }
            }
            first = false;
            let mut values = vec![];
            for (i, k) in self.fields.iter().enumerate() {
                // GD::Graph indexes the resulting names directly, whereas
                // tognuplot resolves each selected path on the record.
                let v = if self.gd {
                    row.get(k)
                } else {
                    crate::expr::lookup(&row, k)
                }
                .unwrap_or(&Value::Null);
                if self.gd && self.dump && v.is_null() {
                    eprintln!("Use of uninitialized value $record_spec[{i}] in join");
                }
                if self.gd {
                    series[columns[i]].push(v.clone());
                }
                let value = if !self.gd && v.is_null() {
                    "0".to_string()
                } else {
                    scalar(v).ok_or_else(|| io::Error::other("plot field must be a scalar"))?
                };
                values.push(value);
            }
            if self.dump {
                writeln!(out, "{}", values.join(" "))?;
            }
            if let Some(f) = &mut file {
                writeln!(f, "{}", values.join(" "))?;
            }
            Ok(())
        });
        match result {
            Err(e) if crate::exit_code(&e) == Some(25) => return Ok(25),
            Err(e) => return Err(e),
            Ok(0) => (),
            Ok(code) => return Ok(code),
        }
        if self.gd {
            if series.len() == 1 {
                let n = series[0].len();
                series.push((1..=n).map(|i| Value::from(i as i64)).collect());
                columns = vec![1, 0];
            }
            return self.plot(columns.iter().map(|&i| series[i].as_slice()).collect(), out);
        }
        if let Some(file) = file {
            let script = self.script(&file.path().to_string_lossy());
            let mut proc = match Command::new(&self.command).stdin(Stdio::piped()).spawn() {
                Ok(child) => child,
                Err(err) => {
                    eprintln!("Could not run gnuplot command: {}: {err}\nMay want to specify a binary with --gnuplot-command",self.command);
                    return Ok(0);
                }
            };
            let sent = proc.stdin.take().unwrap().write_all(script.as_bytes());
            let status = proc.wait()?;
            sent?;
            if !status.success() {
                eprintln!("Gnuplot failed, bailing!");
                return Ok(0);
            }
        } else {
            writeln!(out, "{}", self.script("screen"))?;
        }
        writeln!(out, "Wrote graph file: {}", self.file)?;
        Ok(0)
    }
    fn plot(&self, series: Vec<&[Value]>, out: &mut impl Write) -> io::Result<i32> {
        use crate::raster::{Image, LARGE, SMALL, TINY};
        use crate::value::decimal;
        let n = series.first().map_or(0, |column| column.len());
        if n == 0 {
            writeln!(out, "could not plot data")?;
            return Ok(0);
        }
        let mut image = Image::new(self.width, self.height)?;
        let setting = |name: &str| {
            self.options
                .iter()
                .rev()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        let flag = |k: &str, default: bool| setting(k).map_or(default, |s| !matches!(s, "0" | ""));
        let int = |k: &str, default: i32| {
            setting(k)
                .and_then(|s| s.parse().ok())
                .unwrap_or(default)
                .clamp(-8192, 8192)
        };
        let text = |v: &str| v.chars().count() as i32;
        // The Perl command retains --graph-title for its dump labels,
        // but only a GD option actually sets the title on the image.
        let title = setting("title").unwrap_or("");
        let xlabel = setting("x_label").or(self.x.as_deref()).unwrap_or("");
        let ylabel = setting("y_label").or(self.y.as_deref()).unwrap_or("");
        let ticks = int("y_tick_number", 5).max(1);
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for v in series[1..]
            .iter()
            .copied()
            .flatten()
            .filter(|v| !v.is_null())
        {
            let f = v.num().float();
            low = low.min(f);
            high = high.max(f);
        }
        if self.kind == "bar" {
            low = low.min(0.);
            high = high.max(0.)
        }
        if !low.is_finite() || !high.is_finite() {
            low = -1.;
            high = 1.
        }
        if low == high {
            let margin = if low == 0. { 1. } else { low.abs() * 0.5 };
            low -= margin;
            high += margin;
        }
        let range = high - low;
        let scale = 10f64.powf(range.log10().floor());
        if !scale.is_finite() || scale == 0. {
            return Err(io::Error::other("invalid plot range"));
        }
        for step in [0.2, 0.5, 1., 2., 5., 10.].map(|m| scale * m) {
            let start = (low / step).floor() * step;
            let end = start + f64::from(ticks) * step;
            if end >= high {
                low = start;
                high = end;
                break;
            }
        }
        if let Some(v) = setting("y_min_value") {
            low = v.parse().unwrap_or(low)
        }
        if let Some(v) = setting("y_max_value") {
            high = v.parse().unwrap_or(high)
        }
        let labels: Vec<_> = (0..=ticks)
            .map(|i| decimal(low + f64::from(i) * (high - low) / f64::from(ticks), false))
            .collect();
        let yl = labels.iter().map(|s| text(s)).max().unwrap_or(0);
        let left = int("l_margin", 0) + yl * 5 + 4 + if ylabel.is_empty() { 0 } else { 17 };
        let mut right = self.width as i32 - 1 - int("r_margin", 0);
        // GD reserves an integer number of pixels per bar group by
        // increasing the right margin before drawing the plot box.
        if flag("correct_width", self.kind == "bar")
            && !flag("x_tick_number", false)
            && right > left
        {
            right -= ((right - left) as usize % (n + 1)) as i32;
        }
        let top = int("t_margin", 0) + 4 + if title.is_empty() { 0 } else { 16 };
        let bottom =
            self.height as i32 - 13 - int("b_margin", 0) - if xlabel.is_empty() { 0 } else { 17 };
        if right <= left || bottom <= top {
            writeln!(out, "could not plot data")?;
            return Ok(0);
        }
        // GD names use three brightness levels. In particular, "red"
        // is darker than "lred", the first series' default color.
        let parse_color = |name: &str| match name {
            "black" => [0; 3],
            "white" => [255; 3],
            "lgray" => [191; 3],
            "gray" => [127; 3],
            "dgray" => [63; 3],
            "pink" => [255, 183, 193],
            "dpink" => [255, 105, 180],
            "gold" => [255, 215, 0],
            "orange" => [255, 127, 0],
            "lorange" => [255, 183, 0],
            "cyan" => [0, 255, 255],
            "marine" => [127, 127, 255],
            "lbrown" => [210, 180, 140],
            "dbrown" => [165, 42, 42],
            hex if hex.starts_with('#') && hex.len() == 7 => u32::from_str_radix(&hex[1..], 16)
                .unwrap_or(0)
                .to_be_bytes()[1..]
                .try_into()
                .unwrap(),
            name => {
                let (level, hue) = if let Some(s) = name.strip_prefix('l') {
                    (255, s)
                } else if let Some(s) = name.strip_prefix('d') {
                    (127, s)
                } else {
                    (191, name)
                };
                match hue {
                    "red" => [level, 0, 0],
                    "green" => [0, level, 0],
                    "blue" => [0, 0, level],
                    "yellow" => [level, level, 0],
                    "purple" => [level, 0, level],
                    _ => {
                        eprintln!("Colour {name} is not defined, reverting to black");
                        [0; 3]
                    }
                }
            }
        };
        // Palette order affects the encoded bytes even for unused colors.
        let mut allocate =
            |key: &str, default: &str| image.color(parse_color(setting(key).unwrap_or(default)));
        allocate("bgclr", "white");
        let fg = allocate("fgclr", "dblue");
        let ink = allocate("textclr", "dblue");
        let label_ink = allocate("labelclr", "dblue");
        let axis_ink = allocate("axislabelclr", "dblue");
        let border = allocate("accentclr", "gray");
        let value_ink = allocate("valuesclr", "dblue");
        allocate("legendclr", "dblue");
        let fill = setting("boxclr")
            .filter(|s| !matches!(*s, "" | "0"))
            .map(|s| image.color(parse_color(s)));
        let xpos =
            |s: &str, w: i32, p: f64| left + (f64::from(right - left - w * text(s)) * p) as i32;
        image.text(LARGE, xpos(title, 8, 0.5), top - 20, title, ink, false);
        image.text(
            SMALL,
            xpos(xlabel, 6, 0.75),
            bottom + 17,
            xlabel,
            label_ink,
            false,
        );
        image.text(
            SMALL,
            left - yl * 5 - 21,
            (top + bottom + text(ylabel) * 6) / 2,
            ylabel,
            label_ink,
            true,
        );
        if flag("box_axis", true) {
            if let Some(color) = fill {
                image.rect(left + 1, top + 1, right - 1, bottom - 1, color, true);
            }
            image.rect(left, top, right, bottom, fg, false)
        } else {
            image.line(left, top, left, bottom, fg);
            image.line(left, bottom, right, bottom, fg)
        }
        let step = f64::from(right - left) / (n + 1) as f64;
        let coord = |i: usize| (f64::from(left) + (i + 1) as f64 * step).round_ties_even() as i32;
        let y = |v: f64| {
            (f64::from(bottom) - (v - low) * (f64::from(bottom - top) / (high - low)))
                .round_ties_even()
                .clamp(-16384., f64::from(self.height) + 16384.) as i32
        };
        // The shorthand updates both settings at the point it occurs,
        // so subsequent axis-specific options take precedence.
        let tick_option = |axis: &str, both: &str| {
            self.options
                .iter()
                .rev()
                .find(|(k, _)| k == axis || k == both)
                .map(|(_, v)| v.as_str())
        };
        let long_ticks =
            |axis: &str| tick_option(axis, "long_ticks").is_some_and(|v| !matches!(v, "0" | ""));
        let tick = |axis: &str| {
            tick_option(axis, "tick_length")
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(4)
                .clamp(-8192, 8192)
        };
        for (i, s) in labels.iter().enumerate() {
            let yi = (f64::from(bottom) - i as f64 * f64::from(bottom - top) / f64::from(ticks))
                .round_ties_even() as i32;
            image.line(
                left,
                yi,
                if long_ticks("y_long_ticks") {
                    right
                } else {
                    left + tick("y_tick_length")
                },
                yi,
                fg,
            );
            if flag("y_plot_values", true) {
                image.text(TINY, left - 4 - 5 * text(s), yi - 4, s, axis_ink, false)
            }
        }
        for (i, s) in series[0].iter().enumerate() {
            let xi = coord(i);
            if flag("x_ticks", true) {
                image.line(
                    xi,
                    bottom,
                    xi,
                    if long_ticks("x_long_ticks") {
                        top
                    } else {
                        bottom - tick("x_tick_length")
                    },
                    fg,
                )
            }
            if flag("x_plot_values", true) && i % int("x_label_skip", 1).max(1) as usize == 0 {
                let label = s.text();
                image.text(
                    TINY,
                    xi - (5 * text(&label) + 1) / 2,
                    bottom + 4,
                    &label,
                    axis_ink,
                    false,
                );
            }
        }
        let palette = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 0],
            [255, 0, 255],
            [0, 255, 255],
            [255, 183, 0],
        ];
        // The option parser supplies strings. GD requires an array for
        // dclrs and rejects a scalar before writing the output file.
        if let Some(colors) = setting("dclrs") {
            eprintln!("Can't use string (\"{colors}\") as an ARRAY ref");
            return Ok(255);
        }
        let zero = y(0.).clamp(top, bottom);
        for (j, vs) in series[1..].iter().enumerate() {
            let color = image.color(palette[j % palette.len()]);
            let mut last = None;
            for (i, v) in vs.iter().enumerate() {
                if v.is_null() {
                    if !flag("skip_undef", false) {
                        last = None
                    }
                    continue;
                }
                let x = coord(i);
                let y = y(v.num().float());
                match self.kind.as_str() {
                    "line" => {
                        let (a, b) = last.unwrap_or((x, y));
                        let width = int("line_width", 1).clamp(1, 256);
                        for k in 1..=width {
                            image.line(a, b + width / 2 - k, x, y + width / 2 - k, color)
                        }
                    }
                    "bar" => {
                        let pad = f64::from(int("bar_spacing", 0)) / 2.;
                        let group = step / (series.len() - 1) as f64;
                        let start = f64::from(x) - step / 2. + j as f64 * group;
                        let a = (start + 1. + pad) as i32;
                        let b = (start + group - pad) as i32;
                        image.rect(a, y, b, zero, color, true);
                        if flag("borderclrs", true) {
                            image.rect(a, y, b, zero, border, false)
                        }
                    }
                    _ => {
                        let r = int("marker_size", 4).clamp(0, 256);
                        image.marker(x, y, r, j, color);
                    }
                }
                last = Some((x, y))
            }
        }
        if self.kind == "bar" {
            image.line(left, zero, right, zero, fg)
        }
        if flag("show_values", false) {
            let vertical = flag("values_vertical", false);
            let spacing = int("values_space", 4);
            for (j, data) in series[1..].iter().enumerate() {
                let offset = if self.kind == "bar" && !flag("overwrite", false) {
                    ((j as f64 + 0.5) / (series.len() - 1) as f64 - 0.5) * step
                } else {
                    0.0
                };
                for (i, v) in data.iter().enumerate().filter(|(_, v)| !v.is_null()) {
                    let label = v.text();
                    let x = (f64::from(coord(i)) + offset) as i32;
                    let bottom = y(v.num().float()) - spacing;
                    let (x, y) = if vertical {
                        (x - 4, bottom)
                    } else {
                        (x - (text(&label) * 5 + 1) / 2, bottom - 8)
                    };
                    image.text(TINY, x, y, &label, value_ink, vertical);
                }
            }
        }
        image.save(
            &mut std::fs::File::create(&self.file)?,
            flag("transparent", true),
            flag("interlaced", true),
        )?;
        Ok(0)
    }
}
