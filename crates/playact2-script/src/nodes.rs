//! 基于脚本引擎的内置风格节点：`Script`、`ScriptCondition` 与 `Precondition`。

use std::sync::Arc;

use playact2::{
    Error, FromPortValues, Node, NodeContext, NodeError, NodeKind, NodeManifest, NodeManifestInfo,
    ObserverEvent, PortDirection, PortError, PortManifest, PortValueDef, Status, TickOutcome,
    optional_port_value, required_port_value, validate_ports,
};

use crate::{BlackboardEnv, Script, ScriptEnums, ScriptError, ScriptFunctions, ScriptValue};

pub(crate) fn run_script(
    script: &Script,
    ctx: &mut dyn NodeContext,
    enums: Option<&ScriptEnums>,
    functions: Option<&Arc<ScriptFunctions>>,
) -> Result<ScriptValue, NodeError> {
    let mut env = match enums {
        Some(enums) => BlackboardEnv::with_enums(ctx.blackboard_mut(), enums),
        None => BlackboardEnv::new(ctx.blackboard_mut()),
    };
    if let Some(functions) = functions {
        env = env.with_functions(Arc::clone(functions));
    }
    let result = script
        .eval(&mut env)
        .map_err(|error| NodeError::new(format!("script error: {error}")));
    let changes = env.take_changes();
    drop(env);
    for change in changes {
        ctx.notify(ObserverEvent::BlackboardChanged(change));
    }
    result
}

fn parse_script_error(port: &str, error: ScriptError) -> Error {
    Error::Port(PortError::ParseFailed {
        port: port.to_string(),
        message: error.to_string(),
    })
}

fn parse_else_status(raw: &str) -> Result<Status, String> {
    match raw {
        "SUCCESS" => Ok(Status::Success),
        "FAILURE" => Ok(Status::Failure),
        "RUNNING" => Ok(Status::Running),
        "SKIPPED" => Ok(Status::Skipped),
        other => Err(format!(
            "cannot convert '{other}' to a node status; expected SUCCESS, FAILURE, RUNNING, or SKIPPED"
        )),
    }
}

/// 执行一段脚本并修改黑板的动作节点；执行成功返回 `Success`。
pub struct ScriptNode {
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl ScriptNode {
    /// 编译脚本源码。
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
            enums: None,
            functions: None,
        })
    }

    /// 从已解析脚本构造。
    pub fn from_script(script: Script) -> Self {
        Self {
            script,
            enums: None,
            functions: None,
        }
    }

    /// 绑定枚举常量表。
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// 绑定共享自定义函数表。
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }
}

impl Node for ScriptNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        run_script(
            &self.script,
            ctx,
            self.enums.as_deref(),
            self.functions.as_ref(),
        )?;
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
        Self::new(&code).map_err(|error| parse_script_error("code", error))
    }
}

/// 执行一段脚本并按结果真值返回 `Success`/`Failure` 的条件节点。
pub struct ScriptConditionNode {
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl ScriptConditionNode {
    /// 编译脚本源码。
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
            enums: None,
            functions: None,
        })
    }

    /// 从已解析脚本构造。
    pub fn from_script(script: Script) -> Self {
        Self {
            script,
            enums: None,
            functions: None,
        }
    }

    /// 绑定枚举常量表。
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// 绑定共享自定义函数表。
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }
}

impl Node for ScriptConditionNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = run_script(
            &self.script,
            ctx,
            self.enums.as_deref(),
            self.functions.as_ref(),
        )?;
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
        Self::new(&code).map_err(|error| parse_script_error("code", error))
    }
}

/// 脚本前置装饰器：仅在子节点未处于 `Running` 续跑时求值一次条件；
/// 为假时返回 `else` 指定状态（默认 `Failure`），为真时 tick 子节点。
pub struct PreconditionNode {
    script: Script,
    else_status: Status,
    still_executing_child: bool,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl PreconditionNode {
    /// 以默认 `else = Failure` 编译条件脚本。
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Self::with_else(source, Status::Failure)
    }

    /// 编译条件脚本并指定条件为假时的返回状态。
    pub fn with_else(source: &str, else_status: Status) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
            else_status,
            still_executing_child: false,
            enums: None,
            functions: None,
        })
    }

    /// 从已解析脚本与 `else` 状态构造。
    pub fn from_script(script: Script, else_status: Status) -> Self {
        Self {
            script,
            else_status,
            still_executing_child: false,
            enums: None,
            functions: None,
        }
    }

    /// 绑定枚举常量表。
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// 绑定共享自定义函数表。
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }
}

impl Node for PreconditionNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.still_executing_child {
            let outcome = ctx.tick_child(0)?;
            self.still_executing_child = outcome == TickOutcome::Running;
            return Ok(Status::from(outcome));
        }

        let condition = run_script(
            &self.script,
            ctx,
            self.enums.as_deref(),
            self.functions.as_ref(),
        )?;
        if !condition.truthy() {
            return Ok(self.else_status);
        }

        let outcome = ctx.tick_child(0)?;
        self.still_executing_child = outcome == TickOutcome::Running;
        Ok(Status::from(outcome))
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.still_executing_child = false;
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

impl NodeManifest for PreconditionNode {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new(
        "Precondition",
        NodeKind::Decorator,
        &[
            PortManifest::convertible::<String>("if", PortDirection::Input)
                .description("Script expression evaluated when the child is not already running"),
            PortManifest::convertible::<String>("else", PortDirection::Input)
                .default_value("FAILURE")
                .description(
                    "Status returned when the condition is false: SUCCESS, FAILURE, RUNNING or SKIPPED",
                ),
        ],
    )
    .description("Executes the child only when the script condition is true");
}

impl FromPortValues for PreconditionNode {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        let condition = required_port_value::<String>(Self::MANIFEST, ports, "if")?;
        let else_raw = optional_port_value::<String>(Self::MANIFEST, ports, "else")?
            .unwrap_or_else(|| "FAILURE".to_string());
        let else_status = parse_else_status(&else_raw).map_err(|message| {
            Error::Port(PortError::ParseFailed {
                port: "else".to_string(),
                message,
            })
        })?;
        Self::with_else(&condition, else_status).map_err(|error| parse_script_error("if", error))
    }
}
