use std::sync::{Arc, Mutex};

use playact2::LoaderError;
use playact2_config::{ConfigFormat, ConfigLoader, ConfigValidator};

struct RecordingValidator {
    calls: Arc<Mutex<Vec<String>>>,
}

impl ConfigValidator for RecordingValidator {
    fn validate(&self, text: &str) -> Result<(), LoaderError> {
        self.calls.lock().unwrap().push(text.to_owned());
        if text.contains("AlwaysFailure") {
            return Err(LoaderError::new("custom config validation rejected"));
        }
        Ok(())
    }
}

const VALID: &str = r#"{
  "id": "Main",
  "root": { "type": "AlwaysSuccess" }
}"#;

#[test]
fn validator_runs_for_loaded_config_text() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let loader = ConfigLoader::new(ConfigFormat::Json).with_validator(RecordingValidator {
        calls: calls.clone(),
    });

    let def = loader.load_text(VALID).unwrap();
    assert_eq!(def.id, "Main");
    let recorded = calls.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].contains("AlwaysSuccess"));
}

#[test]
fn validator_rejection_propagates_for_document_and_tree_loads() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let loader = ConfigLoader::new(ConfigFormat::Json).with_validator(RecordingValidator {
        calls: calls.clone(),
    });
    let rejected = r#"{
      "id": "Main",
      "root": { "type": "AlwaysFailure" }
    }"#;

    let err = loader.load_text(rejected).unwrap_err();
    assert!(
        err.to_string()
            .contains("custom config validation rejected")
    );
    let err = loader.load_document(rejected).unwrap_err();
    assert!(
        err.to_string()
            .contains("custom config validation rejected")
    );
    assert_eq!(calls.lock().unwrap().len(), 2);
}
