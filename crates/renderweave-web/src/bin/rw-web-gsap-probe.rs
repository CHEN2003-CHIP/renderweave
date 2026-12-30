//! Experimental probe that loads the unmodified GSAP browser build in `QuickJS`.

use std::env;
use std::fs;

use renderweave_web::{ScriptedWebDocument, WebRenderOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if arguments.len() != 2 {
        return Err("usage: rw-web-gsap-probe <gsap.min.js>".into());
    }
    let gsap = fs::read_to_string(&arguments[1])?;
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #08121c; }
      .box { position: absolute; left: 20px; top: 25px; width: 40px; height: 30px; background: #f97316; }
    </style></head><body><div class="box"></div></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 80,
        },
    )?;
    document.execute(&gsap)?;
    document.execute(
        "if (__rw_console_warnings.length) throw new Error(__rw_console_warnings.join(' | '))",
    )?;
    document.execute(
        r"
        globalThis.timeline = gsap.timeline({ paused: true });
        timeline.to('.box', { x: 90, duration: 1, ease: 'none' }, 0);
        timeline.seek(0);
        ",
    )?;
    let start = document.render_at_time(0.0)?;
    document.execute("timeline.seek(0.5)")?;
    document.execute(
        "if (__rw_console_warnings.length) throw new Error(__rw_console_warnings.join(' | '))",
    )?;
    let middle = document.render_at_time(0.5)?;
    document.execute("timeline.seek(1)")?;
    let end = document.render_at_time(1.0)?;
    if start == middle || middle == end {
        return Err("GSAP timeline did not change rendered frames".into());
    }
    println!("GSAP 3.15.0 timeline changed Blitz/Vello pixels at t=0, 0.5, 1");
    Ok(())
}
