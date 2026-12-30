//! The output does not depend on the thread count, on every platform the
//! unit tests run on. `native/tests/threads.py` is the larger Linux suite.
//! `RECS_JOBS_GRAIN` is the test hook that sets the size of the pieces
//! handed to worker threads and starts the pool on any input size.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Outcome = (Vec<u8>, Vec<u8>, Option<i32>);

fn run(args: &[&str], threads: usize, grain: Option<usize>, file: Option<&Path>, input: &[u8]) -> Outcome {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recs"));
    command.arg(args[0]).arg("-j").arg(threads.to_string()).args(&args[1..]);
    for name in ["RECS_THREADS", "RAYON_NUM_THREADS", "RECS_JOBS_GRAIN", "RECS_JOBS_FORCE", "RECS_TRACE_BACKEND"] {
        command.env_remove(name);
    }
    if let Some(grain) = grain {
        command.env("RECS_JOBS_GRAIN", grain.to_string());
    }
    if let Some(file) = file {
        command.arg(file).stdin(Stdio::null());
    } else {
        command.stdin(Stdio::piped());
    }
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let writer = child.stdin.take().map(|mut stdin| {
        let data = input.to_vec();
        // The command may stop reading after an error.
        std::thread::spawn(move || drop(stdin.write_all(&data)))
    });
    let output = child.wait_with_output().unwrap();
    if let Some(writer) = writer {
        writer.join().unwrap();
    }
    (output.stdout, output.stderr, output.status.code())
}

fn records(count: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut state = 12345_u64;
    for id in 0..count {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let value = (state >> 33) % 1000;
        let pad = "x".repeat((state >> 20) as usize % 90);
        write!(out, r#"{{"id":{id},"team":"t{}","value":{value},"text":"délta {pad} 東京""#, value % 13).unwrap();
        if id % 3 == 0 {
            write!(out, r#","nested":{{"x":{},"y":[1,"two",null]}}"#, value % 7).unwrap();
        }
        out.extend_from_slice(b"}\n");
    }
    out
}

fn scratch(name: &str, data: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("recs-threads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn same_at_every_thread_count(name: &str, commands: &[&[&str]], data: &[u8]) {
    let path = scratch(name, data);
    for args in commands {
        for file in [Some(path.as_path()), None] {
            let expected = run(args, 1, None, file, data);
            for (threads, grain) in [(2, None), (4, Some(97)), (3, Some(4096)), (16, Some(30000))] {
                let got = run(args, threads, grain, file, data);
                assert!(
                    got == expected,
                    "{args:?} -j {threads} grain {grain:?} file {}: status {:?} != {:?}, {} != {} bytes, stderr {:?} != {:?}",
                    file.is_some(),
                    expected.2,
                    got.2,
                    expected.0.len(),
                    got.0.len(),
                    String::from_utf8_lossy(&expected.1),
                    String::from_utf8_lossy(&got.1),
                );
            }
        }
    }
    let _ = std::fs::remove_file(path);
}

const JSON: &[&[&str]] = &[
    &["grep", "{{value}} > 490"],
    &["xform", "{{adjusted}} = {{value}} + 1"],
    &["tocsv", "-k", "id,team,value,text"],
    &["sort", "-k", "value=n"],
    &["sort", "-k", "team,text", "-r"],
    &["sort", "-k", "nested/x=n,id=-n"],
    &["collate", "-k", "team", "-a", "count", "-a", "sum,value", "-a", "max,value"],
    &["totable", "-k", "id,team,value"],
];

#[test]
fn records_come_out_the_same() {
    let data = records(3000);
    same_at_every_thread_count("records.json", JSON, &data);
    // No final newline, and Windows line endings.
    same_at_every_thread_count("open.json", JSON, &data[..data.len() - 1]);
    let crlf = String::from_utf8(data).unwrap().replace('\n', "\r\n");
    same_at_every_thread_count("crlf.json", JSON, crlf.as_bytes());
}

#[test]
fn delimited_text_comes_out_the_same() {
    let mut data = b"id,team,note\n".to_vec();
    for id in 0..3000 {
        if id % 50 == 7 {
            writeln!(data, "{id},t{},\"line one\nline \"\"two\"\" {id}\"", id % 3).unwrap();
        } else {
            writeln!(data, "{id},t{},plain", id % 3).unwrap();
        }
    }
    let commands: &[&[&str]] = &[
        &["fromcsv", "--header"],
        &["fromcsv", "-k", "a,b,c"],
        &["fromsplit", "-d", ",", "-k", "a,b,c"],
    ];
    same_at_every_thread_count("quoted.csv", commands, &data);
}

#[test]
fn a_bad_line_ends_the_run_the_same_way() {
    let good = records(2000);
    let lines: Vec<&[u8]> = good.split_inclusive(|b| *b == b'\n').collect();
    for at in [0, 1, 1000, 1999] {
        let mut data = lines[..at].concat();
        data.extend_from_slice(b"{\"id\": 1, \"team\"\n");
        data.extend(lines[at..].concat());
        same_at_every_thread_count(&format!("bad-{at}.json"), JSON, &data);
    }
}

#[test]
fn a_record_longer_than_a_piece_is_kept_whole() {
    let mut data = records(200);
    let long = format!("{{\"id\":-1,\"team\":\"long\",\"value\":1,\"text\":\"{}\"}}\n", "y".repeat(70000));
    data.extend_from_slice(long.as_bytes());
    data.extend(records(200));
    data.extend_from_slice(long.as_bytes());
    same_at_every_thread_count("long.json", JSON, &data);
}

#[test]
fn the_switch_is_checked() {
    for bad in [&["grep", "-j"][..], &["grep", "-j", "x", "1"], &["sort", "--jobs=-2"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_recs")).args(bad).stdin(Stdio::null()).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{bad:?}");
        assert!(output.stdout.is_empty(), "{bad:?}");
    }
    let data = records(20);
    let plain = run(&["grep", "{{value}} > 490"], 1, None, None, &data);
    for spelling in [&["-j", "3"][..], &["--jobs", "3"], &["-j3"], &["--jobs=3"], &["-j", "0"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_recs"))
            .arg("grep")
            .args(spelling)
            .arg("{{value}} > 490")
            .env_remove("RECS_TRACE_BACKEND")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&data).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!((output.stdout, output.stderr, output.status.code()), plain, "{spelling:?}");
    }
}
