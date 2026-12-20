#![cfg(feature = "file")]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use playact2::*;
use playact2_visualizer::VisualizerObserver;

fn temp_path(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    path.push(format!("playact2_{name}_{unique}.html"));
    path
}

#[test]
fn file_visualizer_writes_html_snapshot_and_refreshes_after_tick() {
    let path = temp_path("visualizer_file");
    let observer = VisualizerObserver::file(&path);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = fs::read_to_string(&path).unwrap();
    assert!(initial.contains("<!DOCTYPE html>"), "{initial}");
    assert!(initial.contains("root"), "{initial}");
    assert!(initial.contains("leaf"), "{initial}");
    assert!(initial.contains("IDLE"), "{initial}");
    assert!(initial.contains("http-equiv=\"refresh\""), "{initial}");

    tree.tick_once().unwrap();
    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.contains("SUCCESS"), "{updated}");
    assert!(updated.contains("state-success"), "{updated}");
    let _ = fs::remove_file(path);
}

#[test]
fn file_visualizer_records_write_errors() {
    let path = temp_path("visualizer_missing_dir")
        .join("nested")
        .join("tree.html");
    let mut observer = VisualizerObserver::file(&path);
    let tree = TreeBuilder::new()
        .build(always_success().named("root"))
        .unwrap();
    Observer::on_tree_snapshot(&mut observer, &tree.tree_snapshot());
    assert!(observer.last_error().is_some());
}

#[test]
fn file_visualizer_renders_interactive_dark_graph_page() {
    let path = temp_path("visualizer_interactive");
    let observer = VisualizerObserver::file(&path);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();
    tree.tick_once().unwrap();

    let html = fs::read_to_string(&path).unwrap();
    assert!(html.contains("id=\"graph\""), "{html}");
    assert!(html.contains("LEGEND"), "{html}");
    for label in ["Running", "Success", "Failure", "Idle / not visited"] {
        assert!(html.contains(label), "missing legend {label:?}: {html}");
    }
    assert!(html.contains("wheel"), "{html}");
    assert!(html.contains("pointerdown"), "{html}");
    assert!(html.contains("data-action=\"fit\""), "{html}");
    assert!(html.contains("\"tick\":1"), "{html}");
    assert!(html.contains("\"state_label\":\"SUCCESS\""), "{html}");
    assert!(html.contains("state-success"), "{html}");
    let _ = fs::remove_file(path);
}
