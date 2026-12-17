//! 可配置的测试/模拟动作节点 `TestNode`（状态、完成脚本、异步延迟）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use playact2::{
    Error, FromPortValues, Node, NodeContext, NodeError, NodeKind, NodeManifest, NodeManifestInfo,
    Status, validate_ports,
};

use crate::{BlackboardEnv, Script, ScriptEnums, ScriptError, ScriptFunctions, ScriptValue};

/// `TestNode` 的行为配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestNodeConfig {
    /// 默认返回状态（未设置 `return_status_script` 时使用）。
    pub return_status: Status,
    /// 动态决定完成状态的脚本（可返回状态名、状态数值或枚举常量）。
    pub return_status_script: Option<String>,
    /// 完成状态为 `Success` 时执行的脚本。
    pub success_script: Option<String>,
    /// 完成状态为 `Failure` 时执行的脚本。
    pub failure_script: Option<String>,
    /// 无论完成状态如何都执行的脚本。
    pub post_script: Option<String>,
    /// 异步延迟毫秒数；大于 0 时首次 tick 返回 `Running`，到期后的 tick 完成。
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
    let mut env = match enums {
        Some(enums) => BlackboardEnv::with_enums(ctx.blackboard_mut(), enums),
        None => BlackboardEnv::new(ctx.blackboard_mut()),
    };
    if let Some(functions) = functions {
        env = env.with_functions(Arc::clone(functions));
    }
    script
        .eval(&mut env)
        .map_err(|error| NodeError::new(format!("script error: {error}")))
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

/// 可配置的测试/模拟动作节点。
///
/// - 可选 `async_delay_msec` 通过注入的 `Clock` 等待（不创建后台线程）；
/// - `return_status_script` 可访问状态别名 `RUNNING`/`SUCCESS`/`FAILURE`/`SKIPPED`/`IDLE`
///   （覆盖同名自定义枚举），也可返回状态字符串或数值 1..=4；
/// - `success_script` / `failure_script` / `post_script` 只使用节点自身枚举表（不含状态别名）。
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
    /// 按配置编译节点及其脚本。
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

    /// 绑定节点自身枚举表（完成脚本可见）；`return_status_script` 在此基础上追加状态别名。
    pub fn with_enums(mut self, enums: Arc<ScriptEnums>) -> Self {
        self.status_enums = build_status_enums(Some(&enums));
        self.enums = Some(enums);
        self
    }

    /// 绑定共享自定义函数表。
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
                    self.started_at = None;
                }
            }
        }
        self.complete(ctx)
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
