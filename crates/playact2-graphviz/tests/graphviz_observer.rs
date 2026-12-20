use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use playact2::*;
use playact2_graphviz::GraphvizObserver;

fn temp_path(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    path.push(format!("playact2_{name}_{unique}.dot"));
    path
}

#[test]
fn graphviz_to_dot_renders_unified_ellipse_style_and_current_states() {
    let mut tree = TreeBuilder::new()
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let dot = GraphvizObserver::to_dot(&tree.tree_snapshot());
    assert!(dot.starts_with("digraph "), "{dot}");
    assert!(dot.contains("rankdir=TB"), "{dot}");
    assert!(dot.contains("shape=ellipse"), "{dot}");
    assert!(!dot.contains("shape=box"), "{dot}");
    assert!(!dot.contains("shape=diamond"), "{dot}");
    assert!(!dot.contains("shape=trapezium"), "{dot}");
    assert!(dot.contains("label=\"root\""), "{dot}");
    assert!(dot.contains("label=\"leaf\""), "{dot}");
    assert!(!dot.contains("\\nControl"), "{dot}");
    assert!(!dot.contains("\\nAction"), "{dot}");
    assert!(!dot.contains("IDLE"), "{dot}");
    assert!(!dot.contains("fillcolor"), "{dot}");
    assert!(dot.contains("->"), "{dot}");

    tree.tick_once().unwrap();
    let dot = GraphvizObserver::to_dot(&tree.tree_snapshot());
    assert!(dot.contains("label=\"root\""), "{dot}");
    assert!(dot.contains("fillcolor=\"green\""), "{dot}");
    assert!(!dot.contains("SUCCESS"), "{dot}");
}

#[test]
fn graphviz_to_dot_escapes_label_characters() {
    let snapshot = TreeSnapshot {
        root: NodeId::new(0),
        nodes: vec![NodeSnapshot {
            id: NodeId::new(0),
            name: "a\"b\\c".to_string(),
            full_path: "/a".to_string(),
            kind: NodeKind::Action,
            state: NodeState::Idle,
            children: Vec::new(),
        }],
    };
    let dot = GraphvizObserver::to_dot(&snapshot);
    assert!(dot.contains("a\\\"b\\\\c"), "{dot}");
}

#[test]
fn graphviz_observer_writes_dot_file_and_refreshes_after_tick() {
    let path = temp_path("graphviz_observer");
    let observer = GraphvizObserver::to_file(&path);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = fs::read_to_string(&path).unwrap();
    assert!(initial.contains("label=\"root\""), "{initial}");
    assert!(initial.contains("label=\"leaf\""), "{initial}");
    assert!(!initial.contains("fillcolor"), "{initial}");

    tree.tick_once().unwrap();
    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.contains("label=\"root\""), "{updated}");
    assert!(updated.contains("fillcolor=\"green\""), "{updated}");
    let _ = fs::remove_file(path);
}

#[test]
fn graphviz_observer_records_write_errors() {
    let path = temp_path("missing_dir").join("nested").join("tree.dot");
    let mut observer = GraphvizObserver::to_file(&path);
    let tree = TreeBuilder::new()
        .build(always_success().named("root"))
        .unwrap();
    Observer::on_tree_snapshot(&mut observer, &tree.tree_snapshot());
    assert!(observer.last_error().is_some());
}

#[test]
fn graphviz_to_dot_handles_sparse_ids_and_missing_children() {
    let snapshot = TreeSnapshot {
        root: NodeId::new(2),
        nodes: vec![
            NodeSnapshot {
                id: NodeId::new(2),
                name: "root".to_string(),
                full_path: "root".to_string(),
                kind: NodeKind::Control,
                state: NodeState::Running,
                children: vec![NodeId::new(5), NodeId::new(99)],
            },
            NodeSnapshot {
                id: NodeId::new(5),
                name: "leaf".to_string(),
                full_path: "root/leaf".to_string(),
                kind: NodeKind::Action,
                state: NodeState::Success,
                children: Vec::new(),
            },
        ],
    };
    let dot = GraphvizObserver::to_dot(&snapshot);
    assert!(dot.contains("n2 -> n5;"), "{dot}");
    assert!(!dot.contains("n2 -> n99"), "{dot}");
    assert!(dot.contains("label=\"leaf"), "{dot}");
}
