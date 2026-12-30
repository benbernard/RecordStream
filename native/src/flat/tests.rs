use super::{Cache, Flat};
use crate::{json, value};
use std::{fs, path::PathBuf};

#[test]
fn layout_lookup_resolves_collisions_by_exact_name() {
    // The first and last bytes and lengths all agree. Exercise both
    // linear and binary search with input order different from key order.
    for count in [4, 128] {
        let mut names: Vec<Box<str>> = (0..count)
            .rev()
            .map(|i| format!("k{i:03}x").into_boxed_str())
            .collect();
        names.push("".into());
        let layout = super::layout::Layout::new(names).unwrap();
        for i in 0..count {
            assert_eq!(layout.index(&format!("k{i:03}x")), Some(count - 1 - i));
        }
        assert_eq!(layout.index("k999x"), None);
        assert_eq!(layout.index(""), Some(count));
    }
}

#[test]
fn comparisons_leave_quoted_numbers_unchanged() {
    let expr = crate::expr::Expr::parse("{{v}} > 9", false).unwrap();
    let mut cache = Cache::default();
    for text in ["12", "12.5", "12.500", "22222222222222222"] {
        let line = format!(r#"{{"v":"{text}"}}"#);
        let mut owned = json::decode(line.as_bytes(), false).unwrap();
        assert!(crate::expr::truth(&expr.run(&mut owned).unwrap()));
        assert!(matches!(&owned["v"], value::Value::String(s) if s == text));
        let compact = Flat::parse(line.as_bytes()).unwrap();
        let result = compact.eval(&expr).unwrap();
        assert!(crate::expr::truth(&result.value));
        assert!(result.change(&expr).is_none());
        let _ = cache.parse(line.as_bytes(), false);
        let record = cache.parse(line.as_bytes(), false).unwrap();
        let result = record.eval(&expr).unwrap();
        assert!(crate::expr::truth(&result.value));
        assert!(result.change(&expr).is_none());
    }
}

#[test]
fn independent_chunks_can_start_cold_on_different_threads() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Cache>();
    send_sync::<super::layout::Record<'_, super::shape::Json<'_>>>();
    send_sync::<Flat<'_>>();
    send_sync::<Flat<'_, &mut super::Storage>>();

    fn read(cache: &mut Cache, chunk: &[u8]) -> (Vec<u8>, Option<usize>) {
        let mut output = Vec::new();
        for (i, line) in chunk.split(|b| *b == b'\n').enumerate() {
            if let Some(row) = cache.parse(line, false) {
                row.write(&mut output, None).unwrap();
            } else if let Some(row) = cache.compact(line, false) {
                row.write(&mut output, None).unwrap();
            } else if let Some(row) = json::decode(line, false) {
                value::write_row(&mut output, &row).unwrap();
                output.push(b'\n');
            } else {
                return (output, Some(i));
            }
        }
        (output, None)
    }

    let a = br#"{"v":0,"a":[2]}
{"v":1,"a":[3]}
{"a":"one","v":2}"#;
    let b = br#"{"a":"two","v":3}
{"a":"three","v":4}
{"a":"four","v":5,}
{"a":"five","v":6}"#;
    let mut serial = Cache::default();
    let expected = [read(&mut serial, a), read(&mut serial, b)];
    assert_eq!(expected[0].1, None);
    assert_eq!(expected[1].1, Some(2));
    assert_eq!(
        expected[1].0,
        b"{\"a\":\"two\",\"v\":3}\n{\"a\":\"three\",\"v\":4}\n"
    );
    let chunks = std::thread::scope(|s| {
        let second = s.spawn(|| read(&mut Cache::default(), b));
        let first = read(&mut Cache::default(), a);
        [first, second.join().unwrap()]
    });
    assert_eq!(chunks, expected);
}

