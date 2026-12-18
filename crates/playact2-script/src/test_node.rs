//! Configurable test/mock action node `TestNode` (status, completion scripts, async delay).

use std::sync::Arc;
use std::time::{Duration, Instant};

use playact2::{
    Error, FromPortValues, Node, NodeContext, NodeError, NodeKind, NodeManifest, NodeManifestInfo,
    Status, validate_ports,
};

use crate::{Script, ScriptEnums, ScriptError, ScriptFunctions, ScriptValue};

/// Behavior configuration for `TestNode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestNodeConfig {
    /// Default return status (used when `return_status_script` is not set).
    pub return_status: Status,
    /// Script that dynamically determines the completion status (may return a status name, status number, or enum constant).
    pub return_status_script: Option<String>,
    /// Script executed when the completion status is `Success`.
    pub success_script: Option<String>,
    /// Script executed when the completion status is `Failure`.
    pub failure_script: Option<String>,
    /// Script executed regardless of the completion status.
    pub post_script: Option<String>,
    /// Async delay in milliseconds; when greater than 0, the first tick returns `Running` and a tick after expiry completes.
    pub async_delay_msec: u64,
}

impl Default for TestNodeConfig {
    fn default() -> Self {
        Self::new(Status::Success)
    }
}

impl TestNodeConfig {
    pub fn new(return_status: Status) -> Self {
        Self {
            return_status,
            return_status_script: None,
            success_script: None,
            failure_script: None,
            post_script: None,
            async_delay_msec: 0,
        }
    }

    pub fn with_return_status_script(mut self, script: impl Into<String>) -> Self {
        self.return_status_script = Some(script.into());
        self
    }

    pub fn with_success_script(mut self, script: impl Into<String>) -> Self {
        self.success_script = Some(script.into());
        self
    }

    pub fn with_failure_script(mut self, script: impl Into<String>) -> Self {
        self.failure_script = Some(script.into());
        self
    }

    pub fn with_post_script(mut self, script: impl Into<String>) -> Self {
        self.post_script = Some(script.into());
        self
    }

    pub fn with_async_delay_msec(mut self, msec: u64) -> Self {
        self.async_delay_msec = msec;
        self
    }
}

fn compile_optional_script(source: Option<&str>) -> Result<Option<Script>, ScriptError> {
    match source {
        Some(text) if !text.is_empty() => Script::parse(text).map(Some),
        _ => Ok(None),
    }
}

fn build_status_enums(base: Option<&ScriptEnums>) -> Arc<ScriptEnums> {
    let mut table = base.cloned().unwrap_or_default();
    table.insert("IDLE", 0);
    table.insert("RUNNING", 1);
    table.insert("SUCCESS", 2);
    table.insert("FAILURE", 3);
    table.insert("SKIPPED", 4);
    Arc::new(table)
}

fn eval_test_script(
    script: &Script,
    ctx: &mut dyn NodeContext,
    enums: Option<&ScriptEnums>,
    functions: Option<&Arc<ScriptFunctions>>,
) -> Result<ScriptValue, NodeError> {
    crate::nodes::run_script(script, ctx, enums, functions)
}

fn script_value_to_status(value: &ScriptValue) -> Result<Status, String> {
    match value {
        ScriptValue::Int(number) => match number {
            1 => Ok(Status::Running),
            2 => Ok(Status::Success),
            3 => Ok(Status::Failure),
            4 => Ok(Status::Skipped),
            other => Err(format!(
                "TestNode return_status_script resolved to invalid status (integer value: {other})"
            )),
        },
        ScriptValue::String(name) => match name.as_str() {
            "RUNNING" => Ok(Status::Running),
            "SUCCESS" => Ok(Status::Success),
            "FAILURE" => Ok(Status::Failure),
            "SKIPPED" => Ok(Status::Skipped),
            other => Err(format!(
                "TestNode return_status_script cannot convert '{other}' to a node status"
            )),
        },
        ScriptValue::Double(_) => Err(
            "TestNode return_status_script must evaluate to a NodeStatus-compatible value"
                .to_string(),
        ),
    }
}

