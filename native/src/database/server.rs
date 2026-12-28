//! Server drivers. Bind values separately from the SQL statement. Connection
//! and query errors omit driver-provided strings, which can include secrets.
use super::{bytes, driver, Database, Row, Value};
use futures_util::TryStreamExt;
use mysql::prelude::Queryable;
use std::{
    env,
    io::{self, BufRead, Write},
    time::Duration,
};
use tokio_postgres::{
    types::{Format, IsNull, ToSql, Type},
    SimpleQueryMessage,
};

fn failed<E>(operation: &'static str) -> impl FnOnce(E) -> io::Error {
    move |_| io::Error::other(operation)
}

fn number(s: &str, integer: bool) -> Value {
    if integer {
        if let Ok(v) = s.parse::<i128>() {
            if let Some(n) = crate::value::Number::integer(v) {
                return n.into();
            }
        }
    }
    s.parse::<f64>().map_or_else(|_| s.into(), Value::from)
}
fn pg_value(value: Option<&str>, kind: &Type) -> Value {
    let Some(text) = value else {
        return Value::Null;
    };
    match *kind {
        Type::BOOL => i64::from(text == "t").into(),
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => number(text, true),
        Type::FLOAT4 | Type::FLOAT8 => number(text, false),
        Type::BYTEA if text.starts_with("\\x") => {
            let raw = text.as_bytes()[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u8::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok())
                .collect::<Option<Vec<_>>>();
            raw.map_or_else(|| text.into(), |v| bytes(&v))
        }
        _ => text.into(),
    }
}

fn mysql_value(value: &mysql::Value, kind: mysql::consts::ColumnType) -> Value {
    use mysql::consts::ColumnType::*;
    use mysql::Value as M;
    match value {
        M::NULL => Value::Null,
        M::Bytes(raw) => match kind {
            MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG
            | MYSQL_TYPE_INT24 | MYSQL_TYPE_YEAR => number(&String::from_utf8_lossy(raw), true),
            MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => number(&String::from_utf8_lossy(raw), false),
            _ => bytes(raw),
        },
        M::Int(i) => (*i).into(),
        M::UInt(i) => (*i).into(),
        M::Float(x) => f64::from(*x).into(),
        M::Double(x) => (*x).into(),
        _ => value.as_sql(false).trim_matches('\'').into(),
    }
}

// PostgreSQL can parse text directly as the target column type. This matches
// the implicit conversion of the quoted DBI value without interpolating SQL.
struct Text<'a>(&'a str);
impl std::fmt::Debug for Text<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<bound parameter>")
    }
}
impl ToSql for Text<'_> {
    fn to_sql(
        &self,
        _: &Type,
        out: &mut bytes::BytesMut,
    ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        out.extend_from_slice(self.0.as_bytes());
        Ok(IsNull::No)
    }
    fn accepts(_: &Type) -> bool {
        true
    }
    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }
    tokio_postgres::types::to_sql_checked!();
}

// libpq matches the first host:port:database:user entry. Ignore insecure
// files on Unix, unescape quoted separators and do not echo file contents.
fn pgpass(host: &str, port: u16, db: &str, user: &str) -> Option<String> {
    use std::path::PathBuf;
    let file = env::var_os("PGPASSFILE").map(PathBuf::from).or_else(|| {
        #[cfg(windows)]
        {
            Some(PathBuf::from(env::var_os("APPDATA")?).join("postgresql/pgpass.conf"))
        }
        #[cfg(not(windows))]
        {
            Some(PathBuf::from(env::var_os("HOME")?).join(".pgpass"))
        }
    })?;
    let meta = std::fs::metadata(&file).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    let port = port.to_string();
    let host = if host.starts_with('/') {
        "localhost"
    } else {
        host
    };
    for line in std::fs::read_to_string(file).ok()?.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = vec![String::new()];
        let mut chars = line.chars();
        while let Some(mut c) = chars.next() {
            if c == ':' && fields.len() < 5 {
                fields.push(String::new());
                continue;
            }
            if c == '\\' {
                c = chars.next().unwrap_or(c)
            }
            fields.last_mut().unwrap().push(c);
        }
        if fields.len() == 5
            && fields
                .iter()
                .zip([host, &port, db, user])
                .all(|(a, b)| a == "*" || a == b)
        {
            return fields.pop();
        }
    }
    None
}

