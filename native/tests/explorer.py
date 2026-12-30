#!/usr/bin/env python3
"""Run upstream Explorer assertions with a standalone Rust test executable."""
import os, re, shutil, tempfile, subprocess, argparse, json
from pathlib import Path
from cli import ROOT,rust_tests

def release_binary():
    """Use Cargo's build result, including when CARGO_TARGET_DIR is set."""
    command = ["cargo", "build", "--locked", "--release", "--bin", "recs",
               "--manifest-path", str(ROOT / "native/Cargo.toml"), "--message-format=json"]
    artifacts = subprocess.check_output(command, text=True).splitlines()
    return next(Path(obj["executable"]) for obj in map(json.loads, artifacts) if obj.get("executable"))

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--units",type=Path)
    p.add_argument("--binary",type=Path,help="native recs to run user snippets as in the UI")
    p.add_argument("--report",type=Path)
    p.add_argument("--filter",default=".")
    opts=p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        shutil.copy2(opts.units or rust_tests(),d/"units")
        for path in ("units.ts","explorer.ts"):
            shutil.copy2(Path(__file__).with_name(path),d/path)
        sdk=(ROOT/"native/snippets/worker.js").read_text().split("async function main()")[0]
        (d/"sdk.js").write_text(sdk+"\nexport {Record};\n")
        env=dict(HOME=tmp,PATH=tmp,NO_COLOR="1",TZ="UTC",RUN_SLOW="1",RECS_UNITS=str(d/"units"))
        # A caller supplying an older test executable must explicitly select
        # its companion CLI. Never silently pick up an unrelated local build.
        binary=opts.binary
        if not binary and not opts.units:
            binary=release_binary()
        if binary:
            env["RECS_EXPLORER_BINARY"]=str(binary.resolve(strict=True))
        print("Explorer snippet runner", env.get("RECS_EXPLORER_BINARY", "in-process (--units only)"), flush=True)
        # Keep Perl off this isolated PATH. Only explicitly supplied user
        # expressions in the upstream examples need a snippet runtime.
        for lang in ("node","python3"):
            if exe:=shutil.which(lang):env["RECS_SNIPPET_"+lang.upper()]=exe
        tests=[]
        for source in sorted((ROOT/"tests/explorer").glob("*/*.test.ts")):
            name=str(source.relative_to(ROOT))
            if not re.search(opts.filter,name):continue
            if source.stem.split(".")[0] in ("wiring","tui-smoke"):continue
            target=d/name
            target.parent.mkdir(parents=True,exist_ok=True)
            text=re.sub(r'from "\.\./\.\./\.\./src/[^"]+"','from "../../../explorer.ts"',source.read_text())
            if source.name=="add-stage-modal-preview.test.ts":
                text=text[:text.index("function computeColumnWidths")]+'import {computeColumnWidths,flattenRecord} from "../../../explorer.ts";\n'+text[text.index("// ── Tests"):]
                text=text.replace("../../../src/explorer/components/modals/AddStageModal.tsx","../../../explorer.ts")
            if source.name=="cache-manager.test.ts":
                text=text.replace("/tmp/recs-explorer-cache-test",str(d/"spill-test"))
            if source.name=="smoke.test.ts":
                # Inspect the native application's help entries and match arms.
                editor=ROOT/"native/src/explorer"
                ui=(editor/"ui.rs").read_text()+"\n"+"\n".join(p.read_text() for p in sorted((editor/"ui").glob("*.rs")))
                keys=set(re.findall(r"K::Char\('([^']+)'",ui))
                for group in re.findall(r"K::Char\(([^)]*)\)",ui):
                    keys.update(re.findall(r"'(.)'",group))
                keys.update(k.lower() for k in re.findall(r"K::(Tab|Enter|Esc|Up|Down|Left|Right)",ui))
                entries=re.findall(r'\(\s*"([^"]+)",\s*"([^"]+)"',ui.split("const HELP:")[1].split("];")[0])
                start=text.index("    // Read HelpPanel source")
                end=text.index("    // Verify coverage:",start)
                text=text[:start]+f"""    const keyBindings={json.dumps([dict(keys=k.split(),description=d) for k,d in entries])};
    expect(keyBindings.length).toBeGreaterThan(0);
    const handledKeys=new Set({json.dumps(sorted(keys))});
"""+text[end:]
            target.write_text(text)
            tests.append(name)
        proc=subprocess.run([shutil.which("bun"),"test","--timeout","30000",*tests],env=env,cwd=d,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
        print(proc.stdout,end="")
        results=[]
        for line in proc.stdout.splitlines():
            if line.endswith(".test.ts:"):source=line[:-1]
            elif m:=re.match(r"^\((pass|fail)\) (.+?)(?: \[[0-9.]+ms\])?$",line):
                results.append(dict(source=source,case=m[2],command="explorer",error="" if m[1]=="pass" else m[1]))
        if opts.report:opts.report.write_text(json.dumps(results,indent=2)+"\n")
        return proc.returncode or int(not results)

if __name__=="__main__":raise SystemExit(main())
