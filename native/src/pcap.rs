//! Offline classic pcap records, Ethernet link type. Length checks happen
//! before interpreting each header. Do not allocate from an unbounded caplen.
mod ts;
type Row = serde_json::Map<String, serde_json::Value>;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, BufReader, Read, Write},
    net::Ipv4Addr,
};

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(b.len() * 2);
    for x in b {
        write!(result, "{x:02x}").unwrap();
    }
    result
}
fn be(s: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([s[i], s[i + 1]])
}
fn flags(bits: u8, names: &[&str]) -> Row {
    names
        .iter()
        .enumerate()
        .filter(|(n, _)| bits & (1 << n) != 0)
        .map(|(_, s)| (s.to_string(), 1.into()))
        .collect()
}
fn octets(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}
/// Decode one Ethernet frame. A truncated or unusual packet keeps the
/// layers that were decoded before the problem, so one odd packet never
/// ends the capture.
fn packet(bytes: &[u8], keep: bool, ts: bool) -> Row {
    let mut row = Row::new();
    let mut kind = "ethernet";
    let mut payload = bytes.get(14..).unwrap_or_default();
    let _ = layers(bytes, &mut row, &mut kind, &mut payload, ts);
    row.insert("type".into(), kind.into());
    if keep {
        row.insert("data".into(), octets(payload).into());
    }
    if ts && bytes.len() >= 14 {
        ts::ethernet(&mut row, bytes)
    }
    row
}
fn layers<'a>(
    bytes: &'a [u8],
    row: &mut Row,
    kind: &mut &'static str,
    payload: &mut &'a [u8],
    ts: bool,
) -> Option<()> {
    bytes.get(..14)?;
    row.insert(
        "ethernet".into(),
        json!({"dest_mac":hex(&bytes[..6]),"src_mac":hex(&bytes[6..12])}),
    );
    match be(bytes, 12) {
        0x0800 => {
            let ip = *payload;
            ip.get(..20)?;
            let hlen = ip[0] & 15;
            let offset = usize::from(hlen) * 4;
            if offset < 20 || ip[0] >> 4 != 4 {
                return None;
            }
            let options = ip.get(20..offset)?;
            let addr = |i| Ipv4Addr::from(<[u8; 4]>::try_from(&ip[i..i + 4]).unwrap()).to_string();
            let fragment = be(ip, 6) & 0x1fff;
            row.insert(
                "ip".into(),
                json!({"ver":4,"hlen":hlen,"tos":ip[1],"len":be(ip,2),"id":be(ip,4),
                "flags":flags(ip[6]>>5,&["more_fragments","dont_fragment","congestion"]),
                "foffset":fragment,"ttl":ip[8],"proto":ip[9],"cksum":be(ip,10),
                "src_ip":addr(12),"dest_ip":addr(16),"options":octets(options)}),
            );
            *kind = "ip";
            // Segmentation offload records a total length of zero.
            let total = match usize::from(be(ip, 2)) {
                0 => ip.len(),
                n => n.min(ip.len()),
            };
            *payload = ip.get(offset..total)?;
            // Only the first fragment starts with a transport header.
            if fragment == 0 && matches!(ip[9], 6 | 17) {
                let transport = *payload;
                transport.get(..8)?;
                let src = be(transport, 0);
                let dst = be(transport, 2);
                if ip[9] == 17 {
                    *kind = "udp";
                    row.insert((*kind).into(),json!({"src_port":src,"dest_port":dst,"len":be(transport,4),"cksum":be(transport,6)}));
                    *payload = &transport[8..];
                } else {
                    transport.get(..20)?;
                    let h = transport[12] >> 4;
                    let end = usize::from(h) * 4;
                    let options = transport.get(20..end)?;
                    *kind = "tcp";
                    row.insert((*kind).into(),json!({"src_port":src,"dest_port":dst,
                       "seqnum":u32::from_be_bytes(transport[4..8].try_into().ok()?),
                       "acknum":u32::from_be_bytes(transport[8..12].try_into().ok()?),
                       "hlen":h,"reserved":transport[12]&15,"winsize":be(transport,14),
                       "cksum":be(transport,16),"urg":be(transport,18),"options":octets(options),
                       "flags":flags(transport[13],&["FIN","SYN","RST","PSH","ACK","URG","ECE","CWR"])}));
                    *payload = &transport[end..];
                    if ts {
                        ts::tcp(row.get_mut(*kind).unwrap(), options, payload.len())
                    }
                }
                // Perl JSON::MaybeXS emits null for a blessed DNS::Packet.
                if src == 53 || dst == 53 {
                    if ts {
                        let wire = if *kind == "tcp" {
                            payload.get(2..).unwrap_or_default()
                        } else {
                            *payload
                        };
                        if let Some(dns) = ts::dns(wire) {
                            row.insert("dns".into(), dns);
                        }
                    } else {
                        row.insert("dns".into(), Value::Null);
                    }
                }
            }
        }
        0x0806 => {
            let a = payload.get(..28)?;
            let opcode: Value = match be(a, 6) {
                1 => "ARP_REQUEST".into(),
                2 => "ARP_REPLY".into(),
                3 => "RARP_REQUEST".into(),
                4 => "RARP_REPLY".into(),
                other => other.into(),
            };
            *kind = "arp";
            row.insert((*kind).into(),json!({"htype":be(a,0),"proto":be(a,2),"hlen":a[4],"plen":a[5],"opcode":opcode,
               "sha":hex(&a[8..14]),"spa":hex(&a[14..18]),"tha":hex(&a[18..24]),"tpa":hex(&a[24..28])}));
        }
        _ => {}
    }
    Some(())
}
pub fn run(args: &[String], out: &mut impl Write, ts: bool) -> io::Result<Option<i32>> {
    records(args, ts, |row| {
        serde_json::to_writer(&mut *out, &row)?;
        out.write_all(b"\n")
    })
}
pub(crate) fn records(
    args: &[String],
    ts: bool,
    mut send: impl FnMut(serde_json::Value) -> io::Result<()>,
) -> io::Result<Option<i32>> {
    let mut keep = false;
    let mut files = vec![];
    let mut key = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if matches!(a.as_str(), "--filename-key" | "--fk") {
            let Some(k) = it.next() else { return Ok(None) };
            key = Some(k);
            continue;
        }
        if a == "--data" {
            keep = true;
            continue;
        }
        if a.starts_with('-') {
            return Ok(None);
        }
        // Say what is wrong with the file. The usage text alone left a
        // missing file and an unsupported capture looking like a typo.
        let mut f = match File::open(a) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("fromtcpdump: cannot open {a}: {e}");
                return Ok(Some(1));
            }
        };
        let mut head = [0; 24];
        if f.read_exact(&mut head).is_err() {
            eprintln!("fromtcpdump: {a} is not a pcap capture: it is shorter than a header");
            return Ok(Some(1));
        }
        let (order, nanos): (fn([u8; 4]) -> u32, bool) = match &head[..4] {
            [0xd4, 0xc3, 0xb2, 0xa1] => (u32::from_le_bytes, false),
            [0xa1, 0xb2, 0xc3, 0xd4] => (u32::from_be_bytes, false),
            [0x4d, 0x3c, 0xb2, 0xa1] => (u32::from_le_bytes, true),
            [0xa1, 0xb2, 0x3c, 0x4d] => (u32::from_be_bytes, true),
            [0x0a, 0x0d, 0x0d, 0x0a] => {
                eprintln!(
                    "fromtcpdump: {a} is a pcapng capture, which is not supported. \
                     Convert it with: tcpdump -r {a} -w capture.pcap"
                );
                return Ok(Some(1));
            }
            _ => {
                eprintln!("fromtcpdump: {a} is not a pcap capture");
                return Ok(Some(1));
            }
        };
        let link = order(head[20..24].try_into().unwrap());
        if link != 1 {
            eprintln!(
                "fromtcpdump: {a} has link type {link}. Only Ethernet captures (link type 1) are supported"
            );
            return Ok(Some(1));
        }
        files.push((a, f, order, nanos));
    }
    if files.is_empty() {
        return Ok(None);
    }
    for (name, file, order, nanos) in files {
        let mut r = BufReader::new(file);
        let mut head = [0; 16];
        let mut data = vec![];
        while r.read_exact(&mut head).is_ok() {
            let num = |i| order(head[i..i + 4].try_into().unwrap());
            let cap = num(8);
            if cap > 16 * 1024 * 1024 {
                return Err(io::Error::other("pcap record exceeds 16 MiB"));
            }
            data.resize(cap as usize, 0);
            if r.read_exact(&mut data).is_err() {
                break;
            }
            let mut row = packet(&data, keep, ts);
            row.insert("file".into(), name.clone().into());
            row.insert("caplen".into(), cap.into());
            row.insert("length".into(), num(12).into());
            if ts {
                row.insert(
                    "timestamp".into(),
                    format!("{}.{:06}", num(0), num(4) / if nanos { 1000 } else { 1 }).into(),
                );
            } else if num(0) != 0 {
                row.insert(
                    "timestamp".into(),
                    // Microseconds are six digits. Perl joined the two
                    // numbers, which turned .088858 into .88858.
                    format!("{}.{:06}", num(0), num(4) / if nanos { 1000 } else { 1 }).into(),
                );
            }
            let mut value = serde_json::Value::Object(row);
            if let Some(k) = key {
                crate::extensions::put(&mut value, k, name.clone().into())?;
            }
            value.sort_all_objects();
            send(value)?;
        }
    }
    Ok(Some(0))
}
#[test]
fn short_captures() {
    let bytes = include_bytes!("../../perl/tests/files/test-capture1.pcap");
    // A frame cut short keeps the layers that fit and is still a record.
    for n in 0..42 {
        let row = packet(&bytes[40..40 + n], false, false);
        assert!(!row.contains_key("udp"));
        assert_eq!(row.contains_key("ethernet"), n >= 14);
        assert_eq!(row["type"], if n >= 34 { "ip" } else { "ethernet" });
    }
    assert_eq!(
        packet(&bytes[40..124], false, false)["udp"]["dest_port"],
        53
    );
}
