//! XML/Atom importer. Retain just the outermost matching subtree. Nested
//! selectors must not emit the children twice. Never resolve external DTDs.
use crate::expr::Row;
use quick_xml::{events::Event, Reader, XmlVersion};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufRead, BufReader, Write},
};

struct Element {
    name: String,
    values: Row,
    text: String,
}
impl Element {
    fn finish(mut self) -> Value {
        if !self.text.trim().is_empty() {
            if self.values.is_empty() {
                return self.text.into();
            }
            self.values.insert("content".into(), self.text.into());
        }
        if self.values.is_empty() {
            Value::Null
        } else {
            Value::Object(self.values)
        }
    }
    fn child(&mut self, name: String, item: Value, atom: bool) {
        if atom && !self.values.contains_key(&name) {
            self.values.insert(name, item);
            return;
        }
        let v = self
            .values
            .entry(name)
            .or_insert_with(|| Value::Array(vec![]));
        if !v.is_array() {
            *v = Value::Array(vec![v.take()]);
        }
        v.as_array_mut().unwrap().push(item);
    }
}

pub struct Xml {
    atom: bool,
    follow: bool,
    nested: bool,
    elements: Vec<String>,
    sources: VecDeque<String>,
    remaining: usize,
}

fn invalid(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("XML: {e}"))
}

impl Xml {
    pub fn parse(args: &[String]) -> Option<Self> {
        let atom = match args[0].as_str() {
            "fromxml" => false,
            "fromatomfeed" => true,
            _ => return None,
        };
        let mut plan = Self {
            atom,
            follow: true,
            nested: false,
            elements: vec![],
            sources: VecDeque::new(),
            remaining: usize::MAX,
        };
        if atom {
            plan.elements.push("entry".into())
        }
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--element" if !atom => {
                    for k in it.next()?.split(',') {
                        if k.contains(['[', '*', '/']) {
                            return None;
                        }
                        if !plan.elements.iter().any(|e| e == k) {
                            plan.elements.push(k.into());
                        }
                    }
                }
                "--nested" if !atom => plan.nested = true,
                "--nofollow" | "--no-follow" if atom => plan.follow = false,
                "--follow" if atom => plan.follow = true,
                "--max" if atom => plan.remaining = it.next()?.parse().ok()?,
                path if path.starts_with("file:") => plan.sources.push_back(path.into()),
                _ => return None,
            }
        }
        Some(plan)
    }
    pub fn run(mut self, out: &mut impl Write) -> io::Result<i32> {
        if self.sources.is_empty() && !self.atom {
            self.read(io::stdin().lock(), out)?;
        }
        let mut status = 0;
        while self.remaining > 0 {
            let Some(path) = self.sources.pop_front() else {
                break;
            };
            let Some(name) = path.strip_prefix("file:") else {
                return Err(invalid("only local file links supported"));
            };
            match File::open(name) {
                Ok(f) => self.read(BufReader::new(f), out)?,
                Err(e) => {
                    eprintln!("GET uri: '{path}' failed, skipping! {e}");
                    if self.atom {
                        status = 1;
                    }
                }
            }
        }
        Ok(status)
    }
    fn emit(&mut self, out: &mut impl Write, name: String, item: Value) -> io::Result<()> {
        let mut row = match item {
            Value::Object(m) => m,
            v => Row::from_iter([("value".into(), v)]),
        };
        if self.elements.len() > 1 {
            row.insert("element".into(), name.into());
        }
        serde_json::to_writer(&mut *out, &row)?;
        out.write_all(b"\n")?;
        self.remaining -= 1;
        Ok(())
    }
    fn read(&mut self, source: impl BufRead, out: &mut impl Write) -> io::Result<()> {
        let mut reader = Reader::from_reader(source);
        reader.config_mut().expand_empty_elements = true;
        let mut stack: Vec<Element> = vec![];
        let mut depth = 0usize;
        let mut attributes = Vec::new();
        let mut buf = vec![];
        let version = XmlVersion::Implicit1_0;
        while self.remaining > 0 {
            buf.clear();
            match reader.read_event_into(&mut buf).map_err(invalid)? {
                Event::Start(tag) => {
                    depth += 1;
                    if depth > 256 {
                        return Err(invalid("nesting exceeds 256 levels"));
                    }
                    let name = tag.name().0.to_owned();
                    let mut values = Row::new();
                    for attr in tag.attributes() {
                        let attr = attr.map_err(invalid)?;
                        let value = attr.normalized_value(version).map_err(invalid)?;
                        values.insert(attr.key.0.to_owned(), value.as_ref().into());
                    }
                    if self.atom
                        && self.follow
                        && depth == 2
                        && name == "link"
                        && values.get("rel").and_then(Value::as_str) == Some("next")
                    {
                        if let Some(uri) = values.get("href").and_then(Value::as_str) {
                            self.sources.push_back(uri.into());
                        }
                    }
                    if !stack.is_empty()
                        || ((depth == 2 || (depth > 1 && self.nested))
                            && self.elements.contains(&name))
                    {
                        stack.push(Element {
                            name,
                            values,
                            text: String::new(),
                        });
                    } else if !self.atom && (depth == 1 || self.nested) {
                        if let Some(k) = self.elements.iter().find(|e| values.contains_key(*e)) {
                            attributes.push((depth, k.clone(), values[k].clone()));
                        }
                    }
                }
                Event::Text(text) => {
                    if let Some(node) = stack.last_mut() {
                        node.text.push_str(&text.xml_content(version))
                    }
                }
                Event::CData(text) => {
                    if let Some(node) = stack.last_mut() {
                        node.text.push_str(&text.xml_content(version))
                    }
                }
                Event::GeneralRef(r) => {
                    if let Some(node) = stack.last_mut() {
                        if let Some(c) = r.resolve_char_ref().map_err(invalid)? {
                            node.text.push(c);
                        } else {
                            node.text.push_str(
                                quick_xml::escape::resolve_predefined_entity(&r)
                                    .ok_or_else(|| invalid("unknown entity"))?,
                            );
                        }
                    }
                }
                Event::End(_) => {
                    // XML::Twig invokes attribute handlers when their owning
                    // element closes, after any nested selected elements.
                    if attributes.last().is_some_and(|(at, _, _)| *at == depth) {
                        let (_, k, v) = attributes.pop().unwrap();
                        self.emit(out, k, v)?;
                    }
                    depth = depth
                        .checked_sub(1)
                        .ok_or_else(|| invalid("unmatched closing element"))?;
                    if let Some(node) = stack.pop() {
                        let name = node.name.clone();
                        let v = node.finish();
                        if let Some(parent) = stack.last_mut() {
                            parent.child(name, v, self.atom)
                        } else {
                            self.emit(out, name, v)?;
                        }
                    }
                }
                Event::Eof if depth == 0 => break,
                Event::Eof => return Err(invalid("unclosed element")),
                _ => {}
            }
        }
        Ok(())
    }
}
