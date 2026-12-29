//! XML/Atom importer. Retain just the outermost matching subtree. Nested
//! selectors must not emit the children twice. Never resolve external DTDs.
type Row = serde_json::Map<String, serde_json::Value>;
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
    direct_text: bool,
    plain_run: bool,
    pending_indent: String,
    after_comment: bool,
    cdata: bool,
    mixed_text: bool,
}
impl Element {
    // A whitespace-only run is significant at a tag boundary unless
    // it contains a line break. Comments and CDATA discard it. Entities
    // extend the current run, so delay this decision until the next event.
    fn tag_boundary(&mut self) {
        if !self.pending_indent.is_empty() && !self.pending_indent.contains('\n') {
            self.direct_text = true;
            self.mixed_text |= self.cdata;
            self.text.push_str(&self.pending_indent);
        }
        self.pending_indent.clear();
        self.after_comment = false;
        self.plain_run = false;
    }
    fn finish(mut self) -> Value {
        if self.direct_text {
            if self.values.is_empty() && !self.mixed_text {
                return self.text.into();
            }
            // XML::Twig stores attributes last, even an attribute named content.
            self.values.entry("content").or_insert(self.text.into());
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
            if !atom {
                return;
            } // An attribute wins over a child of the same name.
            *v = Value::Array(vec![v.take()]);
        }
        let items = v.as_array_mut().unwrap();
        if !atom && (item.is_null() || item.as_str() == Some("")) {
            // In forcearray mode an empty element resets earlier
            // siblings of the same name to one empty object.
            items.clear();
            items.push(Value::Object(Row::new()));
        } else {
            items.push(item);
        }
    }
}

pub struct Xml {
    atom: bool,
    follow: bool,
    nested: bool,
    elements: Vec<String>,
    sources: VecDeque<String>,
    filename: Option<String>,
    current: String,
    remaining: usize,
}

fn invalid(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("XML: {e}"))
}

