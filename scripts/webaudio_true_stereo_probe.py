#!/usr/bin/env python3
"""Verify four-channel true-stereo ConvolverNode routing in final AAC."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
from pathlib import Path

import numpy as np


RATE=48_000


def amplitude(samples:np.ndarray,start:float,end:float,frequency:float)->float:
    segment=samples[round(start*RATE):round(end*RATE)]
    indices=np.arange(segment.size)
    return float(abs(np.sum(segment*np.exp(-2j*np.pi*frequency*indices/RATE)))*2/segment.size)


def main()->None:
    parser=argparse.ArgumentParser()
    parser.add_argument("--cli",default="target/release/rweave.exe")
    parser.add_argument("--ffmpeg",default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe")
    parser.add_argument("--output-dir",default="target/evidence/webaudio-true-stereo")
    parser.add_argument("--result",default="docs/results/webaudio-true-stereo.json")
    arguments=parser.parse_args()
    root=Path(__file__).resolve().parents[1]
    cli=(root/arguments.cli).resolve();ffmpeg=(root/arguments.ffmpeg).resolve();ffprobe=ffmpeg.with_name("ffprobe.exe")
    output_dir=(root/arguments.output_dir).resolve();output_dir.mkdir(parents=True,exist_ok=True)
    for required in (cli,ffmpeg,ffprobe):
        if not required.exists():raise RuntimeError(f"missing prerequisite: {required}")
    page=output_dir/"page.html"
    page.write_text("""<!doctype html><html><head><style>
    html,body{margin:0;width:100%;height:100%;background:#111827;overflow:hidden}
    #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#f6ad55}
    </style></head><body><div id="box"></div><script>
    const context=new AudioContext();
    const input=context.createBuffer(2,2400,48000),left=input.getChannelData(0),right=input.getChannelData(1);
    for(let i=0;i<input.length;i++){const t=i/48000;left[i]=0.4*Math.sin(2*Math.PI*660*t);right[i]=0.2*Math.sin(2*Math.PI*1320*t);}
    const ir=context.createBuffer(4,5761,48000);
    ir.getChannelData(0)[1440]=0.5;ir.getChannelData(1)[2880]=0.25;ir.getChannelData(2)[4320]=0.75;ir.getChannelData(3)[5760]=1.0;
    const source=context.createBufferSource(),convolver=context.createConvolver();
    if(ir.numberOfChannels!==4||!(convolver instanceof ConvolverNode))throw new Error('true-stereo construction failed');
    convolver.normalize=false;convolver.buffer=ir;source.buffer=input;source.connect(convolver);convolver.connect(context.destination);source.start(0.2);source.stop(0.25);
    if(convolver.buffer!==ir)throw new Error('true-stereo buffer assignment drifted');
    globalThis.__rw_set_time=seconds=>{document.getElementById('box').style.left=Math.round(20+seconds*40)+'px';};
    </script></body></html>""",encoding="utf-8")
    video=output_dir/"output.mp4";started=time.perf_counter()
    encoded=subprocess.run([str(cli),"render-web","--input",str(page),"--output",str(video),"--width","160","--height","90","--fps","10","--frames","6","--ffmpeg",str(ffmpeg)],check=True,capture_output=True,text=True,timeout=60)
    wall_ms=(time.perf_counter()-started)*1000;receipt=json.loads(encoded.stdout)
    metadata=json.loads(subprocess.check_output([str(ffprobe),"-v","error","-show_entries","format=duration,size:stream=codec_type,codec_name,width,height,nb_frames,sample_rate,channels,duration","-of","json",str(video)],timeout=30))
    streams={stream["codec_type"]:stream for stream in metadata["streams"]}
    stereo=np.frombuffer(subprocess.check_output([str(ffmpeg),"-v","error","-i",str(video),"-vn","-ar",str(RATE),"-f","f32le","-"],timeout=30),dtype="<f4").reshape(-1,2)
    left_out=stereo[:,0];right_out=stereo[:,1]
    metrics={
        "left_660hz_from_ir0":amplitude(left_out,0.23,0.28,660),
        "left_1320hz_during_ir0_residual":amplitude(left_out,0.23,0.28,1320),
        "right_660hz_from_ir1":amplitude(right_out,0.26,0.31,660),
        "right_1320hz_during_ir1_residual":amplitude(right_out,0.26,0.31,1320),
        "left_1320hz_from_ir2":amplitude(left_out,0.29,0.34,1320),
        "left_660hz_during_ir2_residual":amplitude(left_out,0.29,0.34,660),
        "right_1320hz_from_ir3":amplitude(right_out,0.32,0.37,1320),
        "right_660hz_during_ir3_residual":amplitude(right_out,0.32,0.37,660),
    }
    checks={
        "video_stream":streams["video"]["nb_frames"]=="6" and streams["video"]["duration"]=="0.600000",
        "audio_stream":streams["audio"]["codec_name"]=="aac" and streams["audio"]["sample_rate"]=="48000" and streams["audio"]["channels"]==2,
        "sample_count":stereo.shape[0]==round(0.6*RATE),
        "left_input_to_left_output":abs(metrics["left_660hz_from_ir0"]-0.2)<0.025,
        "left_to_left_rejects_right_input":metrics["left_1320hz_during_ir0_residual"]<0.025,
        "left_input_to_right_output":abs(metrics["right_660hz_from_ir1"]-0.1)<0.02,
        "left_to_right_rejects_right_input":metrics["right_1320hz_during_ir1_residual"]<0.02,
        "right_input_to_left_output":abs(metrics["left_1320hz_from_ir2"]-0.15)<0.02,
        "right_to_left_rejects_left_input":metrics["left_660hz_during_ir2_residual"]<0.02,
        "right_input_to_right_output":abs(metrics["right_1320hz_from_ir3"]-0.2)<0.025,
        "right_to_right_rejects_left_input":metrics["right_660hz_during_ir3_residual"]<0.025,
    }
    if not all(checks.values()):raise RuntimeError(f"True-stereo checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}")
    parallel_video=output_dir/"output-workers2.mp4";parallel_args=list(encoded.args);parallel_args[parallel_args.index(str(video))]=str(parallel_video);ffmpeg_index=parallel_args.index("--ffmpeg");parallel_args[ffmpeg_index:ffmpeg_index]=["--workers","2"]
    parallel=subprocess.run(parallel_args,check=True,capture_output=True,text=True,timeout=60)
    serial_hash=hashlib.sha256(video.read_bytes()).hexdigest();parallel_hash=hashlib.sha256(parallel_video.read_bytes()).hexdigest();checks["multi_worker_byte_identical"]=serial_hash==parallel_hash
    if not checks["multi_worker_byte_identical"]:raise RuntimeError("two-worker true-stereo output differs")
    report={"generated_at":time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime()),"schema":"renderweave.webaudio-true-stereo-probe.v1","cli":arguments.cli,"video":streams["video"],"audio":streams["audio"],"format":metadata["format"],"decoded_sample_frames":int(stereo.shape[0]),"metrics":metrics,"checks":checks,"receipt":receipt,"multi_worker":{"workers":2,"receipt":json.loads(parallel.stdout),"sha256":parallel_hash,"byte_identical_to_single_worker":serial_hash==parallel_hash},"external_wall_ms_including_process_start":wall_ms,"boundary":"Four-channel AudioBuffer used as a true-stereo impulse response: IR0 L-to-L, IR1 L-to-R, IR2 R-to-L and IR3 R-to-R with 30/60/90/120 ms taps. Quad AudioBufferSource downmix and normalization scale are unit-tested; browser-identical floating point is not claimed."}
    result_path=(root/arguments.result).resolve();result_path.parent.mkdir(parents=True,exist_ok=True);result_path.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8");print(json.dumps(report,indent=2))


if __name__=="__main__":main()