/// Configurable test/mock action node.
///
/// - Optional `async_delay_msec` waits via the injected `Clock` (no background thread is created);
/// - `return_status_script` can access status aliases `RUNNING`/`SUCCESS`/`FAILURE`/`SKIPPED`/`IDLE`
///   (overriding same-named custom enums), and may also return a status string or the number 1..=4;
/// - `success_script` / `failure_script` / `post_script` use only the node's own enum table (without status aliases).
pub struct TestNode {
    config: TestNodeConfig,
    return_status: Option<Script>,
    success: Option<Script>,
    failure: Option<Script>,
    post: Option<Script>,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
    status_enums: Arc<ScriptEnums>,
    started_at: Option<Instant>,
}

impl TestNode {
    /// Compiles the node and its scripts according to the config.
    pub fn new(config: TestNodeConfig) -> Result<Self, ScriptError> {
        let return_status = compile_optional_script(config.return_status_script.as_deref())?;
        let success = compile_optional_script(config.success_script.as_deref())?;
        let failure = compile_optional_script(config.failure_script.as_deref())?;
        let post = compile_optional_script(config.post_script.as_deref())?;
        Ok(Self {
            config,
            return_status,
            success,
            failure,
            post,
            enums: None,
            functions: None,
            status_enums: build_status_enums(None),
            started_at: None,
        })
    }

    /// Binds the node's own enum table (visible to completion scripts); `return_status_script` appends status aliases on top of it.
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.status_enums = build_status_enums(Some(&enums));
        self.enums = Some(enums);
        self
    }

    /// Binds a shared custom function table.
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
    }

    fn complete(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let status = if let Some(script) = &self.return_status {
            let value = eval_test_script(
                script,
                ctx,
                Some(&self.status_enums),
                self.functions.as_ref(),
            )?;
            script_value_to_status(&value).map_err(NodeError::new)?
        } else {
            self.config.return_status
        };

        if status == Status::Running {
            return Ok(status);
        }
        if status == Status::Success
            && let Some(script) = &self.success
        {
            eval_test_script(script, ctx, self.enums.as_deref(), self.functions.as_ref())?;
        }
        if status == Status::Failure
            && let Some(script) = &self.failure
        {
            eval_test_script(script, ctx, self.enums.as_deref(), self.functions.as_ref())?;
        }
        if let Some(script) = &self.post {
            eval_test_script(script, ctx, self.enums.as_deref(), self.functions.as_ref())?;
        }
        Ok(status)
    }
}

impl Default for TestNode {
    fn default() -> Self {
        Self::new(TestNodeConfig::default()).expect("default TestNode has no scripts")
    }
}

impl Node for TestNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.config.async_delay_msec > 0 {
            let now = ctx.clock().now();
            match self.started_at {
                None => {
                    self.started_at = Some(now);
                    return Ok(Status::Running);
                }
                Some(start) => {
                    if now.duration_since(start)
                        < Duration::from_millis(self.config.async_delay_msec)
                    {
                        return Ok(Status::Running);
                    }
                }
            }
        }
        let status = match self.complete(ctx) {
            Ok(status) => status,
            Err(err) => {
                self.started_at = None;
                return Err(err);
            }
        };
        if status != Status::Running {
            self.started_at = None;
        }
        Ok(status)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started_at = None;
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

impl NodeManifest for TestNode {
    const MANIFEST: NodeManifestInfo = NodeManifestInfo::new("TestNode", NodeKind::Action, &[])
        .description("Configurable test action with status, completion scripts, and async delay");
}

impl FromPortValues for TestNode {
    fn from_port_values(ports: &[playact2::PortValueDef]) -> Result<Self, Error> {
        validate_ports(Self::MANIFEST, ports)?;
        Ok(Self::default())
    }
}
