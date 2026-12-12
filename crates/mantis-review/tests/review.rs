use mantis_chain::Identity;
use mantis_protocol::{ChainId, PortableWorkspaceV1};
use mantis_review::{review, Capture, Document, MAX_BYTES};
use serde_json::{json, Value};

const FACADE: &[u8] = include_bytes!("../../../examples/review/facade.mantis");
const LAMP: &[u8] = include_bytes!("../../../examples/review/lamp.mantis");

fn scene(height: i32) -> Capture {
    serde_json::from_value(json!({
        "source":"grasshopper",
        "variables":{"Height":height},
        "objects":[
            {"id":"point","kind":"point","points":[[1,1,2]]},
            {"id":"gh:{2;3}:0","kind":"polyline","points":[[0,0,0],[0,0,height]]},
            {"id":"mesh","kind":"mesh","points":[[0,0,0],[3,0,0],[0,4,0]],"triangles":[[0,1,2]]}
        ]
    }))
    .unwrap()
}
fn new() -> Document {
    Document::new(ChainId::generate().unwrap()).unwrap()
}

#[test]
fn revisions_verify_across_authors_keep_stable_ids_and_replay_only_changes() {
    let a = Identity::generate("신예");
    let b = Identity::generate("Kai");
    let mut doc = new();
    doc.append(scene(20), "기준안", &a, 500).unwrap();
    let bytes = doc.encode().unwrap();
    let initial = review(&bytes, None, None).unwrap();
    assert_eq!(initial.before.index, 1);
    assert_eq!(initial.after.index, 1);
    assert!(Document::open(&bytes, "stale").is_err());
    let mut doc = Document::open(&bytes, &initial.head).unwrap();
    let mut reordered = scene(20);
    reordered.objects.reverse();
    assert!(doc.append(reordered, "same", &b, 600).is_err());
    assert_eq!(bytes, doc.encode().unwrap());
    doc.append(scene(40), "taller", &b, 700).unwrap();
    let mut next = scene(40);
    next.objects.remove(0);
    doc.append(next, "remove point", &a, 800).unwrap();
    let bytes = doc.encode().unwrap();
    let raw = std::str::from_utf8(&bytes).unwrap();
    assert!(!raw.contains(&a.secret_hex()) && !raw.contains(&b.secret_hex()));
    let workspace: PortableWorkspaceV1 = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(workspace.chain.blocks[2].ops.len(), 2);
    assert_eq!(workspace.chain.blocks[3].ops.len(), 1);
    assert!(workspace.pending.is_empty() && workspace.remote.is_none());
    let view = review(&bytes, Some(3), Some(1)).unwrap();
    assert_eq!(view.revisions[1].public_key, b.public_hex());
    assert_eq!(view.revisions[2].author, a.name);
    assert_eq!(view.before.summary.object_count, 2);
    assert_eq!(view.after.summary.object_count, 3);
    assert_eq!(view.before.summary.curve_length, Some(40.0));
    assert_eq!(view.after.summary.curve_length, Some(20.0));
    assert_eq!(view.after.summary.mesh_surface_area, Some(6.0));
    assert_eq!(view.after.capture.variables["Height"], 20.0);
    assert!(review(&bytes, Some(0), None).is_err());
    assert!(review(&bytes, None, Some(4)).is_err());
}

#[test]
fn variable_only_change_is_signed_and_an_invalid_capture_leaves_history_untouched() {
    let key = Identity::generate("Architect");
    let mut doc = new();
    doc.append(scene(10), "initial", &key, 0).unwrap();
    let mut other = scene(10);
    other.variables.insert("Cost".into(), 100.0);
    doc.append(other, "quote", &key, 1).unwrap();
    let bytes = doc.encode().unwrap();
    let v = review(&bytes, None, None).unwrap();
    assert_eq!(v.after.capture.variables["Cost"], 100.0);
    assert_eq!(v.before.summary, v.after.summary);
    for i in 0..5 {
        let mut bad = scene(100);
        match i {
            0 => bad.objects[2].triangles[0][2] = 3,
            1 => bad.objects[1].points.clear(),
            2 => bad.objects[1].id = "point".into(),
            3 => bad.objects[0].points[0][2] = f64::INFINITY,
            _ => bad.objects.clear(),
        }
        assert!(doc.append(bad, "reject", &key, 2).is_err());
        assert_eq!(doc.encode().unwrap(), bytes);
    }
}