fn check(cache: &mut Cache, line: &[u8], fast: bool) -> bool {
    let mut output = Vec::new();
    let expected = json::decode(line, fast);
    let hit = if let Some(record) = cache.parse(line, fast) {
        let row = expected.as_ref().expect("invalid line hit cache");
        for (k, v) in row {
            if !v.is_container() {
                assert_eq!(record.get(k).as_ref(), Some(v), "{k} in {line:?}");
            }
        }
        record.write(&mut output, None).unwrap();
        true
    } else if let Some(flat) = cache.compact(line, fast) {
        let row = expected.as_ref().expect("invalid line accepted as compact");
        for (k, v) in row {
            if !v.is_container() {
                assert_eq!(flat.get(k).as_ref(), Some(v), "{k} in {line:?}");
            }
        }
        flat.write(&mut output, None).unwrap();
        false
    } else {
        return false;
    };
    let mut bytes = Vec::new();
    value::write_row(&mut bytes, &expected.unwrap()).unwrap();
    bytes.push(10);
    assert_eq!(output, bytes, "{}", String::from_utf8_lossy(line));
    if fast {
        if let Ok(reference) = serde_json::from_slice::<serde_json::Value>(line) {
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&output).unwrap(),
                reference
            );
        }
    }
    hit
}

#[test]
fn layouts_match_whole_lines_and_canonical_order() {
    for fast in [false, true] {
        let mut cache = Cache::default();
        let cases: &[&[u8]] = &[
            br#"{"z":1,"b":false,"a":"first"}"#,
            br#"{"x":{},"y":[{"b":1,"a":[-0,1.50,1e18]},[],null]}"#,
            b"{ \"v\" : \"a\\n\\u0000b\", \"ok\": true }\r",
            r#"{"ß":"東京 🌙","Á":1.25,"":"\u000b"}"#.as_bytes(),
            br#"{"a":"last","b":true,"z":22}"#,
            br#"{"a":false,"v":-9223372036854775808,"x":18446744073709551617}"#,
            b"{}",
        ];
        for pass in 0..4 {
            for &line in cases {
                assert_eq!(check(&mut cache, line, fast), pass > 0);
            }
        }
        for n in [
            "0",
            "-0",
            "1.5",
            "4.0",
            "1.00e-2",
            "1e+9999",
            "9007199254740993.0",
            "18446744073709551616",
            "123456789012345678901234567890",
        ] {
            let line = format!(r#"{{"z":{n},"b":true,"a":"\\quoted\ttext"}}"#);
            assert!(check(&mut cache, line.as_bytes(), fast));
        }
    }
}

#[test]
fn neither_duplicate_names_nor_internal_tags_are_speculative() {
    for line in [
        br#"{"a":1,"a":2}"#.as_slice(),
        br#"{"a":1,"\u0061":2}"#,
        br#"{"r":{"k":1,"k":2}}"#,
        br#"{"r":[{"k":1,"\u006b":2}]}"#,
        br#"{"a":1,"b":"\uD800"}"#,
    ] {
        let mut cache = Cache::default();
        for _ in 0..3 {
            assert!(cache.parse(line, false).is_none());
        }
    }
    let line = b"{\"a\":true\t}";
    let mut cache = Cache::default();
    assert!(!check(&mut cache, line, false));
    assert!(check(&mut cache, line, false));
    json::internal_input(true, || assert!(cache.parse(line, false).is_none()));
    value::intermediate(true, || assert!(cache.parse(line, false).is_none()));
}

#[test]
fn excessive_layouts_fall_back_then_recover() {
    for line in [
        format!(r#"{{"{}":1}}"#, "k".repeat(1025)),
        format!(r#"{{"n":{}0}}"#, " ".repeat(16 * 1024)),
        format!(r#"{{"n":[{}0]}}"#, "0,".repeat(512)),
        format!(r#"{{"n":{}0{}}}"#, "[".repeat(64), "]".repeat(64)),
    ] {
        let mut cache = Cache::default();
        assert!(json::decode(line.as_bytes(), false).is_some());
        for _ in 0..2 {
            assert!(cache.parse(line.as_bytes(), false).is_none());
        }
    }
    let mut cache = Cache::default();
    for i in 0..100 {
        let bytes = format!(r#"{{"abc":2,"abd":3,"k{i}":4}}"#);
        assert!(!check(&mut cache, bytes.as_bytes(), false));
    }
    let duplicate = br#"{"abc":1,"abd":2,"abc":3}"#;
    assert!(cache.parse(duplicate, false).is_none());
    assert!(Flat::parse(duplicate).is_none());
    let fixed = br#"{"x":1,"y":"ok"}"#;
    assert!((0..8300).any(|_| cache.parse(fixed, false).is_some()));
    assert!(check(&mut cache, fixed, false));
}

#[test]
fn reused_offsets_do_not_survive_failed_or_shorter_records() {
    let mut cache = Cache::default();
    // A write sorts the offsets in place. A later error can leave the
    // narrow or wide table only partly filled. Neither may affect a read.
    for count in [512, 0, 17, 16, 1, 33, 2, 256, 0] {
        let fields: Vec<_> = (0..count)
            .rev()
            .map(|i| format!(r#""k{i:03}":{i}"#))
            .collect();
        let line = format!("{{{}}}", fields.join(","));
        if count != 0 {
            let duplicate = format!(r#"{{{},"k000":null}}"#, fields.join(","));
            assert!(cache.compact(duplicate.as_bytes(), false).is_none());
        }
        let flat = cache.compact(line.as_bytes(), false).unwrap();
        assert!(flat.get(&format!("k{count:03}")).is_none());
        let mut actual = Vec::new();
        flat.write(&mut actual, None).unwrap();
        let mut expected = Vec::new();
        value::write_row(
            &mut expected,
            &json::decode(line.as_bytes(), false).unwrap(),
        )
        .unwrap();
        expected.push(b'\n');
        assert_eq!(actual, expected);
        assert!(cache.compact(br#"{"z":"unfinished}"#, false).is_none());
    }
}

#[test]
fn compact_overflow_checks_every_name_and_value() {
    for n in [16, 17, 127, 256, super::MAX_FIELDS] {
        let fields: Vec<_> = (0..n).rev().map(|i| format!(r#""k{i:03}":{i}"#)).collect();
        let line = format!("{{{}}}", fields.join(","));
        let bytes = line.as_bytes();
        for fast in [false, true] {
            let row = json::decode(bytes, fast).unwrap();
            for change in [None, Some("k000"), Some("k013"), Some("added")] {
                let mut expected = row.clone();
                let flat = Flat::parse(bytes).unwrap();
                for (key, value) in &row {
                    assert_eq!(flat.get(key).as_ref(), Some(value));
                }
                let mut actual = Vec::new();
                let replacement: value::Value = "🌙".into();
                flat.write(&mut actual, change.map(|k| (k, &replacement)))
                    .unwrap();
                if let Some(k) = change {
                    expected.insert(k.to_owned(), replacement);
                }
                let mut encoded = Vec::new();
                value::write_row(&mut encoded, &expected).unwrap();
                encoded.push(b'\n');
                assert_eq!(actual, encoded);
            }
        }
        if n == super::MAX_FIELDS {
            let overflow = format!(r#"{{{},"extra":null}}"#, fields.join(","));
            assert!(Flat::parse(overflow.as_bytes()).is_none());
        }
    }
    let mut line = (0..40).fold(String::from("{"), |s, i| format!(r#"{s}"k{i}":{i},"#));
    line.push_str(r#""東京":"🌙","#);
    for tail in [
        r#""k0":0}"#,
        r#""k39":0}"#,
        r#""東京":0}"#,
        r#""k40":0,}"#,
        r#""k40":01}"#,
        r#""k40":"bad\q"}"#,
        r#""k40":true"#,
    ] {
        assert!(Flat::parse(format!("{line}{tail}").as_bytes()).is_none());
    }
    line.push_str(r#""k40":false}"#);
    let flat = Flat::parse(line.as_bytes()).unwrap();
    assert_eq!(flat.get("東京"), Some("🌙".into()));
    assert_eq!(flat.get("k40"), Some(false.into()));
}

#[test]
fn compact_overflow_bounds_collision_work() {
    let mut keys: Vec<_> = (0..100_000)
        .map(|i| format!("key{i}"))
        .filter(|key| super::bucket(key.as_bytes()) == super::BUCKETS - 1)
        .take(super::MAX_PROBES + 1)
        .map(|key| format!(r#""{key}":1"#))
        .collect();
    assert_eq!(keys.len(), super::MAX_PROBES + 1);
    let line = format!("{{{}}}", keys.join(","));
    assert!(Flat::parse(line.as_bytes()).is_none());
    assert!(json::decode(line.as_bytes(), false).is_some());
    keys.pop();
    let line = format!("{{{}}}", keys.join(","));
    assert!(Flat::parse(line.as_bytes()).is_some());
    keys.push(keys.last().unwrap().clone());
    let line = format!("{{{}}}", keys.join(","));
    assert!(Flat::parse(line.as_bytes()).is_none());
}

#[test]
fn nullable_and_changing_scalar_types_share_one_layout() {
    for fast in [false, true] {
        let mut cache = Cache::default();
        let scalars = ["null", "123", "true", r#""abc""#, "1.25e-4", "false", "-0"];
        for n in 0..1024 {
            let mut line = String::from("{");
            for i in 0..8 {
                let value = if n & (1 << i) == 0 {
                    "null"
                } else {
                    scalars[(n + i) % scalars.len()]
                };
                line.push_str(&format!(r#""f{i}":{value},"#));
            }
            let v = scalars[n % scalars.len()];
            line.push_str(&format!(r#""nested":{{"v":[{v}]}}}}"#));
            assert_eq!(check(&mut cache, line.as_bytes(), fast), n != 0);
        }
    }
}

#[test]
fn compact_containers_are_validated_and_never_read_as_scalars() {
    for value in [
        "[]",
        "{}",
        r#"[1,"two",null,false,true,-3]"#,
        r#"{"a":1,"b":[{"z":"🦉"},[]]}"#,
        r#"[{},{"k":1,"k1":2},[null],[]]"#,
    ] {
        let line = format!(r#"{{"z":{value},"a":2}}"#);
        let flat = Flat::parse(line.as_bytes()).unwrap();
        assert!(flat.get("z").is_none());
        assert!(flat.text("z").is_none());
        assert_eq!(flat.get("a"), Some(2.into()));
        for fast in [false, true] {
            assert!(!check(&mut Cache::default(), line.as_bytes(), fast));
        }
    }
    for value in [
        "[1,]",
        "[1",
        "[tru]",
        "[null false]",
        "[01]",
        "[-0]",
        "[1.0]",
        r#"[{"a":1,"a":2}]"#,
        r#"{"b":1,"a":2}"#,
        r#"{"x":1,}"#,
        r#"{"x":"abc}"#,
        r#"{"x":"\q"}"#,
        r#"{"x": [2]}"#,
    ] {
        let line = format!(r#"{{"a":2,"z":{value}}}"#);
        assert!(Flat::parse(line.as_bytes()).is_none(), "{value}");
    }
    assert!(Flat::parse(b"{\"x\":[\"abc\xff\"]}").is_none());
    let deep = format!(r#"{{"a":{}0{}}}"#, "[".repeat(65), "]".repeat(65));
    assert!(Flat::parse(deep.as_bytes()).is_none());
}

#[test]
fn intermittent_hits_do_not_hide_repeated_layout_churn() {
    let mut cache = Cache::default();
    let mut hits = 0;
    for i in 0..512 {
        let line = format!(r#"{{"id":{i},"v":{},"k{}":true}}"#, i * 3, i / 2);
        hits += usize::from(check(&mut cache, line.as_bytes(), false));
    }
    assert!((32..64).contains(&hits), "{hits} hits");
    let stable = br#"{"id":1,"v":3,"k0":true}"#;
    assert!(!check(&mut cache, stable, false));
    assert!((0..8300).any(|_| cache.parse(stable, false).is_some()));
    assert!(check(&mut cache, stable, false));
}

#[test]
fn corrupt_prefixes_suffixes_and_every_token() {
    let seed =
        r#"{"v":3,"str":"q\n東京\"","n":[-18.54e-10,"\u0000",{"b":true,"a":null}]}"#.as_bytes();
    for fast in [false, true] {
        // The final '}' is indispensable, including after a selected field.
        for n in 0..seed.len() {
            let mut cache = Cache::default();
            check(&mut cache, seed, fast);
            assert!(!check(&mut cache, &seed[..n], fast));
        }
        // Reset the same prediction before each mutation, including after
        // a legal change of key. This exercises late template mismatches.
        for index in 1..seed.len() {
            for b in [
                0, 1, 9, 13, 31, b' ', b'"', b'\\', b'0', b'e', b',', b'-', b':', b'[', b']', b'}',
                0x7f, 0x80, 0xc0, 0xf5, 0xff,
            ] {
                let mut cache = Cache::default();
                assert!(cache.parse(seed, fast).is_none());
                let mut line = seed.to_owned();
                line[index] = b;
                check(&mut cache, &line, fast);
            }
        }
    }
}

#[test]
fn deterministic_shape_fuzz() {
    let mut state = 0x51ad_9e37_79b9_u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize
    };
    let mut cache = Cache::default();
    let mut hits = 0;
    for _ in 0..20_000 {
        let i = random();
        let n = random();
        let s = [
            "🦉\0",
            "normal",
            "\u{1e}",
            "नमस्ते",
            "\\",
            "\"\r\n\t",
            "",
            "😺",
        ][i % 8];
        let s = serde_json::to_string(s).unwrap();
        let line = match n % 4 {
            0 => format!(r#"{{"x":{n},"v":"{i}","a":{s}}}"#),
            1 => format!(
                r#"{{"x":-{i},"a":[{},{{"s":{s},"e":1.{n}e-3}}]}}"#,
                i % 3 == 0
            ),
            2 => format!(r#"{{"a":{s},"z":{{"q":true}},"b":null}}"#),
            _ => format!(r#"{{"f":{i}.0,"same":{s},"n":{n}}}"#),
        };
        let mut bytes = line.into_bytes();
        if i % 5 == 0 {
            let at = 1 + random() % (bytes.len() - 1);
            match random() % 3 {
                0 => bytes[at] = random() as u8,
                1 => bytes.truncate(at),
                _ => bytes.insert(at, b'\\'),
            }
        }
        hits += usize::from(check(&mut cache, &bytes, n % 3 == 0));
    }
    assert!(hits > 12_000, "only {hits} cache hits");
}

/// Run with RECS_JSON_BACKEND=PP to permit the suite's two legal duplicate
/// names. The CLI's XS and fast policies intentionally reject those names.
#[test]
#[ignore = "set RECS_JSON_TEST_SUITE to JSONTestSuite/test_parsing"]
fn json_test_suite() {
    let root = PathBuf::from(std::env::var_os("RECS_JSON_TEST_SUITE").unwrap());
    let mut counts = [0; 3];
    for file in fs::read_dir(root).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if !name.ends_with(".json") {
            continue;
        }
        let input = fs::read(&path).unwrap();
        // recs consumes records. Enclose an arbitrary top-level JSON
        // value without splitting literal line breaks or normalizing bytes.
        let line = [b"{\"item\":".as_slice(), &input, b"}"].concat();
        let mut cache = Cache::default();
        for _ in 0..2 {
            check(&mut cache, &line, false);
        }
        let accepted = json::decode(&line, false).is_some();
        let expected = match name.as_bytes()[0] {
            b'y' => {
                counts[0] += 1;
                !name.starts_with("y_object_duplicated_key") || *value::PURE
            }
            b'n' => {
                counts[1] += 1;
                false
            }
            b'i' => {
                counts[2] += 1;
                continue;
            }
            _ => panic!("{name}"),
        };
        assert_eq!(accepted, expected, "{name}");
    }
    assert_eq!(counts, [95, 188, 35]);
}

#[test]
fn mixed_siblings_only_reuse_validated_spans() {
    for fast in [false, true] {
        let mut cache = Cache::default();
        let mut hits = 0;
        for n in 0..1600 {
            // Both changing lengths and changes of token kind after common
            // prefixes. Some variants end with the same scalar, followed
            // by different structures containing no further values.
            let i = (n * 19 + n / 32) % 32;
            let tail = ["", ",{}", ",[]", ",[{}]"][i % 4];
            let scalar = match n / 4 % 4 {
                0 => "null".to_owned(),
                1 => n.to_string(),
                2 => (n % 5 == 1).to_string(),
                _ => format!(r#""v{n}""#),
            };
            let line = format!(
                r#"{{"a":"{}","b":{},"c{}":[{scalar}{tail}]}}"#,
                "🌙".repeat(n % 61),
                if i < 16 { "false" } else { "[]" },
                i / 4 % 4,
            );
            hits += usize::from(check(&mut cache, line.as_bytes(), fast));
            if n % 29 == 0 && n > 32 {
                assert!(!check(&mut cache, &line.as_bytes()[..line.len() - 1], fast));
            }
        }
        assert_eq!(hits, 1600 - 32);
        // More distinct layouts than the cache can hold. An eviction must
        // invalidate every sibling's prefix count for the replaced slot.
        for i in 0..200 {
            let line = format!(r#"{{"id":{i},"v":[{},{{"k{i}":null}}]}}"#, i * 3);
            assert!(!check(&mut cache, line.as_bytes(), fast));
            // Reuse each new shape enough to keep replacing layouts.
            for _ in 0..16 {
                assert!(check(&mut cache, line.as_bytes(), fast));
            }
        }
    }
}

#[test]
fn canonical_copy_checks_all_descendants_and_number_spellings() {
    for (line, copy) in [
        (br#"{"a":[1,{"a":true,"z":"abc"}],"b":2}"#.as_slice(), true),
        (br#"{"a":[1,{"a":true,"z":"abc"}], "b":2}"#, false),
        (br#"{"a":[1,{"z":"abc","a":true}],"b":2}"#, false),
        (br#"{"b":2,"a":[1,{"a":true,"z":"abc"}]}"#, false),
        (br#"{"a":[1,{"a":true,"z":"abc"}],"b":-0}"#, false),
        (br#"{"a":[1,{"a":true,"z":"abc"}],"b":1.00}"#, false),
    ] {
        use super::layout::Slots;
        let mut cache = Cache::default();
        check(&mut cache, line, false);
        let record = cache.parse(line, false).unwrap();
        assert_eq!(record.slots.canonical().is_some(), copy);
        assert!(check(&mut cache, line, false));
        assert!(check(&mut cache, line, true));
    }
}

#[test]
fn projected_decimals_match_public_numeric_decoder() {
    let mut seed = 0x2abc_5fad_3bae_0431_u64;
    let mut count = 0;
    let mut expected = Vec::new();
    for n in 0..100_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let sign = if n % 2 == 0 { "-" } else { "" };
        let width = (seed % 17 + 1) as usize;
        let whole = seed % 10_u64.pow((n % 9) as u32);
        let fraction = seed % 10_u64.pow(width as u32);
        let exp = (seed / 1000) as i32 % 20;
        let text = format!("{sign}{whole}.{fraction:0width$}E{exp:+03}");
        let token = text.as_bytes();
        let mut buf = [0; 24];
        if let Some(fast) = value::short::literal(token, &mut buf) {
            expected.clear();
            // The printer gives the form of a computed number, not the
            // spelling an untouched one keeps.
            json::number_token(token, false)
                .unwrap()
                .unspelled()
                .write(&mut expected)
                .unwrap();
            assert_eq!(fast, expected, "{text}");
            count += 1;
        }
    }
    assert!(count > 30_000, "{count}");
}

#[test]
fn compact_fields_obey_public_number_and_string_policies() {
    use super::FieldText;
    for fast in [false, true] {
        for n in [
            "0",
            "-0",
            "1.000",
            "1.5",
            "-2.500e-2",
            "0e1000",
            "1e-500",
            "1e500",
            "9007199254740993.0",
            "-9223372036854775808",
            "18446744073709551616",
        ] {
            let text =
                format!(r#"{{ "z" : {n} , "a b": "line\n\t\u0000\"🦉", "": false, "k.1": null }}"#);
            let bytes = text.as_bytes();
            let mut expected = json::decode(bytes, fast).unwrap();
            let flat = Flat::parse_with(bytes, fast).unwrap();
            for (key, value) in &expected {
                assert_eq!(flat.get(key).as_ref(), Some(value));
                let actual = match flat.text(key).unwrap() {
                    FieldText::JsonString(s) => {
                        let quoted = [b"\"".as_slice(), s, b"\""].concat();
                        serde_json::from_slice::<String>(&quoted).unwrap()
                    }
                    FieldText::Unquoted(s) => String::from_utf8(s.into_owned()).unwrap(),
                };
                // A cell shows a number as the input wrote it.
                let shown = if fast { value.text() } else { crate::expr::shown(value).unwrap() };
                assert_eq!(actual, shown, "{key} in {text}");
            }
            let mut output = Vec::new();
            let replace = value::Value::from("changed");
            flat.write(&mut output, Some(("k.1", &replace))).unwrap();
            expected.insert("k.1".into(), replace);
            let mut wanted = Vec::new();
            value::write_row(&mut wanted, &expected).unwrap();
            wanted.push(b'\n');
            assert_eq!(output, wanted);
            assert!(!check(&mut Cache::default(), bytes, fast));
        }
    }
}

#[test]
fn compact_spaces_do_not_hide_errors_or_private_tags() {
    for line in [
        br#"{"k" : 2 ,  }"#.as_slice(),
        br#"{"k": 0 , "k" : 1}"#,
        br#"{"": 1, "": 2}"#,
        br#"{"k" : 1e+ , "n": 2}"#,
        br#"{"k": -01.0}"#,
        br#"{"k" : 1 : "a"}"#,
        br#"{"k": "a\tb", "bad": "\q"}"#,
        b"{\"k\":1,\x0c\"n\":2}",
        b"{\"k\":\x0b1}",
        b"{\"k\":1\x0c}",
        b"{\"\xff\":1}",
        b"{\"k\":\"a\\t\xff\"}",
    ] {
        assert!(Flat::parse(line).is_none(), "{line:?}");
    }
    let line = b" \t{\t\"n\"\r:\t1.0\t,\n\"x\": 3\t}\r";
    assert!(Flat::parse(line).is_some());
    assert!(!check(&mut Cache::default(), line, false));
    json::internal_input(true, || assert!(Flat::parse(line).is_none()));
    value::intermediate(true, || assert!(Flat::parse(line).is_none()));
}

#[test]
fn every_prefix_length_and_mismatch_position_is_checked() {
    for len in 0..24 {
        let key = "x".repeat(len);
        let line = format!(r#"{{"a":-2,"{key}":1}}"#);
        let mut cache = Cache::default();
        assert!(!check(&mut cache, line.as_bytes(), false));
        assert!(check(&mut cache, line.as_bytes(), false));
        let mut changed = line.clone().into_bytes();
        let first = br#"{"a":-2,""#.len();
        for i in first..first + len {
            changed[i] = b'y';
            assert!(!check(&mut cache, &changed, false));
            changed[i] = b'x';
        }
        for end in 7..line.len() {
            assert!(cache.parse(&line.as_bytes()[..end], false).is_none());
        }
    }
}
