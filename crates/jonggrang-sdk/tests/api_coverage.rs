//! Coverage: every tool in the API spec (docs/api/jonggrang-api.json) has a
//! typed method with the spec's arguments, and the generated code is what
//! gen/gen_api.py makes from the spec today. Fails when the spec gains a
//! tool (or an argument) the SDK lacks: run
//! `python3 crates/jonggrang-sdk/gen/gen_api.py`.

use std::collections::BTreeSet;
use std::path::Path;

use jonggrang_sdk::api::{self, ToolInfo, TOOLS};
use serde_json::Value;

fn spec() -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/jonggrang-api.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn every_spec_tool_has_a_typed_method() {
    let spec = spec();
    let tools = spec["operator"]["tools"].as_array().unwrap();
    let in_spec: BTreeSet<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let in_sdk: BTreeSet<&str> = TOOLS.iter().map(|t| t.name).collect();
    let missing: Vec<_> = in_spec.difference(&in_sdk).collect();
    let extra: Vec<_> = in_sdk.difference(&in_spec).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "the SDK lacks {missing:?} and has {extra:?} the spec does not: run python3 crates/jonggrang-sdk/gen/gen_api.py"
    );
    let groups: BTreeSet<String> = spec["operator"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap().to_string())
        .collect();

    for t in tools {
        let name = t["name"].as_str().unwrap();
        let info = ToolInfo::get(name).unwrap();
        let schema = &t["inputSchema"];
        let mut args: Vec<String> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        args.sort();
        let mut req = strs(&schema["required"]);
        req.sort();
        assert_eq!(info.args, args, "{name}: arguments");
        assert_eq!(info.required, req, "{name}: required arguments");
        assert_eq!(info.modes, strs(&t["modes"]), "{name}: modes");
        assert_eq!(info.group, t["group"], "{name}: group");
        assert!(groups.contains(info.group), "{name}: group {}", info.group);
        assert_eq!(info.confirm, t["confirm"]["control"], "{name}: confirm");
        let text = t["result"]["content"] == "text";
        assert_eq!(
            info.output == "String",
            text,
            "{name}: a text tool returns String"
        );

        // The spec's example decodes as the typed result.
        let ex = &t["result"]["example"];
        if !ex.is_null() {
            let raw = match ex {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            let r = api::__decode(name, raw).expect("decodable");
            assert!(r.is_ok(), "{name}: the spec example does not decode: {r:?}");
        }
    }
    assert!(api::__decode("no_such_tool", String::new()).is_none());
}

#[test]
fn argument_structs_serialize_as_the_spec_names_them() {
    use api::*;
    let v = serde_json::to_value(
        AgentPromptArgs::new("worker-1", "hi")
            .wait(30)
            .project("demo"),
    )
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!({"agent": "worker-1", "text": "hi", "wait": 30, "project": "demo"})
    );
    let v = serde_json::to_value(
        LayoutArgs::new(Preset::MainLeft, "w1:t1").board(BoardPlacement::None),
    )
    .unwrap();
    assert_eq!(
        v,
        serde_json::json!({"preset": "main-left", "tab": "w1:t1", "board": "none"})
    );
    let v = serde_json::to_value(PaneKeysArgs::new(["ctrl+c", "enter"], "w1:p2")).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"keys": ["ctrl+c", "enter"], "pane": "w1:p2"})
    );
    // Unset optional arguments are not sent.
    assert_eq!(
        serde_json::to_value(TaskListArgs::new()).unwrap(),
        serde_json::json!({})
    );
    assert_eq!(Preset::MainTop.as_str(), "main-top");
}

#[test]
fn generated_code_matches_the_spec() {
    let gen = Path::new(env!("CARGO_MANIFEST_DIR")).join("gen/gen_api.py");
    let out = std::process::Command::new("python3")
        .arg(&gen)
        .arg("--check")
        .output()
        .expect("python3");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