impl Database {
    pub(super) fn server(
        mut self,
        input: &mut dyn BufRead,
        out: &mut impl Write,
    ) -> io::Result<()> {
        if self.driver == "oracle" {
            return self.oracle(input, out);
        }
        let pg = self.driver == "pg";
        if self.database.is_empty() {
            return Err(io::Error::other(if pg {
                "Must define db for type pg"
            } else {
                "Must define dbname for type mysql"
            }));
        }
        if self.host.is_empty() && !pg {
            return Err(io::Error::other("Must define host for type mysql"));
        }
        if let Some((name, port)) = self.host.split_once(";port=") {
            self.port = Some(port.parse().map_err(failed("invalid database port"))?);
            self.host = name.to_owned();
        }
        if pg {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(self.postgres(input, out))
        } else {
            self.mysql(input, out)
        }
    }
    fn drop_sql(&self, out: &mut impl Write) -> io::Result<String> {
        let table = self.identifier(&self.table);
        self.trace(out, &format!("DROP TABLE {table}"))?;
        Ok(format!("DROP TABLE IF EXISTS {table}"))
    }
    fn schema_sql(&self, out: &mut impl Write) -> io::Result<String> {
        let sql = self.create_sql();
        self.trace(out, &sql)?;
        Ok(sql.replacen("CREATE TABLE", "CREATE TABLE IF NOT EXISTS", 1))
    }
    async fn postgres(mut self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<()> {
        use tokio_postgres::{config::SslMode, Config};
        let mut cfg = Config::new();
        if self.host.is_empty() {
            self.host = env::var("PGHOST").unwrap_or_else(|_| {
                if cfg!(unix) {
                    "/var/run/postgresql".into()
                } else {
                    "localhost".into()
                }
            });
        }
        if self.user.is_empty() {
            self.user = env::var("PGUSER")
                .or_else(|_| env::var("USER"))
                .unwrap_or_default()
        }
        if self.password.is_empty() {
            self.password = env::var("PGPASSWORD").unwrap_or_default()
        }
        let port = self
            .port
            .or_else(|| env::var("PGPORT").ok()?.parse().ok())
            .unwrap_or(5432);
        if self.password.is_empty() {
            self.password = pgpass(&self.host, port, &self.database, &self.user).unwrap_or_default()
        }
        cfg.user(&self.user)
            .dbname(&self.database)
            .host(&self.host)
            .port(port)
            .connect_timeout(Duration::from_secs(10));
        if !self.password.is_empty() {
            cfg.password(&self.password);
        }
        cfg.ssl_mode(match env::var("PGSSLMODE").as_deref() {
            Ok("disable") => SslMode::Disable,
            Ok("require" | "verify-full" | "verify-ca") => SslMode::Require,
            _ => SslMode::Prefer,
        });
        let tls = tokio_postgres_rustls::MakeRustlsConnect::with_webpki_roots();
        let (conn, link) = cfg
            .connect(tls)
            .await
            .map_err(failed("PostgreSQL connection failed"))?;
        let _connection = tokio::spawn(link);
        if let Some(query) = &self.sql {
            // Server metadata plus the text protocol avoids loss of decimal
            // precision or a timezone conversion for dates and timestamps.
            let metadata = conn
                .prepare(query)
                .await
                .map_err(failed("PostgreSQL query preparation failed"))?;
            let stream = conn
                .simple_query_raw(query)
                .await
                .map_err(failed("PostgreSQL query failed"))?;
            futures_util::pin_mut!(stream);
            while let Some(msg) = stream
                .try_next()
                .await
                .map_err(failed("PostgreSQL row read failed"))?
            {
                if let SimpleQueryMessage::Row(row) = msg {
                    let mut values = Row::new();
                    for (i, col) in metadata.columns().iter().enumerate() {
                        values.insert(
                            col.name().into(),
                            pg_value(
                                row.try_get(i)
                                    .map_err(failed("invalid PostgreSQL column"))?,
                                col.type_(),
                            ),
                        );
                    }
                    self.emit(values, out)?;
                }
            }
            return Ok(());
        }
        if self.drop_table {
            conn.batch_execute(&self.drop_sql(out)?)
                .await
                .map_err(failed("PostgreSQL drop failed"))?;
        }
        let mut insert = None;
        for line in input.split(10) {
            let row = driver(&line?)
                .ok_or_else(|| io::Error::other("invalid JSON row for PostgreSQL"))?;
            if insert.is_none() {
                self.infer(&row);
                conn.batch_execute(&self.schema_sql(out)?)
                    .await
                    .map_err(failed("PostgreSQL table creation failed"))?;
                let (prefix, sql) = self.insert_sql();
                insert = Some((
                    prefix,
                    conn.prepare(&sql)
                        .await
                        .map_err(failed("PostgreSQL insert preparation failed"))?,
                ));
            }
            let values = self.values(&row)?;
            let (prefix, stmt) = insert.as_ref().unwrap();
            self.trace_insert(out, prefix, &values)?;
            let bound: Vec<_> = values.iter().map(|v| Text(v)).collect();
            let params: Vec<_> = bound.iter().map(|v| v as &(dyn ToSql + Sync)).collect();
            conn.execute(stmt, &params)
                .await
                .map_err(failed("PostgreSQL insert failed"))?;
        }
        Ok(())
    }
    fn mysql(mut self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<()> {
        let port = self
            .port
            .or_else(|| env::var("MYSQL_TCP_PORT").ok()?.parse().ok())
            .unwrap_or(3306);
        if self.password.is_empty() {
            self.password = env::var("MYSQL_PWD").unwrap_or_default()
        }
        let mut opts = mysql::OptsBuilder::new()
            .ip_or_hostname(Some(&self.host))
            .db_name(Some(&self.database))
            .tcp_port(port)
            .user(Some(&self.user))
            .pass(Some(&self.password))
            .prefer_socket(false)
            .tcp_connect_timeout(Some(Duration::from_secs(10)));
        if env::var("MYSQL_SSL_MODE")
            .is_ok_and(|v| matches!(v.as_str(), "REQUIRED" | "VERIFY_CA" | "VERIFY_IDENTITY"))
        {
            opts = opts.ssl_opts(Some(mysql::SslOpts::default()))
        }
        let mut conn = mysql::Conn::new(opts).map_err(failed("MySQL connection failed"))?;
        if let Some(sql) = &self.sql {
            let rows = conn.query_iter(sql).map_err(failed("MySQL query failed"))?;
            for item in rows {
                let row = item.map_err(failed("MySQL row read failed"))?;
                let mut values = Row::new();
                for (i, col) in row.columns_ref().iter().enumerate() {
                    values.insert(
                        col.name_str().into_owned(),
                        mysql_value(&row[i], col.column_type()),
                    );
                }
                self.emit(values, out)?;
            }
            return Ok(());
        }
        if self.drop_table {
            conn.query_drop(self.drop_sql(out)?)
                .map_err(failed("MySQL drop failed"))?
        }
        let mut insert = None;
        for line in input.split(10) {
            let row =
                driver(&line?).ok_or_else(|| io::Error::other("invalid JSON row for MySQL"))?;
            if insert.is_none() {
                self.infer(&row);
                conn.query_drop(self.schema_sql(out)?)
                    .map_err(failed("MySQL table creation failed"))?;
                let (prefix, sql) = self.insert_sql();
                insert = Some((
                    prefix,
                    conn.prep(&sql)
                        .map_err(failed("MySQL insert preparation failed"))?,
                ));
            }
            let values = self.values(&row)?;
            let (prefix, stmt) = insert.as_ref().unwrap();
            self.trace_insert(out, prefix, &values)?;
            conn.exec_drop(stmt, values)
                .map_err(failed("MySQL insert failed"))?;
        }
        Ok(())
    }
}

// ODPI-C is linked into recs. It loads an installed OCI library only for
// --type oracle. Do not include descriptors or driver messages in diagnostics.
impl Database {
    fn oracle(mut self, input: &mut dyn BufRead, out: &mut impl Write) -> io::Result<()> {
        use oracle::sql_type::{OracleType, ToSql};
        if self.database.is_empty() {
            return Err(io::Error::other("Must define db for type oracle"));
        }
        let db = oracle::Connection::connect(&self.user, &self.password, &self.database)
            .map_err(failed("Oracle connection failed (requires Oracle Client)"))?;
        if let Some(sql) = &self.sql {
            let rows = db.query(sql, &[]).map_err(failed("Oracle query failed"))?;
            for row in rows {
                let row = row.map_err(failed("Oracle fetch failed"))?;
                let mut values = Row::new();
                for (i, col) in row.column_info().iter().enumerate() {
                    let err = failed("Oracle value conversion failed");
                    let value = match col.oracle_type() {
                        OracleType::BLOB | OracleType::Raw(_) | OracleType::LongRaw => row
                            .get::<_, Option<Vec<u8>>>(i)
                            .map_err(err)?
                            .as_deref()
                            .map_or(Value::Null, bytes),
                        kind => {
                            row.get::<_, Option<String>>(i)
                                .map_err(err)?
                                .map_or(Value::Null, |s| match kind {
                                    OracleType::Number(..) => number(&s, true),
                                    OracleType::BinaryFloat
                                    | OracleType::BinaryDouble
                                    | OracleType::Float(_) => number(&s, false),
                                    _ => s.into(),
                                })
                        }
                    };
                    values.insert(col.name().into(), value);
                }
                self.emit(values, out)?;
            }
            return Ok(());
        }
        if self.drop_table {
            let sql = format!("DROP TABLE {}", self.identifier(&self.table));
            self.trace(out, &sql)?;
            match db.execute(&sql, &[]) {
                Err(e) if e.oci_code() != Some(942) => {
                    return Err(io::Error::other("Oracle drop failed"))
                }
                _ => (),
            }
        }
        let mut insert = None;
        for line in input.split(10) {
            let row =
                driver(&line?).ok_or_else(|| io::Error::other("invalid JSON row for Oracle"))?;
            if insert.is_none() {
                self.infer(&row);
                let create = self.create_sql();
                self.trace(out, &create)?;
                match db.execute(&create, &[]) {
                    Err(e) if e.oci_code() != Some(955) => {
                        return Err(io::Error::other("Oracle table creation failed"))
                    }
                    _ => (),
                }
                let (prefix, sql) = self.insert_sql();
                let statement = db
                    .statement(&sql)
                    .build()
                    .map_err(failed("Oracle insert preparation failed"))?;
                insert = Some((prefix, statement));
            }
            let (prefix, statement) = insert.as_mut().unwrap();
            let values = self.values(&row)?;
            self.trace_insert(out, prefix, &values)?;
            let params = values.iter().map(|s| s as &dyn ToSql).collect::<Vec<_>>();
            statement
                .execute(&params)
                .map_err(failed("Oracle insert failed"))?;
        }
        db.commit().map_err(failed("Oracle transaction failed"))
    }
}

#[test]
fn oracle_plan() {
    let args = "todb --type oracle --db sample --table row_data --key x=NUMBER,y"
        .split_whitespace()
        .map(String::from)
        .collect::<Vec<_>>();
    let plan = Database::parse(&args, false).unwrap();
    assert_eq!(plan.driver, "oracle");
    assert_eq!(plan.database, "sample");
    assert_eq!(
        plan.insert_sql().1,
        "INSERT INTO \"row_data\" (\"x\",\"y\") VALUES (:1,:2)"
    );
    assert!(plan
        .create_sql()
        .contains("GENERATED BY DEFAULT AS IDENTITY"));
}
