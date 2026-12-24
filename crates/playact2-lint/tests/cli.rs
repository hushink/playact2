use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_playact2-lint"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "playact2-lint-cli-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const WARNING_XML: &str = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysSuccess name="dup"/>
      <AlwaysSuccess name="dup"/>
    </Sequence>
  </BehaviorTree>
</root>"#;

const ERROR_XML: &str = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="empty"/>
  </BehaviorTree>
</root>"#;

#[test]
fn list_rules_prints_registry() {
    let output = bin().arg("--list-rules").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("duplicate-sibling-name"));
    assert!(stdout.contains("unreachable-sibling"));
    assert!(stdout.contains("invalid-child-count"));
}

#[test]
fn text_output_exit_codes_and_disable() {
    let dir = temp_dir("text");
    let warning_file = dir.join("warning.xml");
    let error_file = dir.join("error.xml");
    std::fs::write(&warning_file, WARNING_XML).unwrap();
    std::fs::write(&error_file, ERROR_XML).unwrap();

    let output = bin().arg(&warning_file).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("warning[duplicate-sibling-name]"),
        "{stdout}"
    );
    assert!(stdout.contains("help:"), "{stdout}");

    let output = bin()
        .arg("--deny-warnings")
        .arg(&warning_file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));

    let output = bin().arg(&error_file).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("error[invalid-child-count]"), "{stdout}");

    let output = bin()
        .arg("--disable")
        .arg("invalid-child-count")
        .arg(&error_file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).trim().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_output_contains_diagnostics() {
    let dir = temp_dir("json");
    let warning_file = dir.join("warning.xml");
    std::fs::write(&warning_file, WARNING_XML).unwrap();

    let output = bin()
        .arg("--format")
        .arg("json")
        .arg(&warning_file)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        value["files"][0]["path"],
        warning_file.to_string_lossy().as_ref()
    );
    let diagnostics = value["files"][0]["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["rule"], "duplicate-sibling-name");
    assert_eq!(diagnostics[0]["severity"], "warning");
    assert_eq!(diagnostics[0]["line"], 5);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_and_io_errors_exit_with_code_2() {
    let output = bin().output().unwrap();
    assert_eq!(output.status.code(), Some(2));

    let output = bin().arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("Usage:"));

    let output = bin().arg("does-not-exist.xml").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!output.stderr.is_empty());
}
