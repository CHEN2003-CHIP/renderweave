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
    let mut child = Command::new(env!("CARGO_BIN_EXE_rweave-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let messages = [
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"patch_scene","arguments":{"scene_path":fixture("scene.json"),"patch":{"id":"accent","fill":[0,200,255,255]},"output_path":output}}}),
        serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"render_preview","arguments":{"scene_path":output,"output_path":preview,"frame":4}}}),
    ];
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
    assert_eq!(responses.len(), 4);
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "renderweave");
    assert_eq!(responses[1]["result"]["tools"].as_array().unwrap().len(), 6);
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
    assert!(output.exists());
    let _ = fs::remove_file(output);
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
