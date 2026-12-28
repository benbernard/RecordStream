// Only Cargo's test executable exposes this entry point. The assertions and
// their data come from upstream Bun tests, with no legacy recs on PATH.
export function unit(method:string,...params:any[]){
  const p=Bun.spawnSync([process.env.RECS_UNITS!,"--exact","upstream_api","--nocapture"],{
    stdin:Buffer.from(JSON.stringify({method,params})),timeout:10000,
    env:{...process.env,RECS_TEST_QUERY:"1"}
  });
  if(p.stderr.length)process.stderr.write(p.stderr);
  if(p.exitCode)throw Error("Native test helper failed: "+method);
  const match=/RECS_TEST_RESULT=(.*)$/m.exec(p.stdout.toString());
  if (!match)throw Error("Missing native response for "+method);
  return JSON.parse(match[1]!);
}
export const getAliasesPath=unit.bind(null,"getAliasesPath");
export const loadAliases=unit.bind(null,"loadAliases");
export const saveAliases=unit.bind(null,"saveAliases");
export const getAlias=(...args:any[])=>unit("getAlias",...args)??undefined;
export const setAlias=unit.bind(null,"setAlias");
export const removeAlias=unit.bind(null,"removeAlias");
export const resolveAlias=unit.bind(null,"resolveAlias");

export const loadAllDocs=unit.bind(null,"loadAllDocs");
export const loadDocForCommand=(name:string)=>unit("loadDocForCommand",name)??undefined;
export const docToHelpText=unit.bind(null,"docToHelpText");
export const formatCommandList=()=>{
  const p=Bun.spawnSync([process.env.RECS_BINARY!,"--ts","help"]);
  if(p.exitCode || p.stderr.toString()!=="recs-backend=rust\n")throw Error("native help failed");
  return p.stdout.toString();
};