#[test]
fn bundled_designs_use_real_signed_workspace_geometry() {
    let facade = review(FACADE, None, None).unwrap();
    for (side, bays, count) in [(&facade.before, 6, 12), (&facade.after, 9, 15)] {
        assert_eq!(side.capture.variables["Bays"], bays as f64);
        assert_eq!(side.summary.curve_count, count);
        let width = side.summary.bounds.as_ref().unwrap().max[0];
        assert!((width - 18000.).abs() <= 0.01);
        for i in 0..=bays {
            let x = i as f64 * width / bays as f64;
            assert!(side
                .capture
                .objects
                .iter()
                .any(|o| o.points.iter().all(|p| (p[0] - x).abs() <= 0.01)));
        }
    }
    let lamp = review(LAMP, None, None).unwrap();
    for (side, height) in [(&lamp.before, 240.), (&lamp.after, 320.)] {
        let b = side.summary.bounds.as_ref().unwrap();
        assert_eq!(side.capture.variables["Height (mm)"], height);
        assert!((b.max[2] - b.min[2] - height).abs() <= 0.01);
        assert!(side.summary.mesh_triangles > 1000);
    }
    assert!(lamp.before.summary.mesh_surface_area < lamp.after.summary.mesh_surface_area);
}

#[test]
fn rejects_unsigned_edits_tampering_and_valid_but_unrelated_graphs() {
    let original: Value = serde_json::from_slice(FACADE).unwrap();
    for i in 0..5 {
        let mut doc = original.clone();
        match i {
            0 => doc["chain"]["blocks"][1]["author"] = json!("forged"),
            1 => doc["chain"]["blocks"][1]["message"] = json!("tampered"),
            2 => doc["chain"]["blocks"][1]["sig"] = json!("00".repeat(64)),
            3 => doc["pending"] = json!([original["chain"]["blocks"][1]["ops"][0]]),
            _ => doc["recovery_ops"] = json!([original["chain"]["blocks"][1]["ops"][0]]),
        }
        assert!(review(&serde_json::to_vec(&doc).unwrap(), None, None).is_err());
    }
    let mut doc: PortableWorkspaceV1 = serde_json::from_slice(FACADE).unwrap();
    doc.chain
        .append(
            vec![mantis_graph::GraphOp::AddNode {
                id: mantis_graph::NodeId(123),
                type_name: "circle".into(),
                pos: (0., 0.),
            }],
            "unrelated",
            &Identity::generate("Signer"),
            42,
        )
        .unwrap();
    doc.validate().unwrap();
    assert!(review(&serde_json::to_vec(&doc).unwrap(), None, None).is_err());
    assert!(review(&vec![0; MAX_BYTES + 1], None, None).is_err());
    assert!(review(
        include_bytes!("../../../examples/demo-chain.json"),
        None,
        None
    )
    .is_err());
}

#[test]
fn bridge_reads_both_samples_and_never_echoes_invalid_input() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let invoke = |request: Value| {
        let mut proc = Command::new(env!("CARGO_BIN_EXE_mantis-review"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        proc.stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
        proc.wait_with_output().unwrap()
    };
    for sample in ["facade", "lamp"] {
        let path = format!(
            "{}/../../examples/review/{sample}.mantis",
            env!("CARGO_MANIFEST_DIR")
        );
        let out = invoke(json!({"op":"review","path":path,"from":1,"to":2}));
        assert!(out.status.success(), "{:?}", out.stderr);
        let view: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(view["revisions"].as_array().unwrap().len(), 2);
        assert_eq!(view["after"]["index"], 2);
    }
    let err = invoke(json!({"op":"invalid","password":"do-not-echo"}));
    assert!(!err.status.success() && err.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&err.stderr).contains("do-not-echo"));
}
