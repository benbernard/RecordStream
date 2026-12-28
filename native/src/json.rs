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
    fn visit_f64<E: Error>(self, _: f64) -> Result<Checked, E> {
        // Includes integer literals out of range for i64/u64. Never silently
        // replace a long exact integer with a rounded floating point value.
        Err(E::custom("number requires backend-specific formatting"))
    }
}

pub fn decode(line: &[u8], fast: bool) -> Option<Row> {
    let Checked(Value::Object(row)) = sonic_rs::from_slice(line).ok()? else {
        return None;
    };
    if !row.values().all(|v| compatible(v, fast)) {
        return None;
    }
    Some(row)
}
fn compatible(v: &Value, fast: bool) -> bool {
    match v {
        // Some Perl installations stringify the negative i64
        // boundary. Ask the installed backend for its actual scalar type.
        Value::Number(n) => n.as_i64().is_some_and(|x| fast || x != i64::MIN),
        Value::Array(a) => a.iter().all(|v| compatible(v, fast)),
        Value::Object(m) => m.values().all(|v| compatible(v, fast)),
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
