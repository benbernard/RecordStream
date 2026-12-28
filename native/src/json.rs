//! Keep object names unique at every level. Deserializing straight into a
//! map would erase duplicates before a compatibility decision could be made.
use crate::expr::Row;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::fmt;

pub struct Checked(pub Value);

impl<'de> Deserialize<'de> for Checked {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Check)
    }
}

struct Check;
impl<'de> Visitor<'de> for Check {
    type Value = Checked;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value with distinct object keys")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Checked, A::Error> {
        let mut map = Row::new();
        while let Some((k, Checked(v))) = a.next_entry::<String, Checked>()? {
            if map.insert(k, v).is_some() {
                return Err(A::Error::custom("duplicate key"));
            }
        }
        Ok(Checked(Value::Object(map)))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Checked, A::Error> {
        let mut list = Vec::new();
        while let Some(Checked(v)) = a.next_element()? {
            list.push(v);
        }
        Ok(Checked(Value::Array(list)))
    }
    fn visit_bool<E>(self, x: bool) -> Result<Checked, E> {
        Ok(Checked(x.into()))
    }
    fn visit_unit<E>(self) -> Result<Checked, E> {
        Ok(Checked(Value::Null))
    }
    fn visit_str<E>(self, x: &str) -> Result<Checked, E> {
        Ok(Checked(x.into()))
    }
    fn visit_string<E>(self, x: String) -> Result<Checked, E> {
        Ok(Checked(x.into()))
    }
    fn visit_i64<E>(self, x: i64) -> Result<Checked, E> {
        Ok(Checked(x.into()))
    }
    fn visit_u64<E>(self, x: u64) -> Result<Checked, E> {
        Ok(Checked(x.into()))
    }
    fn visit_f64<E: Error>(self, x: f64) -> Result<Checked, E> {
        // Accept ordinary fractional values for the database, plot and
        // generator drivers. Never round a long integer to a float.
        if x.is_finite()
            && x.fract() != 0.0
            && x.abs() >= 1e-4
            && x.to_string().chars().filter(char::is_ascii_digit).count() <= 15
        {
            return Ok(Checked(x.into()));
        }
        Err(E::custom("number requires backend-specific formatting"))
    }
}

fn row(line: &[u8]) -> Option<Row> {
    let Checked(Value::Object(row)) = sonic_rs::from_slice(line).ok()? else {
        return None;
    };
    Some(row)
}

pub fn driver(line: &[u8]) -> Option<Row> {
    let row = row(line)?;
    if !row.values().all(|v| compatible(v, false, true)) {
        return None;
    }
    Some(row)
}

pub fn decode(line: &[u8], fast: bool) -> Option<Row> {
    let row = row(line)?;
    if !row.values().all(|v| compatible(v, fast, false)) {
        return None;
    }
    Some(row)
}
fn compatible(v: &Value, fast: bool, decimal: bool) -> bool {
    match v {
        // Some Perl installations stringify the negative i64
        // boundary. Ask the installed backend for its actual scalar type.
        Value::Number(n) => {
            (decimal && n.is_f64()) || n.as_i64().is_some_and(|x| fast || x != i64::MIN)
        }
        Value::Array(a) => a.iter().all(|v| compatible(v, fast, decimal)),
        Value::Object(m) => m.values().all(|v| compatible(v, fast, decimal)),
        _ => true,
    }
}

#[test]
fn check_json() {
    for bad in [
        &br#"{"a":1,"a":3}"#[..],
        br#"{"a":{"x":1,"\u0078":2}}"#,
        br#"{"a":"\uD800"}"#,
        b"{\"a\":\"\xff\"}",
        br#"{"a":1}!"#,
        br#"{"x":1.25}"#,
        br#"{"x":123456789012345678901234}"#,
        br#"{"a":0,"b":01}"#,
        br#"{"a":[1,]}"#,
    ] {
        assert!(decode(bad, true).is_none(), "{bad:?}");
    }
    assert_eq!(
        decode(br#"{"a":"\uD83C\uDF19\u00e9"}"#, false).unwrap()["a"],
        "🌙é"
    );
    let min = br#"{"a":-9223372036854775808}"#;
    assert!(decode(min, false).is_none());
    assert_eq!(decode(min, true).unwrap()["a"], i64::MIN);
    assert_eq!(
        decode(br#"{"a":9007199254740995}"#, true).unwrap()["a"],
        9007199254740995_i64
    );
    assert!(decode(
        &[b" {\"a\":".as_slice(), &vec![b'['; 100000]].concat(),
        false
    )
    .is_none());
}

// Side-effecting consumers may only hand off before opening a renderer or
// changing a database. Rewind regular files and spool pipes with bounded RAM.
pub fn preflight(
    args: &[String],
    accept: impl Fn(&Row, bool) -> bool,
    run: impl FnOnce(&mut dyn std::io::BufRead) -> std::io::Result<Option<i32>>,
) -> std::io::Result<i32> {
    use std::io::{BufRead, BufReader, Read};
    let mut source = crate::bulk::Source::open(None)?;
    let mut input = BufReader::new(&mut source.reader);
    let bom = input.fill_buf()?.starts_with(b"\xef\xbb\xbf");
    if bom {
        input.consume(3);
    }
    let mut valid = true;
    for (i, line) in input.split(10).enumerate() {
        if !driver(&line?).is_some_and(|row| accept(&row, i == 0)) {
            valid = false;
            break;
        }
    }
    if valid {
        source.rewind()?;
        let mut input = BufReader::new(&mut source.reader);
        if bom {
            input.read_exact(&mut [0; 3])?;
        }
        if let Some(status) = run(&mut input)? {
            return Ok(status);
        }
    }
    source.rewind()?;
    if bom {
        source.reader.read_exact(&mut [0; 3])?;
    }
    crate::compat::replay(args, source.reader)
}
