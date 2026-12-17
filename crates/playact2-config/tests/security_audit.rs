use playact2_config::{ConfigFormat, ConfigLoader};

#[test]
fn duplicate_port_keys_are_rejected() {
    let json = r#"{
      "id": "Main",
      "root": { "type": "AlwaysSuccess", "ports": {"x": "1", "x": "2"} }
    }"#;
    let err = ConfigLoader::new(ConfigFormat::Json)
        .load_document(json)
        .expect_err("duplicate port keys must be rejected");
    assert!(err.to_string().contains("duplicate"), "{err}");
}

#[test]
fn duplicate_model_metadata_keys_are_rejected_on_load() {
    let json = r#"{
      "id": "Main",
      "root": { "type": "AlwaysSuccess" },
      "models": [
        { "kind": "action", "id": "A", "metadata": {"k": "1", "k": "2"} }
      ]
    }"#;
    let err = ConfigLoader::new(ConfigFormat::Json)
        .load_document(json)
        .expect_err("duplicate metadata keys must be rejected");
    assert!(err.to_string().contains("duplicate"), "{err}");
}

#[test]
fn empty_or_reserved_node_port_names_are_rejected() {
    for ports in [r#"{"": "1"}"#, r#"{"name": "1"}"#, r#"{"xmlns": "x"}"#] {
        let json = format!(
            r#"{{"id": "Main", "root": {{"type": "AlwaysSuccess", "ports": {ports}}}}}"#
        );
        let result = ConfigLoader::new(ConfigFormat::Json).load_document(&json);
        assert!(result.is_err(), "ports {ports} should be rejected");
    }
}
