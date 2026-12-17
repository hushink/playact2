//! 闭包/带端口简易节点注册示例：无需为每个动作定义结构体。
//!
//! 运行：`cargo run -p playact2 --example simple_nodes`

use playact2::*;

const ACTION_PORTS: &[PortManifest] = &[
    PortManifest::convertible::<i32>("delta", PortDirection::Input),
    PortManifest::convertible::<i32>("out", PortDirection::Output),
];

fn main() -> Result<(), Error> {
    let mut factory = Factory::new();
    factory.register_builtins()?;

    // 无端口闭包动作：直接读写黑板。
    factory.register_simple_action("IncCounter", |ctx| {
        let current = ctx
            .blackboard()
            .get(&Key::<i64>::new("counter"))
            .map_err(NodeError::from)?
            .unwrap_or(0);
        ctx.blackboard_mut()
            .set(&Key::<i64>::new("counter"), current + 1)
            .map_err(NodeError::from)?;
        Ok(Status::Success)
    })?;

    // 带端口闭包动作：端口支持字面量与 `{key}` 黑板指针。
    factory.register_simple_action_with_ports(
        NodeManifestInfo::new("Adder", NodeKind::Action, ACTION_PORTS),
        |ctx, ports| {
            let delta: i32 = ports.get(ctx, "delta")?;
            let current = ctx
                .blackboard()
                .get(&Key::<i32>::new("result"))
                .map_err(NodeError::from)?
                .unwrap_or(0);
            ports.set(ctx, "out", current + delta)?;
            Ok(Status::Success)
        },
    )?;

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(NodeDef::new("IncCounter"))
            .with_child(NodeDef::new("IncCounter"))
            .with_child(
                NodeDef::new("Adder")
                    .with_port("delta", "5")
                    .with_port("out", "{result}"),
            ),
    );
    let mut tree = factory.instantiate_tree(&def)?;
    let state = tree.tick_once()?;
    println!("tick result: {state:?}");
    println!(
        "counter = {:?}",
        tree.blackboard().get(&Key::<i64>::new("counter"))?
    );
    println!(
        "result  = {:?}",
        tree.blackboard().get(&Key::<i32>::new("result"))?
    );

    assert_eq!(state, NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<i64>::new("counter"))?, Some(2));
    assert_eq!(tree.blackboard().get(&Key::<i32>::new("result"))?, Some(5));
    Ok(())
}
