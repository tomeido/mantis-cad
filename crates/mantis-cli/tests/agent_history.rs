//! A scripted agent edits the same portable workspace a designer can open.
//! Run with `cargo test --locked -p mantis-cli --test agent_history -- --nocapture`.

use mantis_chain::Chain;
use mantis_protocol::{PortableWorkspaceV1, PORTABLE_WORKSPACE_VERSION};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct DemoDir(PathBuf);

impl DemoDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("mantis-agent-{}-{nonce}", std::process::id()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        }
        #[cfg(not(unix))]
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Vec<u8> {
        let output = Command::new(env!("CARGO_BIN_EXE_mantis-cli"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} failed: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_slice(&self.run(args)).unwrap()
    }
}

impl Drop for DemoDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn agent_edits_one_tower_parameter_and_verifies_the_geometry_change() {
    let dir = DemoDir::new();
    let chain = Chain::from_json(include_str!("../../../examples/demo-chain.json")).unwrap();
    let timestamp = (chain.head().timestamp_ms + 1).to_string();
    let source = serde_json::to_vec(&PortableWorkspaceV1 {
        format_version: PORTABLE_WORKSPACE_VERSION,
        id: "tower".into(),
        name: "Twisted tower".into(),
        updated_ms: chain.head().timestamp_ms,
        chain,
        pending: vec![],
        recovery_ops: vec![],
        remote: None,
    })
    .unwrap();
    let original = dir.0.join("tower.mantis");
    fs::write(&original, &source).unwrap();

    // Discover the slider in the current design instead of assuming a node ID.
    let graph = dir.json(&["graph", "tower.mantis", "--json"]);
    let mut levels = graph["nodes"].as_array().unwrap().iter().filter(|node| {
        node["type_name"] == "number_slider" && node["parameters"]["label"]["Text"] == "levels"
    });
    let slider = levels.next().expect("missing levels slider");
    assert!(levels.next().is_none(), "ambiguous levels slider");
    assert_eq!(slider["parameters"]["value"], json!({"Number": 12.0}));
    let ops =
        json!([{"op": "SetParam", "id": slider["id"], "key": "value", "value": {"Number": 18.0}}]);
    fs::write(dir.0.join("edit.json"), ops.to_string()).unwrap();

    dir.run(&[
        "keygen",
        "--name",
        "demo-agent",
        "--out",
        "agent.identity.json",
    ]);
    let apply = [
        "apply",
        "tower.mantis",
        "--out",
        "taller.mantis",
        "--ops",
        "edit.json",
        "--identity",
        "agent.identity.json",
        "--message",
        "Raise the tower to 18 levels",
        "--expected-head",
        graph["materialized_at"]["hash"].as_str().unwrap(),
        "--expected-state",
        graph["state_hash"].as_str().unwrap(),
        "--timestamp",
        &timestamp,
    ];
    let mut preview = apply.to_vec();
    preview.push("--dry-run");
    let trial = dir.json(&preview);
    assert_eq!(trial["dry_run"], true);
    assert_eq!(fs::read(&original).unwrap(), source);
    assert!(!dir.0.join("taller.mantis").exists());

    let signed = dir.json(&apply);
    fs::remove_file(dir.0.join("agent.identity.json")).unwrap();
    assert_eq!(signed["dry_run"], false);
    assert_eq!(signed["block"], trial["block"]);
    assert_eq!(dir.run(&["verify", "taller.mantis"]).as_slice(), b"OK\n");
    let audit = dir.json(&["audit", "taller.mantis"]);
    assert_eq!(audit["head_hash"], signed["block"]["hash"]);
    assert_eq!(audit["signed_block_count"], 3);

    let diff = dir.json(&[
        "diff",
        "taller.mantis",
        "--from",
        "2",
        "--to",
        "3",
        "--json",
    ]);
    assert_eq!(diff["from"]["hash"], graph["materialized_at"]["hash"]);
    assert_eq!(diff["from"]["author"], "bob");
    assert_eq!(diff["to"]["hash"], audit["head_hash"]);
    assert_eq!(diff["to"]["author"], "demo-agent");
    assert_eq!(diff["commits"][0]["operations"], ops);
    let changed = diff["definition"]["modified_nodes"].as_array().unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["id"], slider["id"]);
    assert_eq!(
        changed[0]["parameters"],
        json!([{
            "key": "value", "before": {"Number": 12.0}, "after": {"Number": 18.0}
        }])
    );
    assert_eq!(diff["classification"], "geometry_changed");
    let before = &diff["geometry"]["before"]["summary"];
    let after = &diff["geometry"]["after"]["summary"];
    assert_eq!(before["mesh_vertices"], 384);
    assert_eq!(after["mesh_vertices"], 576);
    assert_eq!(before["mesh_triangles"], 704);
    assert_eq!(after["mesh_triangles"], 1088);
    assert_eq!(fs::read(&original).unwrap(), source);

    println!("Simulated agent changed levels from 12 to 18. The original workspace is unchanged.");
    println!("Revision 2 (bob) -> 3 (demo-agent) | dry run matched | signature verified");
    println!(
        "Preview mesh | {} -> {} vertices | {} -> {} triangles | {}",
        before["mesh_vertices"],
        after["mesh_vertices"],
        before["mesh_triangles"],
        after["mesh_triangles"],
        diff["classification"].as_str().unwrap()
    );
}
