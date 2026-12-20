use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2_xml::XmlLoader;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "playact2_xml_models_file_{}_{}_{}",
        std::process::id(),
        tag,
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn load_models_file_reads_document_and_relative_includes() {
    let dir = temp_dir("models");
    fs::write(
        dir.join("models.xml"),
        r#"
<root PLAYACT_format="1">
  <TreeNodesModel>
    <Action ID="RemoteAction" />
  </TreeNodesModel>
</root>
"#,
    )
    .unwrap();
    let main = dir.join("main.xml");
    fs::write(
        &main,
        r#"
<root PLAYACT_format="1">
  <include path="models.xml" />
  <TreeNodesModel>
    <Condition ID="LocalCondition" />
  </TreeNodesModel>
</root>
"#,
    )
    .unwrap();

    let models = XmlLoader::new().load_models_file(&main).unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, vec!["RemoteAction", "LocalCondition"]);

    let err = XmlLoader::new()
        .load_models_file(dir.join("missing.xml"))
        .unwrap_err();
    assert!(err.to_string().contains("missing.xml"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}
