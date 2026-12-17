//! JSON/YAML/TOML/RON 配置加载与写出示例：多树文档 + SubTree + Factory 实例化。
//!
//! 运行：`cargo run -p playact2-config --example load_config`

use playact2::{Factory, Key, NodeState};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let json = r#"{
      "id": "Main",
      "root": {
        "type": "Sequence",
        "children": [
          { "subtree": "Init", "name": "init" },
          { "type": "AlwaysSuccess" }
        ]
      },
      "subtrees": [
        {
          "id": "Init",
          "root": {
            "type": "SetBlackboard",
            "ports": { "value": "7", "output_key": "count" }
          }
        }
      ]
    }"#;

    let loader = ConfigLoader::new(ConfigFormat::Json);
    let document = loader.load_document(json)?;

    let mut factory = Factory::new();
    factory.register_builtins()?;
    document.register_subtrees(&mut factory)?;
    let mut tree = factory.instantiate_tree(&document.main)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "count = {:?}",
        tree.blackboard().get(&Key::<String>::new("count"))?
    );
    assert_eq!(state, NodeState::Success);

    // 同一文档可写出为其他格式。
    let yaml = ConfigWriter::new(ConfigFormat::Yaml).write_document(&document)?;
    println!("--- YAML ---\n{yaml}");
    Ok(())
}
