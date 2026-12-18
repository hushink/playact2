//! Pre/post-condition script compiler: compiles reserved attributes such as `_failureIf` into Guard / Hook.

use std::sync::Arc;

use playact2::{
    ConditionCompiler, Error, Guard, GuardOutcome, GuardScope, Hook, NodeContext, NodeError,
    PortError, PostconditionKind, PreconditionKind, Status,
};

use crate::{Script, ScriptEnums, ScriptFunctions, ScriptValue};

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
    functions: Option<&Arc<ScriptFunctions>>,
) -> Result<ScriptValue, NodeError> {
    crate::nodes::run_script(script, ctx, enums, functions)
}

fn compile_guard(
    kind: PreconditionKind,
    script: &str,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
) -> Result<Box<dyn Guard>, Error> {
    let parsed = parse_condition_script(kind.attribute_name(), script)?;
    Ok(Box::new(ScriptGuard {
        kind,
        script: parsed,
        enums,
        functions,
    }))
}

fn compile_hook(
    kind: PostconditionKind,
    script: &str,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
) -> Result<Box<dyn Hook>, Error> {
    let parsed = parse_condition_script(kind.attribute_name(), script)?;
    Ok(Box::new(ScriptPostHook {
        kind,
        script: parsed,
        enums,
        functions,
    }))
}

/// Script condition compiler (no enum table; for `Factory::set_condition_compiler`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptConditionCompiler;

impl ConditionCompiler for ScriptConditionCompiler {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        compile_guard(kind, script, None, None)
    }

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        compile_hook(kind, script, None, None)
    }
}

/// Condition script compiler with an enum constant table.
#[derive(Debug, Clone)]
pub struct ScriptConditionCompilerWithEnums {
    enums: Arc<ScriptEnums>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl ScriptConditionCompilerWithEnums {
    pub fn new(enums: Arc<ScriptEnums>) -> Self {
        Self {
            enums,
            functions: None,
        }
    }

    /// Binds a shared custom function table (available to condition/postcondition scripts).
    pub fn with_functions(mut self, functions: Arc<ScriptFunctions>) -> Self {
        self.functions = Some(functions);
        self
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
        compile_guard(
            kind,
            script,
            Some(Arc::clone(&self.enums)),
            self.functions.clone(),
        )
    }

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        compile_hook(
            kind,
            script,
            Some(Arc::clone(&self.enums)),
            self.functions.clone(),
        )
    }
}

struct ScriptGuard {
    kind: PreconditionKind,
    script: Script,
    enums: Option<Arc<ScriptEnums>>,
    functions: Option<Arc<ScriptFunctions>>,
}

impl Guard for ScriptGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        let value = eval_script(
            &self.script,
            ctx,
            self.enums.as_deref(),
            self.functions.as_ref(),
        )?;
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
    functions: Option<Arc<ScriptFunctions>>,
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
            eval_script(
                &self.script,
                ctx,
                self.enums.as_deref(),
                self.functions.as_ref(),
            )?;
        }
        Ok(())
    }

    fn after_halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if self.kind == PostconditionKind::OnHalted {
            eval_script(
                &self.script,
                ctx,
                self.enums.as_deref(),
                self.functions.as_ref(),
            )?;
        }
        Ok(())
    }
}
