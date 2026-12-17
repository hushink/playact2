//! 基于脚本引擎的内置风格节点：`Script` 与 `ScriptCondition`。

use playact2::{
    Error, FromPortValues, Node, NodeContext, NodeError, NodeKind, NodeManifest, NodeManifestInfo,
    PortDirection, PortError, PortManifest, PortValueDef, Status, required_port_value,
    validate_ports,
};

use crate::{BlackboardEnv, Script, ScriptError, ScriptValue};

fn run_script(script: &Script, ctx: &mut dyn NodeContext) -> Result<ScriptValue, NodeError> {
    let mut env = BlackboardEnv::new(ctx.blackboard_mut());
    script
        .eval(&mut env)
        .map_err(|error| NodeError::new(format!("script error: {error}")))
}

fn parse_code_error(error: ScriptError) -> Error {
    Error::Port(PortError::ParseFailed {
        port: "code".to_string(),
        message: error.to_string(),
    })
}

/// 执行一段脚本并修改黑板的动作节点；执行成功返回 `Success`。
pub struct ScriptNode {
    script: Script,
}

impl ScriptNode {
    /// 编译脚本源码。
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
        })
    }

    /// 从已解析脚本构造。
    pub fn from_script(script: Script) -> Self {
        Self { script }
    }
}

impl Node for ScriptNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        run_script(&self.script, ctx)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

impl NodeManifest for ScriptNode {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Script",
        NodeKind::Action,
        &[
            PortManifest::convertible::<String>("code", PortDirection::Input)
                .description("Piece of script code to execute"),
        ],
    )
    .description("Executes a script that can create or modify blackboard entries");
}

impl FromPortValues for ScriptNode {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let code = required_port_value::<String>(Self::MANIFEST, ports, "code")?;
        Self::new(&code).map_err(parse_code_error)
    }
}

/// 执行一段脚本并按结果真值返回 `Success`/`Failure` 的条件节点。
pub struct ScriptConditionNode {
    script: Script,
}

impl ScriptConditionNode {
    /// 编译脚本源码。
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
        })
    }

    /// 从已解析脚本构造。
    pub fn from_script(script: Script) -> Self {
        Self { script }
    }
}

impl Node for ScriptConditionNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = run_script(&self.script, ctx)?;
        Ok(if value.truthy() {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

impl NodeManifest for ScriptConditionNode {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "ScriptCondition",
        NodeKind::Condition,
        &[
            PortManifest::convertible::<String>("code", PortDirection::Input)
                .description("Piece of script code that must evaluate to true or false"),
        ],
    )
    .description("Executes a script and returns Success when its result is true");
}

impl FromPortValues for ScriptConditionNode {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let code = required_port_value::<String>(Self::MANIFEST, ports, "code")?;
        Self::new(&code).map_err(parse_code_error)
    }
}
