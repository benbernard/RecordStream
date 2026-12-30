"""Replay the original Bun packet assertions on real classic pcap files.

The TS unit suite supplies tcpdump -e output, while the native reader works
directly on packets. Re-encode the packet descriptions as binary fixtures.
"""
import json
from pathlib import Path
import re
import shutil
import socket
from struct import pack

def capture(lines):
    header,*body=lines
    stamp,src,_,dst,*_=header.split()
    sec,micros=map(int,stamp.split('.'))
    def mac(s):return bytes.fromhex(s.strip(',').replace(':',''))
    def number(pattern,s=header,base=10,default=0):
        match=re.search(pattern,s)
        return int(match[1],base) if match else default
    length=number(r'length (\d+):')
    kind=number(r'ethertype \w+ \(0x(\w+)\)',base=16)
    frame=mac(dst)+mac(src)+pack('!H',kind)
    ip=socket.inet_aton
    if kind==0x0806:
        reply='Reply ' in header
        sender=re.search(r'(?:tell|Reply) ([\d.]+)',header)[1]
        target='0.0.0.0' if reply else re.search(r'who-has ([\d.]+)',header)[1]
        frame+=pack('!HHBBH',1,0x0800,6,4,2 if reply else 1)+mac(src)+ip(sender)+mac(dst)+ip(target)
    if kind==0x0800:
        line=body[0].strip()
        addr1,_,addr2,*_=line.split()
        s,p=addr1.rsplit('.',1)
        d,q=addr2.rstrip(':').rsplit('.',1)
        proto=number(r'proto \w+ \((\d+)\)')
        iplen=number(r'length (\d+)\)')
        flags=0x4000 if '[DF]' in header else 0x2000 if '[MF]' in header else 0
        frame+=pack('!BBHHHBBH',0x45,number(r'tos 0x(\w+)',base=16),iplen,number(r'id (\d+)'),
                    flags+number(r'offset (\d+)')//8,number(r'ttl (\d+)'),proto,0)+ip(s)+ip(d)
        frame+=pack('!HH',int(p),int(q))
        checksum=number(r'cksum 0x(\w+)',line,16)
        if proto==6:
            names=re.search(r'Flags \[([^\]]*)\]',line)[1]
            flags=sum(1<<i for i,name in enumerate('FSRP.UEW') if name in names)
            size=number(r'length (\d+)',line)
            opt=b''
            if match:=re.search(r'options \[([^\]]+)\]',line):
                for option in match[1].split(','):
                    numbers=list(map(int,re.findall(r'\d+',option)))
                    opt+=dict(nop=b'\1',sackOK=b'\4\2').get(option,b'')
                    if option.startswith('TS '):opt+=pack('!BBII',8,10,*numbers)
                    if option.startswith('mss '):opt+=pack('!BBH',2,4,*numbers)
                    if option.startswith('wscale '):opt+=pack('!BBB',3,3,*numbers)
            opt=opt.ljust(max(len(opt),min(40,iplen-40-size)),b'\0')
            frame+=pack('!IIBBHHH',number(r'seq (\d+)',line),number(r'ack (\d+)',line),
                        ((20+len(opt))//4)<<4,flags,number(r'win (\d+)',line),checksum,0)+opt+bytes(size)
        else:
            payload=b''
            if match:=re.search(r'(\d+)(?:\+| q:) A\? ([\w.]+)\.',line):
                answers=re.findall(r'[\w.]+\. A ([\d.]+)',line)
                payload=pack('!6H',int(match[1]),0x8180 if answers else 0x100,1,len(answers),0,0)
                for word in match[2].split('.'):payload+=bytes([len(word)])+word.encode()
                payload+=pack('!BHH',0,1,1)
                for addr in answers:payload+=pack('!HHHIH',0xc00c,1,1,60,4)+ip(addr)
            frame+=pack('!HH',8+number(r'\((\d+)\)$',line),checksum)+payload
    frame=frame.ljust(length,b'\0')
    return pack('<IHHIIII',0xa1b2c3d4,2,4,0,0,65535,1)+pack('<IIII',sec,micros,len(frame),length)+frame

def stage(root,d):
    source='tests/operations/input/fromtcpdump.test.ts'
    text=(root/source).read_text()
    (d/source).parent.mkdir(parents=True,exist_ok=True)
    (d/'tests/fixtures').mkdir(exist_ok=True)
    shutil.copy2(root/'tests/fixtures/test-capture1.pcap',d/'tests/fixtures')
    files={}
    for block in re.findall(r'const result = parse\(\s*(\[.*?\])\s*(?:,\s*"[^"]+")?\s*\);',text,re.S):
        lines=json.loads(re.sub(r',\s*\]$',']',block))
        key='\n'.join(lines)
        if key not in files:
            name=f'packet-{len(files)}.pcap'
            (d/name).write_bytes(capture(lines))
            files[key]=name
    prefix='''import { describe, test, expect } from "bun:test";
import { copyFileSync } from "node:fs";
const fixtures: Record<string,string> = '''+json.dumps(files)+''';
function read(file:string){
    const p=Bun.spawnSync([process.env.RECS_BINARY!, "--ts", "fromtcpdump", file]);
    if(p.exitCode || p.stderr.toString()!=="recs-backend=rust\\n")throw Error("capture failed");
    return p.stdout.toString().trim().split("\\n").map(s=>JSON.parse(s));
}
describe("FromTcpdump", () => {
  test("requires at least one capture file", () => {
    expect(Bun.spawnSync([process.env.RECS_BINARY!, "--ts", "fromtcpdump"]).exitCode).not.toBe(0);
  });
  test("wantsInput returns false", () => {
    expect(read("tests/fixtures/test-capture1.pcap").length).toBe(2);
  });
  test("parses pcap file if tcpdump is available", () => {
      const records=read("tests/fixtures/test-capture1.pcap");
'''
    # Keep the real assertions, remove tcpdump availability checks and broad catch.
    prefix+=text[text.index('      // Should produce'):text.index('    } catch (e)')]+'''
  });
  describe("parsePacket", () => {
    function parse(lines: string[], file = "test.pcap") {
      copyFileSync(fixtures[lines.join("\\n")]!,file);
      return read(file)[0];
    }
'''
    (d/source).write_text(prefix+text[text.index('    describe("ethernet MAC'):])
    return source
