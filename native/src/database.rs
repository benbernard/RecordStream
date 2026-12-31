//! DBI-compatible options and SQLite support. The shorthand has a separate
//! schema policy so it never changes the meaning of existing --dbfile calls.
use crate::value::{Number, Row, Value};
use crate::{expr::scalar, json::driver};
use rusqlite::{
    params_from_iter,
    types::{Value as SqlValue, ValueRef},
    Connection,
};
use std::io::{self, BufRead, Write};

#[cfg(feature = "server-db")]
mod server;

fn input_row(line: &[u8], name: &str) -> io::Result<Row> {
    driver(line).ok_or_else(|| {
        if simdutf8::basic::from_utf8(line).is_err() {
            crate::status_error(2)
        } else {
            io::Error::other(format!("invalid JSON row for {name}"))
        }
    })
}

#[derive(Default)]
pub struct Database {
    path: String,
    inputs: Vec<String>,
    ts: bool,
    sql: Option<String>,
    table: String,
    fields: Vec<(String, String)>,
    drop_table: bool,
    driver: String,
    host: String,
    port: Option<u16>,
    database: String,
    user: String,
    password: String,
    easy: bool,
    debug: bool,
    filename: Option<String>,
}
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn bytes(s: &[u8]) -> Value {
    match std::str::from_utf8(s) {
        Ok(s) => s.into(),
        Err(_) => s.iter().copied().map(char::from).collect::<String>().into(),
    }
}
fn fields(list: &str) -> Option<Vec<(String, String)>> {
    // A DECIMAL precision may contain a comma.
    let mut depth = 0i32;
    let mut start = 0;
    let mut pairs = vec![];
    for (i, c) in list
        .char_indices()
        .chain(std::iter::once((list.len(), ',')))
    {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                let spec = &list[start..i];
                start = i + 1;
                let (k, t) = spec.split_once('=').unwrap_or((spec, ""));
                if k.is_empty()
                    || k.contains('\0')
                    || !t
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " _(),".contains(c))
                {
                    return None;
                }
                pairs.push((k.into(), t.into()));
            }
            _ => {}
        }
        if !(0..=1).contains(&depth) {
            return None;
        }
    }
    (depth == 0).then_some(pairs)
}
impl Database {
    // Discover the files a stage reads without opening a connection.
    pub(crate) fn input_files(self) -> (Vec<String>, Option<String>) {
        let db = (self.driver == "sqlite" && self.sql.is_some() && self.path != ":memory:")
            .then_some(self.path);
        (self.inputs, db)
    }

    // An upstream operation supplies all records, even when the DB
    // option parser left trailing arguments for the file reader.
    pub(crate) fn use_chain_input(&mut self) {
        self.inputs.clear();
    }

