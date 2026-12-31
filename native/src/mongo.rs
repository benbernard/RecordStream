//! Stream one query cursor. Use the official driver for authentication,
//! server selection and BSON. URI or query text never goes into diagnostics.
use mongodb::{
    bson::{Bson, Document},
    options::{ClientOptions, Credential},
    sync::Client,
};
use std::io::{self, Write};

pub struct Query {
    uri: String,
    user: Option<String>,
    password: Option<String>,
    database: String,
    collection: String,
    filter: Document,
    filename: bool,
}
impl Query {
    pub fn parse(args: &[String]) -> Option<Self> {
        let (mut host, mut user, mut password, mut db, mut collection, mut filter) =
            (None, None, None, None, None, None);
        let mut filename = false;
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let (k, v) = if let Some(pair) = a.split_once('=') {
                pair
            } else {
                (a.as_str(), it.next()?.as_str())
            };
            match k {
                "--filename-key" | "--fk" => filename = true,
                "--host" => host = Some(v),
                "--user" => user = Some(v.into()),
                "--pass" | "--password" => password = Some(v.into()),
                "--name" | "--dbname" => db = Some(v.into()),
                "--collection" => collection = Some(v.into()),
                "--query" => filter = Some(parse_query(v)?),
                _ => return None,
            }
        }
        let host = host?;
        let uri = if host.contains("://") {
            host.to_owned()
        } else {
            format!("mongodb://{host}")
        };
        Some(Self {
            uri,
            user,
            password,
            database: db?,
            collection: collection?,
            filter: filter?,
            filename,
        })
    }
    pub fn run(self, out: &mut impl Write) -> io::Result<i32> {
        self.records(|row| {
            serde_json::to_writer(&mut *out, &row)?;
            out.write_all(b"\n")
        })
    }
    pub(crate) fn records(
        self,
        send: impl FnMut(serde_json::Value) -> io::Result<()>,
    ) -> io::Result<i32> {
        let mut opts = ClientOptions::parse(&self.uri)
            .run()
            .map_err(|_| io::Error::other("invalid MongoDB URI"))?;
        if self.user.is_some() || self.password.is_some() {
            let cred = opts.credential.get_or_insert_with(Credential::default);
            if self.user.is_some() {
                cred.username = self.user;
            }
            if self.password.is_some() {
                cred.password = self.password;
            }
        }
        let client =
            Client::with_options(opts).map_err(|_| io::Error::other("invalid MongoDB options"))?;
        let coll = client
            .database(&self.database)
            .collection::<Document>(&self.collection);
        let cursor = coll
            .find(self.filter)
            .run()
            .map_err(|_| io::Error::other("MongoDB query failed"))?;
        // Perl passes an unblessed hash to the output layer and fails on
        // the first record when filename injection is requested.
        if self.filename {
            if cursor.into_iter().next().is_some() {
                eprintln!("Can't call method \"guess_key_from_spec\" on unblessed reference");
                return Ok(255);
            }
        } else {
            each(cursor, send)?;
        }
        Ok(0)
    }
}
fn parse_query(s: &str) -> Option<Document> {
    match query_value(json5::from_str(s).ok()?)? {
        Bson::Document(query) => Some(query),
        _ => None,
    }
}
// A serializer would send each number as an internal one-field document.
fn query_value(value: serde_json::Value) -> Option<Bson> {
    use serde_json::Value;
    Some(match value {
        Value::Null => Bson::Null,
        Value::Bool(b) => Bson::Boolean(b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Bson::Int64(i),
            None => Bson::Double(n.as_f64()?),
        },
        Value::String(s) => Bson::String(s),
        Value::Array(items) => Bson::Array(
            items
                .into_iter()
                .map(query_value)
                .collect::<Option<Vec<_>>>()?,
        ),
        Value::Object(fields) => {
            let mut query = Document::new();
            for (name, field) in fields {
                query.insert(name, query_value(field)?);
            }
            Bson::Document(query)
        }
    })
}
#[cfg(test)]
fn write_rows(
    rows: impl IntoIterator<Item = mongodb::error::Result<Document>>,
    out: &mut impl Write,
) -> io::Result<()> {
    each(rows, |row| {
        serde_json::to_writer(&mut *out, &row)?;
        out.write_all(b"\n")
    })
}
fn each(
    rows: impl IntoIterator<Item = mongodb::error::Result<Document>>,
    mut send: impl FnMut(serde_json::Value) -> io::Result<()>,
) -> io::Result<()> {
    for row in rows {
        let doc = row.map_err(|_| io::Error::other("MongoDB cursor failed"))?;
        let mut value = Bson::Document(doc).into_relaxed_extjson();
        value.sort_all_objects();
        send(value)?;
    }
    Ok(())
}

#[test]
fn mock_cursor() {
    use mongodb::bson::doc;
    let args = [
        "--host",
        "localhost",
        "--name",
        "my_db",
        "--collection",
        "zip",
        "--query",
        "{x:'abc',}",
    ]
    .map(str::to_owned);
    let q = Query::parse(&args).unwrap();
    assert_eq!(q.filter, doc! {"x":"abc"});
    for flag in ["--password", "--pass"] {
        let mut auth = args.to_vec();
        let dummy = "x".repeat(12);
        auth.extend(["--user", "test", flag, &dummy].map(str::to_owned));
        let parsed = Query::parse(&auth).unwrap();
        assert!(parsed.user.as_deref() == Some("test"));
        assert!(parsed.password.as_deref() == Some(&dummy));
    }
    let mut out = vec![];
    write_rows(
        [
            Ok(doc! {"zip":2,"foo":"bar"}),
            Ok(doc! {"car":8,"zap":"blah"}),
        ],
        &mut out,
    )
    .unwrap();
    assert_eq!(
        out,
        b"{\"foo\":\"bar\",\"zip\":2}\n{\"car\":8,\"zap\":\"blah\"}\n"
    );
}

#[test]
fn typescript_mongo_plans() {
    use mongodb::bson::doc;
    let mut n = 0;
    for item in include_str!("../tests/ts.jsonl").lines() {
        let test: serde_json::Value = serde_json::from_str(item).unwrap();
        for case in test["runs"].as_array().unwrap() {
            let args: Vec<String> = serde_json::from_value(case["args"].clone()).unwrap();
            if args[0] != "frommongo" {
                continue;
            }
            n += 1;
            let q = Query::parse(&args[1..]);
            if case.get("error").is_some() {
                assert!(q.is_none());
                continue;
            }
            let q = q.unwrap();
            if let Some(expected) = case.get("records") {
                let mut out = vec![];
                assert_eq!(q.filter, doc! {});
                write_rows(
                    [
                        Ok(doc! {"name":"Alice","age":30}),
                        Ok(doc! {"name":"Bob","age":25}),
                    ],
                    &mut out,
                )
                .unwrap();
                let rows: Vec<serde_json::Value> = String::from_utf8(out)
                    .unwrap()
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                assert_eq!(&rows, expected.as_array().unwrap());
            } else {
                assert_eq!(q.filter, doc! {"active":true});
                assert_eq!(q.uri, args[2]);
                assert_eq!(q.database, args[4]);
                assert_eq!(q.collection, args[6]);
            }
        }
    }
    assert_eq!(n, 4);
}
