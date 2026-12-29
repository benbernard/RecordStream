#!/usr/bin/env python3
"""Source-only React tests and their corresponding Rust wiring checks.

The upstream tests walk source trees. They never launch a JS edition of recs.
Retain them verbatim, and separately inspect the production Rust module tree,
call sites and terminal handlers. The tmux tests cover actual rendering.
"""
import argparse,json,re,shutil,subprocess,os
from pathlib import Path
from cli import ROOT

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--report", type=Path)
    a=p.parse_args()
    source="tests/explorer/integration/wiring.test.ts"
    proc=subprocess.run([shutil.which("bun"),"test",source],cwd=ROOT,env=dict(os.environ,NO_COLOR="1"),text=True,capture_output=True,check=True)
    cases=re.findall(r"^\(pass\) (.+?)(?: \[[0-9.]+ms\])?$",proc.stdout+proc.stderr,re.M)
    rust=ROOT/"native/src/explorer"
    files={p.stem:p.read_text() for p in rust.glob("*.rs") if p.stem!="test_api"}
    entry=files["mod"]
    assert "explorer::run(" in (rust.parent/"main.rs").read_text()
    modules=set(re.findall(r"^mod (\w+);$",entry,re.M))
    assert modules==set(files)-{"mod"} and "ui::run(" in entry
    ui={p.stem:p.read_text() for p in (rust/"ui").glob("*.rs")}
    assert set(ui)==set(re.findall(r"^mod (\w+);$",files["ui"],re.M))
    files["ui"]+="\n"+"\n".join(ui.values())
    features={
        "useExecution":"jobs::pipeline(","useAutoSave":"session::save(","useUndoRedo":"reduce(",
        "useVimIntegration":"vim::process(","WelcomeScreen":"Welcome to recs explorer",
        "TitleBar":"recs explorer","PipelineBar":"self.pipeline(","ForkTabs":"self.branches(",
        "InspectorPanel":"self.inspector(","StatusBar":"self.footer(","InspectorHeader":"{badge}Inspector · ",
        "RecordView":"serde_json::to_string_pretty(","RecordTable":"inspect::widths(",
        "SchemaView":'self.meta()["schema"]',"AddStageModal":"self.open(Add)",
        "EditStageModal":"self.open(Edit)","ConfirmDialog":"self.open(Delete)",
        "HelpPanel":"self.open(Help)","ExportPicker":"self.open(Export)",
        "ForkManager":"self.manager(Forks)","InputSwitcher":"self.manager(Inputs)",
        "LargeFileWarning":"self.open(Large)","SessionPicker":"session::sessions(",
        "SaveSessionModal":"self.name_session(","RecordDetail":"inspect::tree(",
        "FieldSpotlight":"self.open(Spotlight)","reducer.ts":"reduce(","selectors.ts":"self.current()",
        "serialization.ts":"command::export(","undo.ts":'"UNDO"',"types.ts":"Value as V",
        "executor.ts":"worker.run(","input-loader.ts":"Page::read(",
        "intercept-receiver.ts":"data::scan(","session-manager.ts":"session::restore(",
        "auto-save.ts":"session::save(","session-cache-store.ts":"cache_read(&dir, m)",
        "file-detect.ts":"search::detect(","fuzzy-match.ts":"search::matches(",
        "getCursorStage":'["cursorStageId"]',"getCursorOutput":"output(","getActivePath":"path(",
        "getDownstreamStages":"invalidate(s, &ids[","getEnabledStages":'cfg["enabled"]',
    }
    exceptional={
        "App.tsx":"main calls explorer::run and the editor",
        "reports":"Every Rust editor module is declared from mod.rs",
        "usePipeline.ts":"No React hook in Rust. The editor invokes reduce directly.",
        "cache-manager.ts":"Rust actively uses the cache policy when persisting results.",
    }
    results=[]
    for label in cases:
        name=label.split(" > ")[-1].split()[0]
        src=files["ui"]
        if name=="InspectorHeader":
            # Full and narrow titles both have to include the stage status or count.
            src=ui["render"]
            assert "{heading}{} · {description}" in src and "{heading}{description}" in src
        if name in ("executor.ts","intercept-receiver.ts"):src=files["jobs"]
        if name=="session-cache-store.ts":src=files["session"]
        if name in ("getDownstreamStages","getEnabledStages"):src=files["model"]
        if name in exceptional:
            if name=="usePipeline.ts":assert "reduce(" in src
            if name=="cache-manager.ts":assert "cache::retain(" in files["session"]
            check=exceptional[name]
        else:
            check=features[name]
            assert check in src,(name,check)
        results.append(dict(source=source,case=label,command="explorer",method="source",check=check,error=""))
    assert len(results)==56,len(results)
    print(f"{len(results)} upstream source assertions paired with Rust module and call-site checks")
    if a.report:a.report.write_text(json.dumps(results,indent=2)+"\n")

if __name__=="__main__":main()
