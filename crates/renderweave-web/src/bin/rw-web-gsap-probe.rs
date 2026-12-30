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
      .box { position: absolute; left: 20px; top: 25px; width: 40px; height: 30px; background: #f97316; transform: translateX(10px); }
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
        "if (__rw_console_messages.length) throw new Error(__rw_console_messages.join(' | '))",
    )?;
    document.execute(
        r"
        const __rw_assert_rect = expectedX => {
            const rect = document.querySelector('.box').getBoundingClientRect();
            if (Math.abs(rect.x - expectedX) > 0.02 || Math.abs(rect.y - 25) > 0.02 ||
                Math.abs(rect.width - 40) > 0.02 || Math.abs(rect.height - 30) > 0.02) {
                throw new Error('unexpected box rect: ' + JSON.stringify(rect));
            }
            return rect;
        };
        if (document.querySelector('.box').getBoundingClientRect().x !== 30) {
            throw new Error('Blitz CSSOM did not include the cascade transform');
        }
        globalThis.timeline = gsap.timeline({ paused: true });
        timeline.to('.box', { x: 90, duration: 1, ease: 'none' }, 0);
        timeline.seek(0);
        __rw_assert_rect(30);
        ",
    )?;
    let start = document.render_at_time(0.0)?;
    document.execute("timeline.seek(0.5)")?;
    document.execute(
        "if (__rw_console_messages.length) throw new Error(__rw_console_messages.join(' | ')); __rw_assert_rect(70);",
    )?;
    let middle = document.render_at_time(0.5)?;
    document.execute("timeline.seek(1)")?;
    document.execute("__rw_assert_rect(110)")?;
    let end = document.render_at_time(1.0)?;
    if start == middle || middle == end {
        return Err("GSAP timeline did not change rendered frames".into());
    }
    println!(
        "GSAP 3.15.0 read computed translateX(10px) and moved the Blitz box 30 -> 70 -> 110 with distinct Vello pixels"
    );
    Ok(())
}