impl Xml {
    pub(crate) fn input_sources(self) -> impl Iterator<Item = String> {
        self.sources.into_iter()
    }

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
            filename: None,
            current: "NONE".into(),
            remaining: usize::MAX,
        };
        if atom {
            plan.elements.push("entry".into())
        }
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--filename-key" | "--fk" => plan.filename = Some(it.next()?.clone()),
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
                "--max" if atom => {
                    // The reference checks the limit after emitting a row.
                    plan.remaining = it.next()?.parse::<usize>().ok()?.max(1);
                }
                path if !path.starts_with('-') => plan.sources.push_back(path.into()),
                _ => return None,
            }
        }
        Some(plan)
    }
    pub fn run(mut self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let result = if self.sources.is_empty() && !self.atom {
            self.read(io::stdin().lock(), out).map(|_| 0)
        } else {
            self.files(out)
        };
        match result {
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                eprintln!("{e}");
                Ok(255)
            }
            other => other,
        }
    }
    fn files(&mut self, out: &mut impl Write) -> io::Result<i32> {
        let mut status = 0;
        while self.remaining > 0 {
            let Some(path) = self.sources.pop_front() else {
                break;
            };
            let source: Option<Box<dyn io::Read>> = if let Some(name) = path.strip_prefix("file:") {
                File::open(name).ok().map(|f| Box::new(f) as _)
            } else if path.starts_with("http://") || path.starts_with("https://") {
                ureq::get(&path)
                    .config()
                    .timeout_global(Some(std::time::Duration::from_secs(180)))
                    .build()
                    .call()
                    .ok()
                    .map(|r| Box::new(r.into_body().into_reader()) as _)
            } else {
                None
            };
            self.current = path;
            if let Some(source) = source {
                self.read(BufReader::new(source), out)?;
            } else {
                // URI user info and query strings can contain credentials.
                eprintln!("GET uri failed, skipping!");
                if self.atom {
                    status = 1;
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
        let mut value = serde_json::Value::Object(row);
        if let Some(k) = &self.filename {
            crate::extensions::put(&mut value, k, self.current.clone().into())?;
        }
        value.sort_all_objects();
        serde_json::to_writer(&mut *out, &value)?;
        out.write_all(b"\n")?;
        self.remaining -= 1;
        Ok(())
    }
    fn read(&mut self, source: impl BufRead, out: &mut impl Write) -> io::Result<()> {
        let mut reader = Reader::from_reader(quick_xml::encoding::DecodingReader::new(source));
        let mut entities = std::collections::HashMap::<String, String>::new();
        reader.config_mut().expand_empty_elements = true;
        let mut stack: Vec<Element> = vec![];
        let mut depth = 0usize;
        let mut root = false;
        let mut attributes = Vec::new();
        let mut buf = vec![];
        let declaration =
            regex::Regex::new(r#"<!ENTITY\s+([\w:.-]+)\s+(?:"([^"<&]*)"|'([^'<&]*)')\s*>"#)
                .unwrap();
        let version = XmlVersion::Implicit1_0;
        while self.remaining > 0 {
            buf.clear();
            match reader.read_event_into(&mut buf).map_err(invalid)? {
                Event::Decl(decl) => {
                    if let Some(encoding) = decl.encoder() {
                        reader.get_mut().set_encoding(encoding);
                    }
                }
                Event::Start(tag) => {
                    if depth == 0 && std::mem::replace(&mut root, true) {
                        return Err(invalid("junk after document element"));
                    }
                    if let Some(parent) = stack.last_mut() {
                        parent.tag_boundary();
                    }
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
                            // A remote feed cannot grant access to local files.
                            if self.current.starts_with("file:")
                                || uri.starts_with("http://")
                                || uri.starts_with("https://")
                            {
                                self.sources.push_back(uri.into());
                            }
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
                            direct_text: false,
                            plain_run: false,
                            pending_indent: String::new(),
                            after_comment: false,
                            cdata: false,
                            mixed_text: false,
                        });
                    } else if !self.atom && (depth == 1 || self.nested) {
                        if let Some(k) = self.elements.iter().find(|e| values.contains_key(*e)) {
                            attributes.push((depth, k.clone(), values[k].clone()));
                        }
                    }
                }
                Event::Text(text) => {
                    if depth == 0 && !text.xml_content(version).trim().is_empty() {
                        return Err(invalid("text outside document element"));
                    }
                    if let Some(node) = stack.last_mut() {
                        let value = text.xml_content(version);
                        let value = if node.after_comment && !node.plain_run {
                            value.trim_start_matches('\n')
                        } else {
                            &value
                        };
                        if !node.plain_run && value.trim().is_empty() {
                            if !node.after_comment {
                                node.pending_indent.push_str(value);
                            }
                        } else {
                            node.mixed_text |= node.cdata;
                            node.direct_text = true;
                            node.plain_run = true;
                            node.text.push_str(&node.pending_indent);
                            node.pending_indent.clear();
                            node.text.push_str(value);
                        }
                    }
                }
                Event::CData(text) => {
                    if let Some(node) = stack.last_mut() {
                        node.plain_run = false;
                        node.after_comment = false;
                        node.pending_indent.clear();
                        // XML::Twig keeps CDATA as a separate text node.
                        // A sole text node is a scalar. Mixed text goes in
                        // content, with indentation before CDATA omitted.
                        if !self.atom {
                            node.mixed_text |= node.direct_text;
                            node.cdata = true;
                        }
                        node.direct_text = true;
                        node.text.push_str(&text.xml_content(version))
                    }
                }
                Event::Comment(_) | Event::PI(_) => {
                    if let Some(node) = stack.last_mut() {
                        node.after_comment = true;
                        node.pending_indent.clear();
                    }
                }
                Event::GeneralRef(r) => {
                    if let Some(node) = stack.last_mut() {
                        node.mixed_text |= node.cdata;
                        node.direct_text = true;
                        node.plain_run = true;
                        node.text.push_str(&node.pending_indent);
                        node.pending_indent.clear();
                        if let Some(c) = r.resolve_char_ref().map_err(invalid)? {
                            node.text.push(c);
                        } else {
                            node.text.push_str(
                                quick_xml::escape::resolve_predefined_entity(&r)
                                    .or_else(|| entities.get(&*r).map(String::as_str))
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
                    if let Some(mut node) = stack.pop() {
                        node.tag_boundary();
                        let name = node.name.clone();
                        if !self.atom {
                            if let Some(parent) = stack.last_mut() {
                                parent.text.push_str(&node.text);
                            }
                        }
                        let v = node.finish();
                        if let Some(parent) = stack.last_mut() {
                            parent.child(name, v, self.atom)
                        } else {
                            self.emit(out, name, v)?;
                        }
                    }
                }
                Event::DocType(d) if d.contains("SYSTEM") || d.contains("PUBLIC") => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "external XML entities are disabled",
                    ));
                }
                Event::DocType(d) => {
                    // Only literal, internal, non-recursive entities. No network
                    // access and no nested substitution of entity definitions.
                    for c in declaration.captures_iter(&d) {
                        let text = c.get(2).or_else(|| c.get(3)).unwrap().as_str();
                        if text.len() > 4096 || entities.len() >= 256 {
                            return Err(invalid("entity limit"));
                        }
                        entities.insert(c[1].to_owned(), text.to_owned());
                    }
                }
                // The Perl reader skips a completely empty input. Even a
                // whitespace-only document is passed to the XML parser.
                Event::Eof if depth == 0 && (root || reader.buffer_position() == 0) => break,
                Event::Eof if !root => return Err(invalid("no element found")),
                Event::Eof => return Err(invalid("unclosed element")),
                _ => {}
            }
        }
        Ok(())
    }
}
