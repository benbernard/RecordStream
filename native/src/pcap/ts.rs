//! TypeScript presents decoded DNS and tcpdump-style field names. Decode
//! them from the capture directly, including compressed names in DNS answers.
use super::{json, Row, Value};
use hickory_proto::op::{Message, MessageType};
use std::net::Ipv4Addr;

pub fn dns(packet: &[u8]) -> Option<Value> {
    let msg = Message::from_vec(packet).ok()?;
    let questions:Vec<_>=msg.queries.iter().map(|q|json!({"qname":q.name().to_string().trim_end_matches('.'),"qtype":q.query_type().to_string()})).collect();
    let answers:Vec<_>=msg.answers.iter().map(|r|json!({"name":r.name.to_string().trim_end_matches('.'),"type":r.record_type().to_string(),"data":r.data.to_string()})).collect();
    Some(
        json!({"id":msg.metadata.id,"qr":u8::from(msg.metadata.message_type==MessageType::Response),"question":questions,"answer":answers,
       "counts":{"answer":answers.len(),"authority":msg.authorities.len(),"additional":msg.additionals.len()}}),
    )
}

fn mac(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn ethernet(row: &mut Row, frame: &[u8]) {
    row.insert(
        "ethernet".into(),
        json!({"dest_mac":mac(&frame[..6]),"src_mac":mac(&frame[6..12])}),
    );
    if let Some(arp) = row.get_mut("arp") {
        let a = &frame[14..];
        arp["sender_ip"] = Ipv4Addr::new(a[14], a[15], a[16], a[17]).to_string().into();
        arp["target_ip"] = Ipv4Addr::new(a[24], a[25], a[26], a[27]).to_string().into();
        arp["sender_mac"] = mac(&a[8..14]).into();
    }
    if let Some(ip) = row.get_mut("ip") {
        ip["offset"] = ip["foffset"].as_u64().map(|v| v * 8).into();
    }
}

pub fn tcp(row: &mut Value, mut options: &[u8], length: usize) {
    row["seq"] = row["seqnum"].clone();
    if length > 0 {
        row["seq_end"] = (row["seq"].as_u64().unwrap() + length as u64).into()
    }
    row["win"] = row["winsize"].clone();
    row["ack"] = row["acknum"].clone();
    row["data_length"] = length.into();
    let mut items = vec![];
    while let Some((&kind, rest)) = options.split_first() {
        if kind == 0 {
            break;
        }
        if kind == 1 {
            items.push("nop".to_owned());
            options = rest;
            continue;
        }
        let Some(&size) = rest.first() else { break };
        let Some(data) = options.get(2..size as usize) else {
            break;
        };
        items.push(match (kind, data) {
            (2, [a, b]) => format!("mss {}", u16::from_be_bytes([*a, *b])),
            (3, [scale]) => format!("wscale {scale}"),
            (4, []) => "sackOK".into(),
            (8, [a, b, c, d, e, f, g, h]) => format!(
                "TS val {} ecr {}",
                u32::from_be_bytes([*a, *b, *c, *d]),
                u32::from_be_bytes([*e, *f, *g, *h])
            ),
            _ => format!("unknown-{kind}"),
        });
        options = &options[size as usize..];
    }
    row["options"] = items.join(",").into();
}