    /// The first option of fromdb or todb that the command does not have.
    pub fn unknown_option<'a>(command: &str, flags: &'a [String]) -> Option<&'a str> {
        let insert = command == "todb";
        let mut it = flags.iter().map(String::as_str);
        while let Some(word) = it.next() {
            let name = if word.starts_with("--") {
                word.split_once('=').map_or(word, |(name, _)| name)
            } else {
                word
            };
            match name {
                "--sqlite" | "--dbfile" | "--type" | "--table" | "--db" | "--dbname" | "--host"
                | "--port" | "--user" | "--password" | "--filename-key" | "--fk" => {
                    if name == word {
                        it.next();
                    }
                }
                "--sql" if !insert => {
                    if name == word {
                        it.next();
                    }
                }
                "-k" | "--key" | "-f" | "--fields" if insert => {
                    if name == word {
                        it.next();
                    }
                }
                "--drop" | "--debug" if insert => (),
                "-" | "--" => return None,
                _ if name.starts_with('-') => return Some(name),
                _ => (),
            }
        }
        None
    }

    pub fn parse(args: &[String], ts: bool) -> Option<Self> {
        let insert = match args[0].as_str() {
            "fromdb" => false,
            "todb" => true,
            _ => return None,
        };
        let mut d = Self {
            ts,
            path: if ts { ":memory:" } else { "testDb" }.into(),
            table: "recs".into(),
            driver: "sqlite".into(),
            ..Default::default()
        };
        let mut has_table = false;
        let mut has_path = false;
        let mut it = args[1..].iter().map(String::as_str);
        while let Some(a) = it.next() {
            let (k, v) = if a.starts_with("--") {
                a.split_once('=').map_or((a, None), |(k, v)| (k, Some(v)))
            } else {
                (a, None)
            };
            let mut next = || v.or_else(|| it.next());
            match k {
                "--sqlite" | "--dbfile" => {
                    d.path = next()?.into();
                    d.easy = k == "--sqlite";
                    // Options are read in any order, as the examples in
                    // the help write them: --dbfile F --table T names T.
                    // Perl 4.0.25 took everything after --dbfile as input
                    // files and wrote to the table recs.
                    has_path = true;
                }
                "--type" => {
                    d.driver = next()?.into();
                }
                "--sql" if !insert => d.sql = Some(next()?.into()),
                "--table" => {
                    d.table = next()?.into();
                    has_table = true
                }
                "--drop" if insert => d.drop_table = true,
                "--debug" if insert => d.debug = true,
                "--db" | "--dbname" => d.database = next()?.into(),
                "--host" => d.host = next()?.into(),
                "--port" => d.port = Some(next()?.parse().ok()?),
                "--user" => d.user = next()?.into(),
                "--password" => d.password = next()?.into(),
                "--filename-key" | "--fk" => d.filename = Some(next()?.into()),
                "-k" | "--key" | "-f" | "--fields" if insert => {
                    for (name, t) in fields(next()?)? {
                        crate::expr::register_nested_key(&name);
                        if let Some((_, kind)) = d.fields.iter_mut().find(|(n, _)| *n == name) {
                            *kind = t
                        } else {
                            d.fields.push((name, t))
                        }
                    }
                }
                path if !path.starts_with('-')
                    && !has_path
                    && [".db", ".sqlite", ".sqlite3"]
                        .iter()
                        .any(|s| path.ends_with(s)) =>
                {
                    d.path = path.into();
                    d.easy = true;
                    has_path = true
                }
                table if !table.starts_with('-') && d.easy && !has_table => {
                    d.table = table.into();
                    has_table = true
                }
                // The first word that is not an option starts the input
                // files. An unknown option is an error, not a file name.
                _ if insert
                    && !ts
                    && !d.easy
                    && d.driver == "sqlite"
                    && (!a.starts_with('-') || a == "-" || a == "--") =>
                {
                    if a != "--" {
                        d.inputs.push(a.into());
                    }
                    d.inputs.extend(it.map(str::to_owned));
                    break;
                }
                arg if !ts && !d.easy && !arg.starts_with('-') => {
                    if insert {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if ts {
            if d.driver == "postgres" {
                d.driver = "pg".into()
            }
            if (matches!(d.driver.as_str(), "mysql" | "pg" | "oracle") && d.database.is_empty())
                || (d.driver == "mysql" && d.host.is_empty())
            {
                return None;
            }
        }
        if !matches!(d.driver.as_str(), "pg" | "mysql" | "oracle" | "sqlite")
            || d.table.contains('\0')
            || d.table.is_empty()
            || d.path.is_empty()
        {
            return None;
        }
        if d.driver != "sqlite" && has_path {
            return None;
        }
        if !insert && d.sql.is_none() {
            if !has_table && !d.easy {
                // The legacy driver opens an explicit database before
                // fromdb checks for a missing operation. Never treat the
                // remaining arguments as an insert or as SQL.
                return (!ts && has_path && d.driver == "sqlite").then_some(d);
            }
            let table = d
                .table
                .split('.')
                .map(|s| d.identifier(s))
                .collect::<Vec<_>>()
                .join(".");
            d.sql = Some(format!("SELECT * FROM {table}"));
        }
        Some(d)
    }
    fn identifier(&self, s: &str) -> String {
        if self.driver == "mysql" {
            format!("`{}`", s.replace('`', "``"))
        } else {
            quote(s)
        }
    }
    fn infer(&mut self, row: &Row) {
        if self.fields.is_empty() {
            self.fields
                .extend(row.keys().map(|k| (k.clone(), String::new())))
        }
    }
    fn values(&self, row: &Row) -> io::Result<Vec<String>> {
        self.fields
            .iter()
            .map(|(k, t)| {
                // An array or a hash is stored as JSON. Perl 4.0.25 stored
                // the address it had in memory, HASH(0x55d0c8a3).
                let field = crate::expr::lookup(row, k).unwrap_or(&Value::Null);
                let value = if crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() {
                    scalar(field)
                } else {
                    crate::expr::shown(field)
                }
                .ok_or_else(|| io::Error::other("invalid field"))?;
                Ok(if t.is_empty() {
                    value.chars().take(255).collect()
                } else {
                    value
                })
            })
            .collect()
    }
    fn emit(&self, mut row: Row, out: &mut impl Write) -> io::Result<()> {
        if let Some(k) = &self.filename {
            row.insert(k.clone(), "NONE".into());
        }
        crate::value::write_row(out, &row)?;
        writeln!(out)
    }
    fn trace(&self, out: &mut impl Write, sql: &str) -> io::Result<()> {
        if self.debug {
            if !self.password.is_empty() && sql.contains(&self.password) {
                writeln!(out, "Running: [redacted]")?
            } else {
                writeln!(out, "Running: {sql}")?
            }
        }
        Ok(())
    }
    fn trace_insert(
        &self,
        out: &mut impl Write,
        prefix: &str,
        values: &[String],
    ) -> io::Result<()> {
        if self.debug {
            let shown = values
                .iter()
                .zip(&self.fields)
                .map(|(v, (name, _))| {
                    if matches!(
                        name.to_ascii_lowercase().as_str(),
                        "password" | "pass" | "passwd" | "token" | "secret"
                    ) {
                        return "'[redacted]'".to_owned();
                    }
                    if self.driver == "mysql" {
                        format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'"))
                    } else {
                        format!("'{}'", v.replace('\'', "''"))
                    }
                })
                .collect::<Vec<_>>()
                .join(",");
            self.trace(out, &format!("{prefix} ({shown})"))?;
        }
        Ok(())
    }
    fn create_sql(&self) -> String {
        let id = match self.driver.as_str() {
            "pg" if self.ts => "GENERATED ALWAYS AS IDENTITY PRIMARY KEY",
            "pg" | "oracle" => "GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY",
            "mysql" => "PRIMARY KEY AUTO_INCREMENT",
            _ => "PRIMARY KEY AUTOINCREMENT",
        };
        let cols = self
            .fields
            .iter()
            .map(|(k, t)| {
                let kind = if t.is_empty() { "VARCHAR(255)" } else { t };
                format!(" {} {kind}", self.identifier(k))
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "CREATE TABLE {} ( id INTEGER {id}, {cols} )",
            self.identifier(&self.table)
        )
    }
    fn insert_sql(&self) -> (String, String) {
        let names = self
            .fields
            .iter()
            .map(|(k, _)| self.identifier(k))
            .collect::<Vec<_>>()
            .join(",");
        let params = (1..=self.fields.len())
            .map(|i| {
                if self.driver == "pg" {
                    format!("${i}")
                } else if self.driver == "oracle" {
                    format!(":{i}")
                } else {
                    "?".into()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let prefix = format!(
            "INSERT INTO {} ({names}) VALUES",
            self.identifier(&self.table)
        );
        let sql = format!("{prefix} ({params})");
        (prefix, sql)
    }
    pub fn run(self, args: &[String], out: &mut impl Write) -> io::Result<i32> {
        self.run_with(args[0] == "fromdb", io::stdin().lock(), out)
    }
    pub(crate) fn run_with(
        self,
        query: bool,
        mut input: impl BufRead,
        out: &mut impl Write,
    ) -> io::Result<i32> {
        if query && self.sql.is_none() {
            if let Err(error) = Connection::open(&self.path) {
                eprintln!("sqlite error: {error}");
                return Ok(255);
            }
            eprintln!("Must define --table or --sql");
            crate::help::show(&["fromdb".into(), "--help".into()])?;
            return Ok(1);
        }
        if self.sql.is_none()
            && self.inputs.is_empty()
            && input.fill_buf()?.starts_with(b"\xef\xbb\xbf")
        {
            input.consume(3)
        }
        let name = self.driver.clone();
        let legacy_query = self.path != ":memory:"
            && !self.ts
            && !self.easy
            && name == "sqlite"
            && self.sql.is_some();
        // DBD::SQLite observes ENOENT while creating a new database.
        // On a subsequent open the same invalid query can exit 255.
        let legacy_file = name == "sqlite" && !self.ts && !self.easy && self.path != ":memory:";
        let mut created = false;
        let result = if name != "sqlite" {
            #[cfg(feature = "server-db")]
            {
                self.server(&mut input, out)
            }
            #[cfg(not(feature = "server-db"))]
            {
                Err(io::Error::other("server drivers disabled at build time"))
            }
        } else if let Some(sql) = &self.sql {
            let path = std::path::Path::new(&self.path);
            let missing = legacy_query && !path.exists();
            let result = self.select(sql, |row| self.emit(row, out));
            created = missing && result.is_err() && path.is_file();
            result
        } else if self.easy {
            self.create_file(&mut input, out)
        } else {
            self.insert(&mut input, out)
        };
        if let Err(e) = result {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Err(e);
            }
            if crate::exit_code(&e) == Some(2) {
                eprintln!("recs: input is not valid UTF-8");
                return Ok(2);
            }
            eprintln!("{name} error: {e}");
            // Resolving a missing table or column can also leave
            // ENOENT set in the driver, even for an existing database.
            // A legacy insert that collides with the automatically
            // generated id also fails to find the new table in DBD::SQLite.
            if legacy_file && !legacy_query && e.to_string().starts_with("duplicate column name:") {
                return Ok(2);
            }
            if legacy_query
                && (created
                    || e.to_string().starts_with("no such table:")
                    || e.to_string().starts_with("no such column:"))
            {
                return Ok(2);
            }
            return Ok(255);
        }
        Ok(0)
    }
    pub(crate) fn sqlite_source(self) -> Option<Self> {
        (self.driver == "sqlite" && self.sql.is_some() && !self.debug).then_some(self)
    }
    pub(crate) fn rows(self, emit: &mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<()> {
        self.select(self.sql.as_deref().unwrap(), |mut row| {
            if let Some(k) = &self.filename {
                row.insert(k.clone(), "NONE".into());
            }
            emit(row)
        })
    }
    fn select(&self, sql: &str, mut emit: impl FnMut(Row) -> io::Result<()>) -> io::Result<()> {
        let db = if self.easy {
            Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        } else {
            Connection::open(&self.path)
        }
        .map_err(io::Error::other)?;
        let mut q = db.prepare(sql).map_err(io::Error::other)?;
        let cols = q
            .columns()
            .map(|k| (k.name().to_owned(), k.decl_type() == Some("RECS_JSON TEXT")))
            .collect::<Vec<_>>();
        let mut rows = q.query([]).map_err(io::Error::other)?;
        while let Some(row) = rows.next().map_err(io::Error::other)? {
            let mut values = Row::new();
            for (n, (k, json)) in cols.iter().enumerate() {
                let v = match row.get_ref(n).map_err(io::Error::other)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(i) => i.into(),
                    ValueRef::Real(x) => x.into(),
                    ValueRef::Text(data) if *json => {
                        let wrapped = [b"{\"v\":".as_slice(), data, b"}"].concat();
                        driver(&wrapped)
                            .and_then(|mut m| m.remove("v"))
                            .unwrap_or_else(|| bytes(data))
                    }
                    ValueRef::Text(data) | ValueRef::Blob(data) => bytes(data),
                };
                values.insert(k.clone(), v);
            }
            emit(values)?;
        }
        Ok(())
    }
    pub(crate) fn sqlite_sink(self) -> Option<Self> {
        (self.driver == "sqlite" && self.sql.is_none() && !self.debug && self.inputs.is_empty())
            .then_some(self)
    }
    pub(crate) fn store(
        self,
        produce: impl FnOnce(&mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<i32>,
    ) -> io::Result<i32> {
        if self.easy {
            self.create_rows(&mut io::sink(), produce)
        } else {
            self.insert_rows(&mut io::sink(), produce)
        }
    }
    fn insert(mut self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<()> {
        let mut paths = std::mem::take(&mut self.inputs);
        self.insert_rows(out, |emit| {
            if paths.is_empty() {
                paths.push("-".into());
            }
            for path in paths {
                let mut file;
                let reader: &mut dyn BufRead = if path == "-" {
                    &mut *input
                } else {
                    match std::fs::File::open(&path) {
                        Ok(f) => {
                            file = io::BufReader::new(f);
                            &mut file
                        }
                        Err(e) => {
                            crate::files::cannot_open(&path, e);
                            continue;
                        }
                    }
                };
                for line in reader.split(10) {
                    let row = input_row(&line?, "SQLite")?;
                    emit(row)?;
                }
            }
            Ok(0)
        })
        .map(|_| ())
    }
    fn insert_rows(
        mut self,
        out: &mut impl Write,
        produce: impl FnOnce(&mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<i32>,
    ) -> io::Result<i32> {
        let mut db = Connection::open(&self.path).map_err(io::Error::other)?;
        let tx = db.transaction().map_err(io::Error::other)?;
        if self.drop_table {
            let drop = format!("DROP TABLE {}", quote(&self.table));
            self.trace(out, &drop)?;
            tx.execute(&format!("DROP TABLE IF EXISTS {}", quote(&self.table)), [])
                .map_err(io::Error::other)?;
        }
        let mut insert = None;
        let code = produce(&mut |row| {
            if insert.is_none() {
                self.infer(&row);
                let create = self.create_sql();
                self.trace(out, &create)?;
                tx.execute(
                    &create.replacen("CREATE TABLE", "CREATE TABLE IF NOT EXISTS", 1),
                    [],
                )
                .map_err(io::Error::other)?;
                let (prefix, sql) = self.insert_sql();
                insert = Some((prefix, tx.prepare(&sql).map_err(io::Error::other)?));
            }
            let (prefix, stmt) = insert.as_mut().unwrap();
            let values = self.values(&row)?;
            self.trace_insert(out, prefix, &values)?;
            stmt.execute(params_from_iter(values))
                .map_err(io::Error::other)?;
            Ok(())
        })?;
        drop(insert);
        if code == 0 {
            tx.commit().map_err(io::Error::other)?;
        }
        Ok(code)
    }

    // The path shorthand preserves the caller's id and never adds a
    // synthetic key. SQLite's no-affinity columns keep numbers and strings
    // distinct. Mark structured values so fromdb can decode them losslessly.
    fn create_file(self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<()> {
        self.create_rows(out, |emit| {
            for line in input.split(10) {
                emit(input_row(&line?, "SQLite")?)?;
            }
            Ok(0)
        })
        .map(|_| ())
    }
    fn create_rows(
        mut self,
        out: &mut impl Write,
        produce: impl FnOnce(&mut dyn FnMut(Row) -> io::Result<()>) -> io::Result<i32>,
    ) -> io::Result<i32> {
        let mut db = Connection::open(&self.path).map_err(io::Error::other)?;
        let tx = db.transaction().map_err(io::Error::other)?;
        let table = quote(&self.table);
        if self.drop_table {
            tx.execute(&format!("DROP TABLE IF EXISTS {table}"), [])
                .map_err(io::Error::other)?;
        }
        let introspect = "SELECT name,type FROM pragma_table_info(?) ORDER BY cid";
        let mut known = tx
            .prepare(introspect)
            .map_err(io::Error::other)?
            .query_map([&self.table], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(io::Error::other)?
            .collect::<Result<std::collections::BTreeMap<_, _>, _>>()
            .map_err(io::Error::other)?;
        let infer = self.fields.is_empty();
        let mut stmt = None;
        let code = produce(&mut |row| {
            if infer {
                for (k, v) in &row {
                    if !self.fields.iter().any(|(name, _)| name == k) {
                        let kind = known.get(k).cloned().unwrap_or_else(|| match v {
                            Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
                                "RECS_JSON TEXT".into()
                            }
                            _ => String::new(),
                        });
                        self.fields.push((k.clone(), kind));
                        stmt = None;
                    }
                }
            }
            if stmt.is_none() {
                if self.fields.is_empty() && known.is_empty() {
                    return Err(io::Error::other(
                        "cannot infer columns from an empty object, specify -k",
                    ));
                }
                for (k, t) in &self.fields {
                    if known.contains_key(k) {
                        continue;
                    }
                    if k.is_empty() || k.contains('\0') {
                        return Err(io::Error::other("invalid SQLite column name"));
                    }
                    let col = quote(k);
                    let sql = if known.is_empty() {
                        format!("CREATE TABLE {table} ({col} {t})")
                    } else {
                        format!("ALTER TABLE {table} ADD COLUMN {col} {t}")
                    };
                    self.trace(out, &sql)?;
                    tx.execute(&sql, []).map_err(io::Error::other)?;
                    known.insert(k.clone(), t.clone());
                }
                let sql = if self.fields.is_empty() {
                    format!("INSERT INTO {table} DEFAULT VALUES")
                } else {
                    self.insert_sql().1
                };
                self.trace(out, &sql)?;
                stmt = Some(tx.prepare(&sql).map_err(io::Error::other)?);
            }
            let values = self.fields.iter().map(|(k, _)| {
                let cell = if infer {
                    row.get(k)
                } else {
                    crate::expr::lookup(&row, k)
                };
                match cell.unwrap_or(&Value::Null) {
                    Value::Null => SqlValue::Null,
                    v if known[k] == "RECS_JSON TEXT" => SqlValue::Text(v.to_string()),
                    Value::Number(Number::Int(i)) => i64::try_from(*i)
                        .map(SqlValue::Integer)
                        .unwrap_or_else(|_| SqlValue::Text(i.to_string())),
                    Value::Compared(i) | Value::ExactKey(i) => i64::try_from(*i)
                        .map(SqlValue::Integer)
                        .unwrap_or_else(|_| SqlValue::Text(i.to_string())),
                    Value::Number(n) => SqlValue::Real(n.float()),
                    Value::Literal(pair) => {
                        match pair.0.integral().and_then(|i| i64::try_from(i).ok()) {
                            Some(i) => SqlValue::Integer(i),
                            None if pair.1.is_empty() => SqlValue::Real(pair.0.float()),
                            None => SqlValue::Text(pair.1.clone()),
                        }
                    }
                    Value::String(s) => SqlValue::Text(s.clone()),
                    Value::Bool(b) | Value::Comparison(b) => SqlValue::Integer(i64::from(*b)),
                    v => SqlValue::Text(v.to_string()),
                }
            });
            stmt.as_mut()
                .unwrap()
                .execute(params_from_iter(values))
                .map_err(io::Error::other)?;
            Ok(())
        })?;
        drop(stmt);
        if code == 0 {
            tx.commit().map_err(io::Error::other)?;
        }
        Ok(code)
    }
}

#[test]
fn sqlite_input_switches() {
    // An option is read wherever it stands before the first input file.
    // Perl 4.0.25 stopped at --dbfile and took the rest for file names.
    let args = ["todb", "--dbfile", "x.db", "--table", "t", "--drop", "in"].map(str::to_owned);
    let db = Database::parse(&args, false).unwrap();
    assert_eq!(db.inputs, ["in"]);
    assert_eq!(db.table, "t");
    assert!(db.drop_table);
    let args = ["todb", "--bogus", "--drop"].map(str::to_owned);
    assert!(Database::parse(&args, false).is_none());
    assert!(Database::parse(&args, true).is_none());
}

// Exercise constructor and SQL builder assertions without opening a socket.
// The live insert and query tests use private, disposable server containers.
#[test]
fn typescript_db_plans() {
    let mut n = 0;
    for item in include_str!("../tests/ts.jsonl").lines() {
        let test: serde_json::Value = serde_json::from_str(item).unwrap();
        let name = test["name"].as_str().unwrap();
        for case in test["runs"].as_array().unwrap() {
            let args: Vec<String> = serde_json::from_value(case["args"].clone()).unwrap();
            if !matches!(args[0].as_str(), "todb" | "fromdb") {
                continue;
            }
            if !args.iter().any(|a| a == "--type")
                && (case.get("finished").is_some() || case.get("error").is_some())
            {
                continue;
            }
            n += 1;
            let plan = Database::parse(&args, true);
            if case.get("error").is_some() {
                assert!(plan.is_none(), "{name}");
                continue;
            }
            let mut db = plan.unwrap_or_else(|| panic!("{name}"));
            match name {
                "wantsInput returns false" => assert!(db.sql.is_some()),
                "defaults to sqlite when no --type specified" => assert_eq!(db.driver, "sqlite"),
                "sqlite defaults dbfile to :memory:" => assert_eq!(db.path, ":memory:"),
                "unsupported db type throws on finish" => assert!(Database::parse(
                    &["todb", "--type", "oracle"].map(str::to_owned),
                    true
                )
                .is_none()),
                "--type pg sets dbType to pg"
                | "--type postgres normalizes to pg"
                | "--dbname is alias for --db" => {
                    assert_eq!(db.driver, "pg");
                    assert_eq!(db.database, "testdb");
                }
                "--type mysql accepts required options" => {
                    assert_eq!(db.driver, "mysql");
                    assert_eq!(db.database, "testdb");
                    assert_eq!(db.host, "localhost");
                }
                "parses all connection options" => {
                    assert_eq!(db.driver, "pg");
                    assert_eq!(db.host, "db.example.com");
                    assert_eq!(db.port, Some(5432));
                    assert_eq!(db.user, "admin");
                    assert_eq!(db.database, "mydb");
                    assert_eq!(db.table, "users");
                    assert!(!db.password.is_empty());
                }
                "pg uses GENERATED ALWAYS AS IDENTITY in CREATE TABLE"
                | "mysql uses AUTO_INCREMENT in CREATE TABLE" => {
                    let sql = db.create_sql();
                    assert!(!sql.contains("AUTOINCREMENT"));
                    assert!(sql.contains(if name.starts_with("pg") {
                        "GENERATED ALWAYS AS IDENTITY"
                    } else {
                        "AUTO_INCREMENT"
                    }));
                }
                "buildInsertSql generates correct SQL" => {
                    let (prefix, sql) = db.insert_sql();
                    let row = driver(br#"{"name":"Alice","age":30}"#).unwrap();
                    assert!(sql.contains("($1,$2)"));
                    db.debug = true;
                    let mut out = vec![];
                    db.trace_insert(&mut out, &prefix, &db.values(&row).unwrap())
                        .unwrap();
                    let text = String::from_utf8(out).unwrap();
                    for term in [
                        "INSERT INTO \"recs\"",
                        "\"name\"",
                        "\"age\"",
                        "'Alice'",
                        "'30'",
                    ] {
                        assert!(text.contains(term))
                    }
                }
                "pg buffers records for async flush" | "mysql buffers records for async flush" => {
                    // The Rust engine binds one row at a time. Check the same
                    // pending values without requiring a whole-stream buffer.
                    let rows: Vec<_> = case["input"]
                        .as_str()
                        .unwrap()
                        .lines()
                        .map(|line| {
                            let row = driver(line.as_bytes()).unwrap();
                            db.infer(&row);
                            db.values(&row).unwrap()
                        })
                        .collect();
                    assert_eq!(rows.len(), if name.starts_with("pg") { 2 } else { 1 });
                    assert_eq!(rows[0], ["Alice"]);
                    if rows.len() == 2 {
                        assert_eq!(rows[1], ["Bob"])
                    }
                }
                _ => panic!("unmapped db fixture: {name}"),
            }
        }
    }
    assert_eq!(n, 22);
}
