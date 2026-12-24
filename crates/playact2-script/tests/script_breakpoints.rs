use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use playact2::{
    NodeError, NodeId, Observer, ObserverEvent, TreeBuilder, node,
};
use playact2_script::{Script, ScriptEnv, ScriptError, ScriptNode, ScriptValue};

#[derive(Default)]
struct RecordingEnv {
    vars: HashMap<String, ScriptValue>,
    lines: Vec<(usize, Option<usize>)>,
    stop_line: Option<usize>,
}

impl ScriptEnv for RecordingEnv {
    fn get(&self, name: &str) -> Result<Option<ScriptValue>, ScriptError> {
        Ok(self.vars.get(name).cloned())
    }

    fn set(&mut self, name: &str, value: &ScriptValue) -> Result<(), ScriptError> {
        self.vars.insert(name.to_string(), value.clone());
        Ok(())
    }

    fn script_breakpoint(
        &mut self,
        line: usize,
        column: Option<usize>,
    ) -> Result<(), ScriptError> {
        self.lines.push((line, column));
        if self.stop_line == Some(line) {
            return Err(ScriptError::Eval(format!("stopped at {line}")));
        }
        Ok(())
    }
}

#[test]
fn script_eval_reports_line_breakpoints() {
    let script = Script::parse("let x = 1;\nx = x + 1;\nx\n").unwrap();
    let mut env = RecordingEnv::default();
    let result = script.eval(&mut env).unwrap();
    assert_eq!(result, ScriptValue::Int(2));
    assert!(
        env.lines.iter().any(|(line, _)| *line == 1),
        "missing line 1 checkpoint: {:?}",
        env.lines
    );
    assert!(
        env.lines.iter().any(|(line, _)| *line == 2),
        "missing line 2 checkpoint: {:?}",
        env.lines
    );
}

#[test]
fn script_breakpoint_error_aborts_evaluation() {
    let script = Script::parse("let x = 1;\nx = 2;\n").unwrap();
    let mut env = RecordingEnv {
        stop_line: Some(2),
        ..Default::default()
    };
    let err = script.eval(&mut env).unwrap_err();
    assert!(err.to_string().contains("stopped at 2"), "{err}");
}

#[derive(Clone, Default)]
struct LineRecorder {
    lines: Arc<Mutex<Vec<(NodeId, usize)>>>,
}

impl Observer for LineRecorder {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn on_script_breakpoint(
        &mut self,
        node: NodeId,
        line: usize,
        _column: Option<usize>,
    ) -> Result<(), NodeError> {
        self.lines.lock().unwrap().push((node, line));
        Ok(())
    }
}

#[test]
fn script_node_forwards_line_checkpoints_through_tree_observers() {
    let recorder = LineRecorder::default();
    let seen = Arc::clone(&recorder.lines);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .build(node(
            ScriptNode::new("let x = 1;\nx = 2;\n").unwrap()
        ))
        .unwrap();
    tree.tick_once().unwrap();
    let lines = seen.lock().unwrap();
    assert!(lines.iter().any(|(_, line)| *line == 1), "{lines:?}");
    assert!(lines.iter().any(|(_, line)| *line == 2), "{lines:?}");
}
