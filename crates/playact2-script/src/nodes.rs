//! Script-engine-based built-in-style nodes: `Script`, `ScriptCondition`, and `Precondition`.

use std::sync::Arc;

use playact2::{
    Error, FromPortValues, Key, Node, NodeContext, NodeError, NodeKind, NodeManifest,
    NodeManifestInfo, ObserverEvent, PortDirection, PortError, PortManifest, PortValueDef, Status,
    TickOutcome, port_value, required_port_value, resolve_port_pointer, validate_ports,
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

/// Action node that executes a script and modifies the blackboard; returns `Success` on success.
pub struct ScriptNode {
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl ScriptNode {
    /// Compiles script source.
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
            enums: None,
            functions: None,
        })
    }

    /// Constructs from a parsed script.
    pub fn from_script(script: Script) -> Self {
        Self {
            script,
            enums: None,
            functions: None,
        }
    }

    /// Binds an enum constant table.
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// Binds a shared custom function table.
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

/// Condition node that executes a script and returns `Success`/`Failure` based on its truthiness.
pub struct ScriptConditionNode {
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl ScriptConditionNode {
    /// Compiles script source.
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Script::parse(source)?,
            enums: None,
            functions: None,
        })
    }

    /// Constructs from a parsed script.
    pub fn from_script(script: Script) -> Self {
        Self {
            script,
            enums: None,
            functions: None,
        }
    }

    /// Binds an enum constant table.
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// Binds a shared custom function table.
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

/// Script precondition decorator: evaluates the condition once only when the child is not continuing from `Running`;
/// returns the status specified by `else` (default `Failure`) when false, and ticks the child when true.
pub struct PreconditionNode {
    script: Option<Script>,
    script_key: Option<String>,
    cached_script: Option<(String, Script)>,
    else_status: Status,
    else_key: Option<String>,
    still_executing_child: bool,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl PreconditionNode {
    /// Compiles the condition script with default `else = Failure`.
    pub fn new(source: &str) -> Result<Self, ScriptError> {
        Self::with_else(source, Status::Failure)
    }

    /// Compiles the condition script and specifies the status returned when the condition is false.
    pub fn with_else(source: &str, else_status: Status) -> Result<Self, ScriptError> {
        Ok(Self {
            script: Some(Script::parse(source)?),
            script_key: None,
            cached_script: None,
            else_status,
            else_key: None,
            still_executing_child: false,
            enums: None,
            functions: None,
        })
    }

    /// Constructs from a parsed script and an `else` status.
    pub fn from_script(script: Script, else_status: Status) -> Self {
        Self {
            script: Some(script),
            script_key: None,
            cached_script: None,
            else_status,
            else_key: None,
            still_executing_child: false,
            enums: None,
            functions: None,
        }
    }

    /// Switches to reading the condition script from a blackboard string key (read each tick and reparsed when the script changes).
    pub fn with_condition_key(mut self, key: impl Into<String>) -> Self {
        self.script = None;
        self.script_key = Some(key.into());
        self.cached_script = None;
        self
    }

    /// Switches to reading the status returned when the condition is false from a blackboard string key.
    pub fn with_else_key(mut self, key: impl Into<String>) -> Self {
        self.else_key = Some(key.into());
        self
    }

    /// Binds an enum constant table.
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.enums = Some(enums);
        self
    }

    /// Binds a shared custom function table.
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }

    fn resolve_else(&self, ctx: &dyn NodeContext) -> Result<Status, NodeError> {
        if let Some(key) = &self.else_key {
            let value = ctx
                .blackboard()
                .get(&Key::<String>::new(key.clone()))
                .map_err(|err| NodeError::new(err.to_string()))?
                .ok_or_else(|| {
                    NodeError::new(format!(
                        "Precondition else key '{key}' not found in blackboard"
                    ))
                })?;
            parse_else_status(&value).map_err(NodeError::new)
        } else {
            Ok(self.else_status)
        }
    }

    fn evaluate_condition(&mut self, ctx: &mut dyn NodeContext) -> Result<bool, NodeError> {
        if let Some(key) = self.script_key.clone() {
            let source = ctx
                .blackboard()
                .get(&Key::<String>::new(key.clone()))
                .map_err(|err| NodeError::new(err.to_string()))?
                .ok_or_else(|| {
                    NodeError::new(format!(
                        "Precondition if key '{key}' not found in blackboard"
                    ))
                })?;
            let needs_parse = self
                .cached_script
                .as_ref()
                .is_none_or(|(cached, _)| cached != &source);
            if needs_parse {
                let parsed = Script::parse(&source)
                    .map_err(|err| NodeError::new(format!("script error: {err}")))?;
                self.cached_script = Some((source, parsed));
            }
            let script = &self
                .cached_script
                .as_ref()
                .expect("script was just cached")
                .1;
            Ok(run_script(script, ctx, self.enums.as_deref(), self.functions.as_ref())?.truthy())
        } else {
            let script = self.script.as_ref().expect("literal script");
            Ok(run_script(script, ctx, self.enums.as_deref(), self.functions.as_ref())?.truthy())
        }
    }
}

impl Node for PreconditionNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.still_executing_child {
            let outcome = match ctx.tick_child(0) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.still_executing_child = false;
                    let _ = ctx.halt_child(0);
                    return Err(err);
                }
            };
            self.still_executing_child = outcome == TickOutcome::Running;
            if !self.still_executing_child {
                ctx.halt_child(0)?;
            }
            return Ok(Status::from(outcome));
        }

        let else_status = self.resolve_else(ctx)?;
        if !self.evaluate_condition(ctx)? {
            return Ok(else_status);
        }

        let outcome = match ctx.tick_child(0) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.still_executing_child = false;
                let _ = ctx.halt_child(0);
                return Err(err);
            }
        };
        self.still_executing_child = outcome == TickOutcome::Running;
        if !self.still_executing_child {
            ctx.halt_child(0)?;
        }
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
            PortManifest::convertible::<String>("if", PortDirection::Input).description(
                "Script expression evaluated when the child is not already running",
            ),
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
        let raw_if = port_value(ports, "if").ok_or_else(|| {
            Error::Port(PortError::MissingRequired {
                port: "if".to_string(),
            })
        })?;
        let (script, script_key) = if let Some(key) = resolve_port_pointer(raw_if, "if") {
            (None, Some(key.to_string()))
        } else {
            let parsed = Script::parse(raw_if).map_err(|error| parse_script_error("if", error))?;
            (Some(parsed), None)
        };
        let raw_else = port_value(ports, "else").unwrap_or("FAILURE");
        let (else_status, else_key) = if let Some(key) = resolve_port_pointer(raw_else, "else") {
            (Status::Failure, Some(key.to_string()))
        } else {
            let status = parse_else_status(raw_else).map_err(|message| {
                Error::Port(PortError::ParseFailed {
                    port: "else".to_string(),
                    message,
                })
            })?;
            (status, None)
        };
        Ok(Self {
            script,
            script_key,
            cached_script: None,
            else_status,
            else_key,
            still_executing_child: false,
            enums: None,
            functions: None,
        })
    }
}
