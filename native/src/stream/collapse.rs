//! No participant consumes stdin,
//! writes stdout or reports a speculative error before commitment.
#[cfg(unix)]
mod descriptor;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use windows::{self as platform, self as descriptor, Channel};
#[cfg(unix)]
type Channel = UnixStream;
mod live;
pub(super) use live::run;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
use super::Plan;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
use std::{
    fs::File,
    io::{self, Read, Write},
};

const MAX_STAGES: usize = 32;
const MAX_PLAN: usize = 8192;

fn expect(s: &mut Channel, b: u8) -> Option<()> {
    let mut tag = [0];
    s.read_exact(&mut tag).ok()?;
    (tag[0] == b).then_some(())
}
fn collect(s: &mut Channel) -> Option<Vec<Vec<String>>> {
    let mut header = [0; 4];
    s.read_exact(&mut header).ok()?;
    let n = u32::from_le_bytes(header) as usize;
    if n > MAX_PLAN {
        return None;
    }
    let mut buf = vec![0; n];
    s.read_exact(&mut buf).ok()?;
    let stages: Vec<Vec<String>> = serde_json::from_slice(&buf).ok()?;
    if stages.is_empty() || stages.len() >= MAX_STAGES {
        return None;
    }
    Some(stages)
}
