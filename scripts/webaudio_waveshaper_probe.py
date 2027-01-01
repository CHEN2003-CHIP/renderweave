#!/usr/bin/env python3
"""Verify WaveShaper curve harmonics and oversampling alias reduction in AAC."""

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
    parser.add_argument("--output-dir",default="target/evidence/webaudio-waveshaper")
    parser.add_argument("--result",default="docs/results/webaudio-waveshaper.json")
    arguments=parser.parse_args();root=Path(__file__).resolve().parents[1]
    cli=(root/arguments.cli).resolve();ffmpeg=(root/arguments.ffmpeg).resolve();ffprobe=ffmpeg.with_name("ffprobe.exe");output_dir=(root/arguments.output_dir).resolve();output_dir.mkdir(parents=True,exist_ok=True)
    for required in (cli,ffmpeg,ffprobe):
        if not required.exists():raise RuntimeError(f"missing prerequisite: {required}")
    page=output_dir/"page.html"
    page.write_text("""<!doctype html><html><head><style>
    html,body{margin:0;width:100%;height:100%;background:#141225;overflow:hidden}
    #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#f687b3}
    </style></head><body><div id="box"></div><script>
    const context=new AudioContext();
    function curve(){const values=new Float32Array(101);for(let i=0;i<values.length;i++){const x=-1+2*i/100;values[i]=Math.tanh(4*x);}return values;}
    function run(frequency,start,oversample){
      const oscillator=context.createOscillator(),gain=context.createGain(),shaper=context.createWaveShaper();
      if(!(shaper instanceof WaveShaperNode)||shaper.curve!==null||shaper.oversample!=='none')throw new Error('WaveShaper defaults drifted');
      oscillator.frequency.value=frequency;gain.gain.value=0.8;shaper.curve=curve();shaper.oversample=oversample;
      oscillator.connect(gain);gain.connect(shaper);shaper.connect(context.destination);oscillator.start(start);oscillator.stop(start+0.5);
    }
    run(440,0.1,'none');
    run(10000,0.8,'none');run(10000,1.5,'2x');run(10000,2.2,'4x');
    globalThis.__rw_set_time=seconds=>{document.getElementById('box').style.left=Math.round(20+seconds*40)+'px';};
    </script></body></html>""",encoding="utf-8")
    video=output_dir/"output.mp4";started=time.perf_counter()
    encoded=subprocess.run([str(cli),"render-web","--input",str(page),"--output",str(video),"--width","160","--height","90","--fps","10","--frames","29","--ffmpeg",str(ffmpeg)],check=True,capture_output=True,text=True,timeout=60)
    wall_ms=(time.perf_counter()-started)*1000;receipt=json.loads(encoded.stdout)
    metadata=json.loads(subprocess.check_output([str(ffprobe),"-v","error","-show_entries","format=duration,size:stream=codec_type,codec_name,width,height,nb_frames,sample_rate,channels,duration","-of","json",str(video)],timeout=30));streams={stream["codec_type"]:stream for stream in metadata["streams"]}
    stereo=np.frombuffer(subprocess.check_output([str(ffmpeg),"-v","error","-i",str(video),"-vn","-ar",str(RATE),"-f","f32le","-"],timeout=30),dtype="<f4").reshape(-1,2);mono=stereo.mean(axis=1)
    metrics={
      "soft_clip_440hz":amplitude(mono,0.15,0.55,440),"soft_clip_1320hz_third":amplitude(mono,0.15,0.55,1320),"soft_clip_2200hz_fifth":amplitude(mono,0.15,0.55,2200),
      "none_10khz":amplitude(mono,0.95,1.35,10000),"none_alias_2khz":amplitude(mono,0.95,1.35,2000),
      "twice_10khz":amplitude(mono,1.65,2.05,10000),"twice_alias_2khz":amplitude(mono,1.65,2.05,2000),
      "four_10khz":amplitude(mono,2.35,2.75,10000),"four_alias_2khz":amplitude(mono,2.35,2.75,2000),
    }
    checks={
      "video_stream":streams["video"]["nb_frames"]=="29" and streams["video"]["duration"]=="2.900000",
      "audio_stream":streams["audio"]["codec_name"]=="aac" and streams["audio"]["sample_rate"]=="48000" and streams["audio"]["channels"]==2,
      "sample_count":stereo.shape[0]==round(2.9*RATE),
      "soft_clip_fundamental":metrics["soft_clip_440hz"]>0.65,
      "soft_clip_third_harmonic":metrics["soft_clip_1320hz_third"]>0.08,
      "soft_clip_fifth_harmonic":metrics["soft_clip_2200hz_fifth"]>0.02,
      "alias_exists_without_oversampling":metrics["none_alias_2khz"]>0.005,
      "two_times_reduces_alias":metrics["twice_alias_2khz"]<metrics["none_alias_2khz"]*0.4,
      "four_times_reduces_alias":metrics["four_alias_2khz"]<metrics["none_alias_2khz"]*0.4,
      "two_times_preserves_fundamental":abs(metrics["twice_10khz"]/metrics["none_10khz"]-1)<0.25,
      "four_times_preserves_fundamental":abs(metrics["four_10khz"]/metrics["none_10khz"]-1)<0.25,
    }
    if not all(checks.values()):raise RuntimeError(f"WaveShaper checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}")
    parallel_video=output_dir/"output-workers2.mp4";parallel_args=list(encoded.args);parallel_args[parallel_args.index(str(video))]=str(parallel_video);i=parallel_args.index("--ffmpeg");parallel_args[i:i]=["--workers","2"];parallel=subprocess.run(parallel_args,check=True,capture_output=True,text=True,timeout=60)
    serial_hash=hashlib.sha256(video.read_bytes()).hexdigest();parallel_hash=hashlib.sha256(parallel_video.read_bytes()).hexdigest();checks["multi_worker_byte_identical"]=serial_hash==parallel_hash
    if not checks["multi_worker_byte_identical"]:raise RuntimeError("two-worker WaveShaper output differs")
    report={"generated_at":time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime()),"schema":"renderweave.webaudio-waveshaper-probe.v1","cli":arguments.cli,"video":streams["video"],"audio":streams["audio"],"format":metadata["format"],"decoded_sample_frames":int(stereo.shape[0]),"metrics":metrics,"checks":checks,"receipt":receipt,"multi_worker":{"workers":2,"receipt":json.loads(parallel.stdout),"sha256":parallel_hash,"byte_identical_to_single_worker":serial_hash==parallel_hash},"external_wall_ms_including_process_start":wall_ms,"boundary":"tanh-shaped 101-point curves with none, 2x and 4x Blackman-windowed sinc FIR oversampling. Low-frequency odd harmonics and high-frequency 10 kHz alias suppression are measured in final AAC; exact browser filter parity is not claimed."}
    result=(root/arguments.result).resolve();result.parent.mkdir(parents=True,exist_ok=True);result.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8");print(json.dumps(report,indent=2))


if __name__=="__main__":main()
