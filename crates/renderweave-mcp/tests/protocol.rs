#![allow(missing_docs)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/basic")
        .join(name)
}

#[test]
#[allow(clippy::too_many_lines)]
fn stdio_server_initializes_lists_tools_and_applies_a_patch() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let output = std::env::temp_dir().join(format!(
        "renderweave-mcp-{}-{nonce}.json",
        std::process::id()
    ));
    let preview = std::env::temp_dir().join(format!(
        "renderweave-mcp-{}-{nonce}.png",
        std::process::id()
    ));
    let web_preview = std::env::temp_dir().join(format!(
        "renderweave-mcp-web-{}-{nonce}.png",
        std::process::id()
    ));
    let web_video = std::env::temp_dir().join(format!(
        "renderweave-mcp-web-{}-{nonce}.mp4",
        std::process::id()
    ));
    let web_cache = std::env::temp_dir().join(format!(
        "renderweave-mcp-web-cache-{}-{nonce}",
        std::process::id()
    ));
    let web_html = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/ordinary.html");
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    let has_ffmpeg = ffmpeg.exists();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rweave-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut messages = vec![
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"patch_scene","arguments":{"scene_path":fixture("scene.json"),"patch":{"id":"accent","fill":[0,200,255,255]},"output_path":output}}}),
        serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"render_preview","arguments":{"scene_path":output,"output_path":preview,"frame":4}}}),
        serde_json::json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"render_web_preview","arguments":{"input_path":web_html,"output_path":web_preview,"width":160,"height":100,"time":0.25}}}),
    ];
    if has_ffmpeg {
        messages.push(serde_json::json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"render_web","arguments":{"input_path":web_html,"output_path":web_video,"width":64,"height":64,"fps":10,"frames":3,"workers":2,"preset":"ultrafast","ffmpeg":ffmpeg,"cache_dir":web_cache,"chunk_frames":2}}}));
    }
    {
        let stdin = child.stdin.as_mut().unwrap();
        for message in messages {
            writeln!(stdin, "{}", serde_json::to_string(&message).unwrap()).unwrap();
        }
    }
    drop(child.stdin.take());
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let responses: Vec<serde_json::Value> = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), if has_ffmpeg { 6 } else { 5 });
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "renderweave");
    assert_eq!(responses[1]["result"]["tools"].as_array().unwrap().len(), 8);
    assert_eq!(responses[2]["result"]["isError"], false);
    let receipt: serde_json::Value = serde_json::from_str(
        responses[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["changed_fields"], serde_json::json!(["fill"]));
    assert_eq!(responses[3]["result"]["isError"], false);
    let preview_receipt: serde_json::Value = serde_json::from_str(
        responses[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(preview_receipt["frame"], 4);
    assert_eq!(preview_receipt["width"], 160);
    assert_eq!(preview_receipt["height"], 100);
    let decoded = image::open(&preview).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (160, 100));
    assert_eq!(responses[4]["result"]["isError"], false);
    let web_receipt: serde_json::Value = serde_json::from_str(
        responses[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(web_receipt["width"], 160);
    assert_eq!(web_receipt["height"], 100);
    assert_eq!(web_receipt["time"], 0.25);
    assert!(web_receipt.get("adapter_diagnostics").is_none());
    assert!(web_receipt.get("diagnostics").is_none());
    let decoded_web = image::open(&web_preview).unwrap();
    assert_eq!((decoded_web.width(), decoded_web.height()), (160, 100));
    if has_ffmpeg {
        assert_eq!(responses[5]["result"]["isError"], false);
        let web_video_receipt: serde_json::Value = serde_json::from_str(
            responses[5]["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(web_video_receipt["frames"], 3);
        assert_eq!(web_video_receipt["fps"], 10);
        assert_eq!(web_video_receipt["workers"], 2);
        assert_eq!(web_video_receipt["cache_hits"], 0);
        assert_eq!(web_video_receipt["cache_misses"], 3);
        assert_eq!(web_video_receipt["artifact_cache_hit"], false);
        assert_eq!(web_video_receipt["segments_reused"], 0);
        assert_eq!(web_video_receipt["segments_created"], 2);
        assert!(web_video_receipt.get("adapter_diagnostics").is_none());
        assert!(web_video_receipt.get("diagnostics").is_none());
        let video = fs::read(&web_video).unwrap();
        assert_eq!(&video[4..8], b"ftyp");
    }
    assert!(output.exists());
    let _ = fs::remove_file(output);
    let _ = fs::remove_file(preview);
    let _ = fs::remove_file(web_preview);
    let _ = fs::remove_file(web_video);
    let _ = fs::remove_dir_all(web_cache);
}

#[test]
fn stdio_runtime_diagnostics_are_included_only_when_findings_exist() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let preview = std::env::temp_dir().join(format!(
        "renderweave-mcp-diagnostics-{}-{nonce}.png",
        std::process::id()
    ));
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/runtime-diagnostics.html");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rweave-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.as_mut().unwrap(),
        "{}",
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"render_web_preview","arguments":{"input_path":input,"output_path":preview,"width":64,"height":64,"time":0}}})
    )
    .unwrap();
    drop(child.stdin.take());
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(response["result"]["isError"], false);
    let receipt: serde_json::Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(receipt["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(
        receipt["adapter_diagnostics"]["schema"],
        "renderweave.web-diagnostics.v1"
    );
    assert_eq!(
        receipt["adapter_diagnostics"]["counts"]["remote_classic_script_skipped"],
        1
    );
    assert_eq!(
        receipt["adapter_diagnostics"]["webgl_adapter"]["attempted_glsl_draws"],
        1
    );
    assert_eq!(
        receipt["adapter_diagnostics"]["webgl_adapter"]["cpu_fallback_draws"],
        1
    );
    assert_eq!(
        receipt["adapter_diagnostics"]["webgl_adapter"]["unclassified_glsl_draws"],
        0
    );
    let _ = fs::remove_file(preview);
}

#[test]
fn root_boundary_rejects_paths_outside_workspace() {
    let root = fixture("scene.json").parent().unwrap().to_owned();
    let outside = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rweave-mcp"))
        .args(["--root", root.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for (id, path) in [(1, fixture("scene.json")), (2, outside)] {
            let message = serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"inspect_scene","arguments":{"scene_path":path}}});
            writeln!(stdin, "{}", serde_json::to_string(&message).unwrap()).unwrap();
        }
    }
    drop(child.stdin.take());
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let responses: Vec<serde_json::Value> = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses[0]["result"]["isError"], false);
    assert_eq!(responses[1]["result"]["isError"], true);
    assert!(
        responses[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("outside MCP workspace root")
    );
}
