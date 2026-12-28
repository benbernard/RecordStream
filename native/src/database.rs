//! SQLite operations. Other DBI drivers and database-specific SQL options
//! are left to the compatibility runtime before opening a connection.
use crate::value::{Row, Value};
use crate::{
    expr::{key, scalar},
    json::driver,
};
use rusqlite::{params_from_iter, types::ValueRef, Connection};
use std::io::{self, BufRead, Write};

pub struct Database {
    path: String,
    sql: Option<String>,
    table: String,
    fields: Vec<(String, String)>,
    drop_table: bool,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl Database {
    pub fn parse(args: &[String]) -> Option<Self> {
        let insert = match args[0].as_str() {
            "fromdb" => false,
            "todb" => true,
            _ => return None,
        };
        let mut table = None;
        let mut sql = None;
        let mut fields = vec![];
        let mut drop_table = false;
        let mut path = None;
        let mut db_options = false;
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--dbfile" => {
                    db_options = true;
                    path = Some(it.next()?.clone())
                }
                "--type" if it.next()? == "sqlite" => db_options = true,
                "--sql" if !insert && !db_options => sql = Some(it.next()?.clone()),
                "--table" if !db_options => table = Some(it.next()?.clone()),
                "--drop" if insert && !db_options => drop_table = true,
                "-k" | "--key" | "-f" | "--fields" if insert && !db_options => {
                    for field in it.next()?.split(',') {
                        let (name, kind) = field.split_once('=').unwrap_or((field, ""));
                        if !key(name)
                            || !matches!(
                                kind.to_ascii_uppercase().as_str(),
                                "" | "TEXT"
                                    | "REAL"
                                    | "INTEGER"
                                    | "BLOB"
                                    | "NUMERIC"
                                    | "VARCHAR(255)"
                            )
                        {
                            return None;
                        }
                        fields.push((name.into(), kind.into()));
                    }
                }
                _ => return None,
            }
        }
        if !insert && sql.is_none() && table.is_none() {
            return None;
        }
        let table = table.unwrap_or_else(|| "recs".into());
        if !insert && !key(&table) {
            return None;
        }
        if !insert && sql.is_none() {
            sql = Some(format!("SELECT * FROM {}", quote(&table)));
        }
        if sql
            .as_ref()
            .is_some_and(|q| !q.trim_start().to_ascii_lowercase().starts_with("select "))
        {
            return None;
        }
        Some(Self {
            path: path.unwrap_or_else(|| "testDb".into()),
            table,
            fields,
            drop_table,
            sql,
        })
    }

    pub fn run(self, _args: &[String], out: &mut impl Write) -> io::Result<i32> {
        let result = if let Some(sql) = &self.sql {
            self.select(sql, out)
        } else {
            let mut input = io::stdin().lock();
            if input.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
                input.consume(3);
            }
            self.insert(&mut input)
        };
        if let Err(e) = result {
            eprintln!("SQLite error: {e}");
            return Ok(255);
        }
        Ok(0)
    }
    fn select(&self, sql: &str, out: &mut impl Write) -> io::Result<()> {
        let db = Connection::open(&self.path).map_err(io::Error::other)?;
        let mut q = db.prepare(sql).map_err(io::Error::other)?;
        if !q.readonly() {
            return Err(io::Error::other("expected a read-only query"));
        }
        let cols = q.column_names().map(|k| k.to_string()).collect::<Vec<_>>();
        let mut rows = q.query([]).map_err(io::Error::other)?;
        while let Some(row) = rows.next().map_err(io::Error::other)? {
            let mut values = Row::new();
            for (n, k) in cols.iter().enumerate() {
                let v = match row.get_ref(n).map_err(io::Error::other)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(i) => i.into(),
                    ValueRef::Real(x) => x.into(),
                    ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
                        match std::str::from_utf8(bytes) {
                            Ok(s) => s.into(),
                            Err(_) => bytes
                                .iter()
                                .copied()
                                .map(char::from)
                                .collect::<String>()
                                .into(),
                        }
                    }
                };
                values.insert(k.clone(), v);
            }
            crate::value::write_row(out, &values)?;
            out.write_all(b"\n")?;
        }

        Ok(())
    }
    fn insert(mut self, input: &mut dyn BufRead) -> io::Result<()> {
        let mut connection = Connection::open(&self.path).map_err(io::Error::other)?;
        let db = connection.transaction().map_err(io::Error::other)?;
        let table = quote(&self.table);
        if self.drop_table {
            db.execute(&format!("DROP TABLE IF EXISTS {table}"), [])
                .map_err(io::Error::other)?;
        }
        let mut insert = None;
        for line in input.split(10) {
            let line = line?;
            let row =
                driver(&line).ok_or_else(|| io::Error::other("invalid JSON row for SQLite"))?;
            if insert.is_none() {
                if self.fields.is_empty() {
                    self.fields
                        .extend(row.keys().map(|k| (k.clone(), String::new())));
                }
                let mut create = format!(
                    "CREATE TABLE IF NOT EXISTS {table} (id INTEGER PRIMARY KEY AUTOINCREMENT"
                );
                for (k, kind) in &self.fields {
                    let kind = if kind.is_empty() {
                        "VARCHAR(255)"
                    } else {
                        kind
                    };
                    create.push_str(&format!(", {} {kind}", quote(k)));
                }
                create.push(')');
                db.execute(&create, []).map_err(io::Error::other)?;
                let names = self
                    .fields
                    .iter()
                    .map(|(k, _)| quote(k))
                    .collect::<Vec<_>>()
                    .join(",");
                let params = vec!["?"; self.fields.len()].join(",");
                insert = Some(
                    db.prepare(&format!("INSERT INTO {table} ({names}) VALUES ({params})"))
                        .map_err(io::Error::other)?,
                );
            }
            let values = self
                .fields
                .iter()
                .map(|(k, kind)| {
                    let value = scalar(crate::expr::lookup(&row, k).unwrap_or(&Value::Null))
                        .ok_or_else(|| io::Error::other("SQLite requires scalar values"))?;
                    Ok(if kind.is_empty() {
                        value.chars().take(255).collect()
                    } else {
                        value
                    })
                })
                .collect::<io::Result<Vec<String>>>()?;
            insert
                .as_mut()
                .unwrap()
                .execute(params_from_iter(values))
                .map_err(io::Error::other)?;
        }
        drop(insert);
        db.commit().map_err(io::Error::other)
    }
}
