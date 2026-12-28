//! Shape the data and plot commands in Rust. Use the same renderers as Perl
//! so font metrics, PNG palettes and vendor-specific options stay available.
use crate::value::Value;
use crate::{expr::scalar, stream::keys};
use serde_json::json;
use std::{
    io::{self, BufRead, Write},
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

#[derive(Default)]
pub struct Graph {
    fields: Vec<String>,
    file: String,
    title: String,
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
                "--graph-title" if gd => g.title = it.next()?.clone(),
                "--type" if gd => g.kind = it.next()?.clone(),
                "--width" if gd => g.width = it.next()?.parse().ok()?,
                "--height" if gd => g.height = it.next()?.parse().ok()?,
                "--label-x" if gd => g.x = it.next().cloned(),
                "--label-y" if gd => g.y = it.next().cloned(),
                "--option" | "-o" if gd => {
                    let (k, v) = it.next()?.split_once('=')?;
                    g.options.push((k.into(), v.into()));
                }
                _ => return None,
            }
        }
        if g.fields.is_empty()
            || g.bar && g.lines
            || !matches!(g.kind.as_str(), "scatter" | "bar" | "line")
        {
            return None;
        }
        if !gd && !g.file.ends_with(".png") {
            g.file.push_str(".png");
        }
        if !gd && !g.bar && !g.lines && g.fields.len() > 2 && g.using.is_empty() {
            return None;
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
        if self.using.is_empty() {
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
        script.push_str("plot ");
        script.push_str(&plots.join(", "));
        script
    }
    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let mut input = io::stdin().lock();
        if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            input.consume(3);
        }
        self.render(&mut input, out)
    }
    fn render(mut self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<i32> {
        if self.gd && self.dump {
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
        let mut series = vec![Vec::new(); self.fields.len()];
        let mut file = if self.gd || self.dump {
            None
        } else {
            Some(NamedTempFile::new()?)
        };
        let mut first = true;
        for line in input.split(10) {
            let line = line?;
            let Some(row) = crate::json::driver(&line) else {
                let code = crate::json::invalid(&line, false);
                return Ok(if self.gd || code == 2 { code } else { 25 });
            };
            if first && self.gd && self.dump {
                for field in &self.fields {
                    writeln!(out, "field: {field}")?;
                }
            }
            first = false;
            let mut values = vec![];
            for (i, k) in self.fields.iter().enumerate() {
                let v = row.get(k).unwrap_or(&Value::Null);
                if self.gd {
                    series[i].push(serde_json::from_str::<serde_json::Value>(&v.to_string())?);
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
        }
        if self.gd {
            let config = json!({"kind":self.kind,"file":self.file,"width":self.width,"height":self.height,
                             "x":self.x,"y":self.y,"options":self.options,"data":series});
            let mut proc = Command::new("perl")
                .args(["-e", include_str!("../gd.pl")])
                .stdin(Stdio::piped())
                .spawn()?;
            let sent = serde_json::to_writer(proc.stdin.take().unwrap(), &config);
            let status = proc.wait()?;
            sent?;
            return Ok(status.code().unwrap_or(1));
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
}
