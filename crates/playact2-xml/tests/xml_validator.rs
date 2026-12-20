use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::LoaderError;
use playact2_xml::{XmlLoader, XmlValidator};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "playact2_xml_validator_{}_{}_{}",
        std::process::id(),
        tag,
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone)]
struct RecordingValidator {
    calls: Arc<Mutex<Vec<String>>>,
}

impl XmlValidator for RecordingValidator {
    fn validate(&self, xml: &str) -> Result<(), LoaderError> {
        self.calls.lock().unwrap().push(xml.to_string());
        if xml.contains("AlwaysFailure") {
            return Err(LoaderError::new("custom validation rejected document"));
        }
        Ok(())
    }
}

#[test]
fn validator_runs_for_root_and_included_documents() {
    let dir = temp_dir("accept");
    fs::write(
        dir.join("child.xml"),
        r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="Child">
    <AlwaysSuccess />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();
    let main = dir.join("main.xml");
    fs::write(
        &main,
        r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="child.xml" />
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Child" />
    </Sequence>
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let loader = XmlLoader::new().with_validator(RecordingValidator {
        calls: Arc::clone(&calls),
    });
    let def = loader.load_file(&main).unwrap();
    assert_eq!(def.id, "Main");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("Main"));
    assert!(calls[1].contains("Child"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validator_rejection_propagates_for_included_document() {
    let dir = temp_dir("reject");
    fs::write(
        dir.join("child.xml"),
        r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="Child">
    <AlwaysFailure />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();
    let main = dir.join("main.xml");
    fs::write(
        &main,
        r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <include path="child.xml" />
  <BehaviorTree ID="Main">
    <SubTree ID="Child" />
  </BehaviorTree>
</root>
"#,
    )
    .unwrap();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let loader = XmlLoader::new().with_validator(RecordingValidator {
        calls: Arc::clone(&calls),
    });
    let err = loader.load_file(&main).unwrap_err();
    assert!(
        err.to_string().contains("custom validation rejected"),
        "{err}"
    );
    assert_eq!(calls.lock().unwrap().len(), 2);
    let _ = fs::remove_dir_all(&dir);

    let err = loader
        .load_models("<root PLAYACT_format=\"1\"><AlwaysFailure /></root>")
        .unwrap_err();
    assert!(
        err.to_string().contains("custom validation rejected"),
        "{err}"
    );
}
