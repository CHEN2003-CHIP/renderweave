#!/usr/bin/env node
// Paired A/B comparison for baseline and candidate encoder binaries at a fixed worker count.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),"..");
const argument=(name,fallback)=>{const index=process.argv.indexOf(name);return index>=0&&index+1<process.argv.length?process.argv[index+1]:fallback;};
const pairs=Number.parseInt(argument("--pairs","10"),10);
const workers=Number.parseInt(argument("--workers","1"),10);
const baseline=path.resolve(root,argument("--baseline","target/bench/ab-binaries/rweave-baseline.exe"));
const candidate=path.resolve(root,argument("--candidate","target/bench/ab-binaries/rweave-pipelined.exe"));
const ffmpeg=path.resolve(root,argument("--ffmpeg","target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe"));
const fixture=path.join(root,"fixtures/web/webaudio-rich/index.html"),gsap=path.join(root,"target/e2e/gsap.min.js");
const workRoot=path.resolve(root,argument("--work-dir","target/bench/encode-pipeline-ab"));
const resultPath=path.resolve(root,argument("--result","target/bench/encode-pipeline-ab.json"));
if(!Number.isSafeInteger(pairs)||pairs<1)throw new Error("--pairs must be positive");
if(!Number.isSafeInteger(workers)||workers<1)throw new Error("--workers must be positive");
for(const required of [baseline,candidate,ffmpeg,fixture,gsap])if(!fs.existsSync(required))throw new Error(`missing prerequisite: ${required}`);
const sha256=value=>createHash("sha256").update(value).digest("hex");
const median=values=>{const sorted=[...values].sort((a,b)=>a-b);return sorted.length%2?sorted[(sorted.length-1)/2]:(sorted[sorted.length/2-1]+sorted[sorted.length/2])/2;};

fs.mkdirSync(workRoot,{recursive:true});
const records=[];
for(let pair=1;pair<=pairs;pair++){
  const order=pair%2?["baseline","pipelined"]:["pipelined","baseline"];
  for(const arm of order){
    const run=path.join(workRoot,`pair-${String(pair).padStart(2,"0")}-${arm}`);
    fs.mkdirSync(run,{recursive:true});
    fs.copyFileSync(fixture,path.join(run,"index.html"));fs.copyFileSync(gsap,path.join(run,"gsap.min.js"));
    const output=path.join(run,"output.mp4"),binary=arm==="baseline"?baseline:candidate;
    const started=performance.now();
    const child=spawnSync(binary,["render-web","--input",path.join(run,"index.html"),"--output",output,"--width","640","--height","360","--fps","24","--frames","72","--workers",String(workers),"--ffmpeg",ffmpeg,"--preset","medium","--crf","18"],{cwd:run,encoding:"utf8",timeout:300000,windowsHide:true});
    const wallMs=Math.round(performance.now()-started);
    if(child.status!==0||!fs.existsSync(output))throw new Error(`${arm} pair ${pair} failed: ${child.error||child.stderr||child.stdout}`);
    const receipt=JSON.parse(child.stdout),digest=sha256(fs.readFileSync(output));
    records.push({pair,arm,order:order.join(" then "),wall_ms:wallMs,receipt_elapsed_ms:receipt.elapsed_ms,bytes:receipt.bytes,sha256:digest});
    process.stderr.write(`pair ${pair}/${pairs} ${arm}: wall ${wallMs}ms receipt ${receipt.elapsed_ms}ms ${digest.slice(0,12)}\n`);
  }
}
const armRecords=arm=>records.filter(record=>record.arm===arm).sort((a,b)=>a.pair-b.pair);
const baselineRecords=armRecords("baseline"),pipelinedRecords=armRecords("pipelined");
const differences=baselineRecords.map((record,index)=>pipelinedRecords[index].receipt_elapsed_ms-record.receipt_elapsed_ms);
const wallDifferences=baselineRecords.map((record,index)=>pipelinedRecords[index].wall_ms-record.wall_ms);
const hashes=[...new Set(records.map(record=>record.sha256))];
const summary=values=>({median:median(values),minimum:Math.min(...values),maximum:Math.max(...values)});
const report={
  schema:"renderweave.encode-pipeline-ab.v1",generated_at:new Date().toISOString(),pairs,
  controls:{same_fixture:true,workers,preset:"medium",crf:18,frames:72,order:"alternating AB/BA fresh processes"},
  baseline:{binary:path.relative(root,baseline).replaceAll("\\","/"),sha256:sha256(fs.readFileSync(baseline)),receipt_ms:summary(baselineRecords.map(record=>record.receipt_elapsed_ms)),wall_ms:summary(baselineRecords.map(record=>record.wall_ms))},
  pipelined:{binary:path.relative(root,candidate).replaceAll("\\","/"),sha256:sha256(fs.readFileSync(candidate)),receipt_ms:summary(pipelinedRecords.map(record=>record.receipt_elapsed_ms)),wall_ms:summary(pipelinedRecords.map(record=>record.wall_ms))},
  paired_delta:{candidate_minus_baseline_receipt_ms:{median:median(differences),minimum:Math.min(...differences),maximum:Math.max(...differences),values:differences},candidate_minus_baseline_wall_ms:{median:median(wallDifferences),minimum:Math.min(...wallDifferences),maximum:Math.max(...wallDifferences),values:wallDifferences}},
  outputs:{all_sha256_identical:hashes.length===1,sha256:hashes[0]},records,
};
fs.mkdirSync(path.dirname(resultPath),{recursive:true});fs.writeFileSync(resultPath,`${JSON.stringify(report,null,2)}\n`);
process.stdout.write(`${JSON.stringify({result:path.relative(root,resultPath).replaceAll("\\","/"),baseline:report.baseline,pipelined:report.pipelined,paired_delta:report.paired_delta,outputs:report.outputs},null,2)}\n`);
if(hashes.length!==1)process.exitCode=1;
