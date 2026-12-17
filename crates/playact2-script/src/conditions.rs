//! 前置/后置条件脚本编译器：把 `_failureIf` 等保留属性编译为 Guard / Hook。

use std::sync::Arc;

use playact2::{
    ConditionCompiler, Error, Guard, GuardOutcome, GuardScope, Hook, NodeContext, NodeError,
    PortError, PostconditionKind, PreconditionKind, Status,
};

use crate::{BlackboardEnv, Script, ScriptEnums, ScriptValue};

fn parse_condition_script(port_name: &str, script: &str) -> Result<Script, Error> {
    Script::parse(script).map_err(|error| {
        Error::Port(PortError::ParseFailed {
            port: port_name.to_string(),
            message: error.to_string(),
        })
    })
}

fn eval_script(
    script: &Script,
    ctx: &mut dyn NodeContext,
    enums: Option<&ScriptEnums>,
) -> Result<ScriptValue, NodeError> {
    let mut env = match enums {
        Some(enums) => BlackboardEnv::with_enums(ctx.blackboard_mut(), enums),
        None => BlackboardEnv::new(ctx.blackboard_mut()),
    };
    script
        .eval(&mut env)
        .map_err(|error| NodeError::new(format!("script error: {error}")))
}

fn compile_guard(
    kind: PreconditionKind,
    script: &str,
    enums: Option<Arc<ScriptEnums>>,
) -> Result<Box<dyn Guard>, Error> {
    let parsed = parse_condition_script(kind.attribute_name(), script)?;
    Ok(Box::new(ScriptGuard {
        kind,
        script: parsed,
        enums,
    }))
}

fn compile_hook(
    kind: PostconditionKind,
    script: &str,
    enums: Option<Arc<ScriptEnums>>,
) -> Result<Box<dyn Hook>, Error> {
    let parsed = parse_condition_script(kind.attribute_name(), script)?;
    Ok(Box::new(ScriptPostHook {
        kind,
        script: parsed,
        enums,
    }))
}

/// 脚本条件编译器（无枚举表；供 `Factory::set_condition_compiler` 使用）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptConditionCompiler;

impl ConditionCompiler for ScriptConditionCompiler {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        compile_guard(kind, script, None)
    }

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        compile_hook(kind, script, None)
    }
}

/// 带枚举常量表的条件脚本编译器。
#[derive(Debug, Clone)]
pub struct ScriptConditionCompilerWithEnums {
    enums: Arc<ScriptEnums>,
}

impl ScriptConditionCompilerWithEnums {
    pub fn new(enums: Arc<ScriptEnums>) -> Self {
        Self { enums }
    }

    pub fn enums(&self) -> &ScriptEnums {
        &self.enums
    }
}

impl ConditionCompiler for ScriptConditionCompilerWithEnums {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        compile_guard(kind, script, Some(Arc::clone(&self.enums)))
    }

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        compile_hook(kind, script, Some(Arc::clone(&self.enums)))
    }
}

struct ScriptGuard {
    kind: PreconditionKind,
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
}

impl Guard for ScriptGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let value = eval_script(&self.script, ctx, self.enums.as_deref())?;
        let truthy = value.truthy();
        Ok(match self.kind {
            PreconditionKind::FailureIf => {
                if truthy {
                    GuardOutcome::Failure
                } else {
                    GuardOutcome::Continue
                }
            }
            PreconditionKind::SuccessIf => {
                if truthy {
                    GuardOutcome::Success
                } else {
                    GuardOutcome::Continue
                }
            }
            PreconditionKind::SkipIf => {
                if truthy {
                    GuardOutcome::Skip
                } else {
                    GuardOutcome::Continue
                }
            }
            PreconditionKind::While => {
                if truthy {
                    GuardOutcome::Continue
                } else {
                    GuardOutcome::Skip
                }
            }
            PreconditionKind::OnlyIf => {
                if truthy {
                    GuardOutcome::Continue
                } else {
                    GuardOutcome::Skip
                }
            }
            PreconditionKind::OnStart => GuardOutcome::Continue,
        })
    }

    fn scope(&self) -> GuardScope {
        match self.kind {
            PreconditionKind::While => GuardScope::Always,
            _ => GuardScope::ActivationOnly,
        }
    }
}

struct ScriptPostHook {
    kind: PostconditionKind,
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
}

impl Hook for ScriptPostHook {
    fn after_tick(&mut self, ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        let should_run = match self.kind {
            PostconditionKind::OnSuccess => status == Status::Success,
            PostconditionKind::OnFailure => status == Status::Failure,
            PostconditionKind::Post => matches!(status, Status::Success | Status::Failure),
            PostconditionKind::OnHalted => false,
        };
        if should_run {
            eval_script(&self.script, ctx, self.enums.as_deref())?;
        }
        Ok(())
    }

    fn after_halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if self.kind == PostconditionKind::OnHalted {
            eval_script(&self.script, ctx, self.enums.as_deref())?;
        }
        Ok(())
    }
}
