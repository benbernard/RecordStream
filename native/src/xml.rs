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
    skipped: bool,
}

/// Resolve the "next" link of an Atom page against the page's own address.
/// Only a local feed may name local files.
fn next_link(base: &str, href: &str) -> Option<String> {
    let remote = |s: &str| s.starts_with("http://") || s.starts_with("https://");
    if remote(href) {
        return Some(href.into());
    }
    let scheme = href
        .split_once(':')
        .is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    if !remote(base) {
        // A local page. Its links are file names beside it. A page read
        // from a pipe or a device may have come from anywhere, so it
        // names no local file.
        if !local_name(base).is_some_and(|name| std::path::Path::new(&name).is_file()) {
            return None;
        }
        if scheme {
            return href.starts_with("file:").then(|| href.into());
        }
        let page = std::path::Path::new(base.strip_prefix("file:").unwrap_or(base));
        let name = page.parent().unwrap_or(std::path::Path::new("")).join(href);
        let name = name.to_str()?;
        return Some(if base.starts_with("file:") {
            format!("file:{name}")
        } else {
            name.into()
        });
    }
    if scheme {
        return None;
    }
    let base = &base[..base.find(['?', '#']).unwrap_or(base.len())];
    let authority = base.find("://")? + 3;
    let origin = base[authority..]
        .find('/')
        .map_or(base.len(), |i| authority + i);
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{}//{rest}", &base[..authority - 2]));
    }
    if href.starts_with('?') || href.starts_with('#') {
        return Some(format!("{base}{href}"));
    }
    let (path, tail) = href.split_at(href.find(['?', '#']).unwrap_or(href.len()));
    let mut segments: Vec<&str> = if path.starts_with('/') {
        vec![]
    } else {
        let mut parent: Vec<&str> = base[origin..].split('/').skip(1).collect();
        parent.pop();
        parent
    };
    for segment in path.split('/') {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let segments: Vec<&str> = segments
        .iter()
        .enumerate()
        .filter(|(i, s)| !s.is_empty() || *i + 1 == segments.len())
        .map(|(_, s)| *s)
        .collect();
    Some(format!("{}/{}{tail}", &base[..origin], segments.join("/")))
}

/// The local file an argument names: a plain path or a file URI, whose
/// authority may be empty or localhost and whose path may be percent-encoded.
fn local(path: &str) -> Option<File> {
    File::open(local_name(path)?).ok()
}

/// The file a local source names: a path, or a file URI in any of its
/// spellings.
fn local_name(path: &str) -> Option<String> {
    let Some(name) = path.strip_prefix("file:") else {
        return (!path.contains("://")).then(|| path.to_owned());
    };
    if std::path::Path::new(name).exists() {
        return Some(name.to_owned());
    }
    let name = match name.strip_prefix("//") {
        Some(rest) => {
            let (host, path) = rest.split_at(rest.find('/')?);
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return None;
            }
            path
        }
        None => name,
    };
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = |b: u8| (b as char).to_digit(16);
        if let (b'%', [h, l, after @ ..]) = (*first, tail) {
            if let (Some(h), Some(l)) = (hex(*h), hex(*l)) {
                bytes.push((h * 16 + l) as u8);
                rest = after;
                continue;
            }
        }
        bytes.push(*first);
        rest = tail;
    }
    String::from_utf8(bytes).ok()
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
            skipped: false,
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
    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        self.records(&mut |row| {
            serde_json::to_writer(&mut *out, &row)?;
            out.write_all(b"\n")
        })
    }
    pub(crate) fn records(
        mut self,
        out: &mut dyn FnMut(Value) -> io::Result<()>,
    ) -> io::Result<i32> {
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
    fn files(&mut self, out: &mut dyn FnMut(Value) -> io::Result<()>) -> io::Result<i32> {
        let mut status = 0;
        while self.remaining > 0 {
            let Some(path) = self.sources.pop_front() else {
                break;
            };
            // A page's links are relative to the address that answered,
            // which after a redirect is not the one requested.
            let mut address = path.clone();
            let source: Option<Box<dyn io::Read>> = if path.starts_with("http://")
                || path.starts_with("https://")
            {
                ureq::get(&path)
                    .config()
                    .timeout_global(Some(std::time::Duration::from_secs(180)))
                    .build()
                    .call()
                    .ok()
                    .map(|r| {
                        use ureq::ResponseExt;
                        address = r.get_uri().to_string();
                        Box::new(r.into_body().into_reader()) as _
                    })
            } else {
                local(&path).map(|f| Box::new(f) as _)
            };
            self.current = address;
            if let Some(source) = source {
                self.read(BufReader::new(source), out)?;
            } else {
                // URI user info and query strings can contain credentials.
                eprintln!("GET uri failed, skipping!");
                crate::files::source_failed();
                if self.atom {
                    status = 1;
                }
            }
        }
        if self.skipped {
            status = 1;
        }
        Ok(status)
    }
    fn emit(
        &mut self,
        out: &mut dyn FnMut(Value) -> io::Result<()>,
        name: String,
        item: Value,
    ) -> io::Result<()> {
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
        out(value)?;
        self.remaining -= 1;
        Ok(())
    }
    fn read(
        &mut self,
        source: impl BufRead,
        out: &mut dyn FnMut(Value) -> io::Result<()>,
    ) -> io::Result<()> {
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
                        let value = attr
                            .normalized_value_with(version, 1, |name| {
                                quick_xml::escape::resolve_predefined_entity(name)
                                    .or_else(|| entities.get(name).map(String::as_str))
                            })
                            .map_err(invalid)?;
                        values.insert(attr.key.0.to_owned(), value.as_ref().into());
                    }
                    if self.atom
                        && self.follow
                        && depth == 2
                        && name == "link"
                        && values.get("rel").and_then(Value::as_str) == Some("next")
                    {
                        if let Some(uri) = values.get("href").and_then(Value::as_str) {
                            // Finish this feed before the next argument.
                            match next_link(&self.current, uri) {
                                Some(next) => self.sources.push_front(next),
                                None => {
                                    // A remote feed cannot grant access to
                                    // local files. Later pages are missing.
                                    eprintln!("Cannot follow the next link of this feed, skipping!");
                                    self.skipped = true;
                                }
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
                        // The closing tag pops these, so stack them in reverse
                        // to emit them in the order they were requested.
                        for k in self.elements.iter().rev() {
                            if let Some(v) = values.get(k) {
                                attributes.push((depth, k.clone(), v.clone()));
                            }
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
                    while self.remaining > 0
                        && attributes.last().is_some_and(|(at, _, _)| *at == depth)
                    {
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
                Event::DocType(d) => {
                    // Only literal, internal, non-recursive entities. No network
                    // access and no nested substitution of entity definitions.
                    // An external DTD named by SYSTEM or PUBLIC is never
                    // fetched. A reference to an entity that only such a
                    // DTD declares fails later as an unknown entity.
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
