use std::error::Error as StdError;
use std::fmt;

use playact2::{
    BlackboardError, BuildError, Error, LoaderError, NodeError, NodeState, PortError,
    RegistryError, Status, TickOutcome,
};

#[test]
fn status_converts_to_node_state() {
    assert_eq!(NodeState::from(Status::Success), NodeState::Success);
    assert_eq!(NodeState::from(Status::Failure), NodeState::Failure);
    assert_eq!(NodeState::from(Status::Running), NodeState::Running);
}

#[test]
fn node_state_default_and_classification() {
    assert_eq!(NodeState::default(), NodeState::Idle);
    assert!(!NodeState::Idle.is_active());
    assert!(!NodeState::Skipped.is_active());
    assert!(NodeState::Running.is_active());
    assert!(NodeState::Success.is_active());
    assert!(NodeState::Failure.is_active());

    assert!(!NodeState::Idle.is_completed());
    assert!(!NodeState::Running.is_completed());
    assert!(!NodeState::Skipped.is_completed());
    assert!(NodeState::Success.is_completed());
    assert!(NodeState::Failure.is_completed());
}

#[test]
fn tick_outcome_maps_to_state() {
    assert_eq!(TickOutcome::from(Status::Running), TickOutcome::Running);
    assert_eq!(TickOutcome::from(Status::Success), TickOutcome::Success);
    assert_eq!(TickOutcome::from(Status::Failure), TickOutcome::Failure);
    assert_eq!(TickOutcome::Running.state(), NodeState::Running);
    assert_eq!(TickOutcome::Success.state(), NodeState::Success);
    assert_eq!(TickOutcome::Failure.state(), NodeState::Failure);
    assert_eq!(TickOutcome::Skipped.state(), NodeState::Skipped);
}

#[test]
fn skipped_status_converts_between_status_types() {
    assert_eq!(NodeState::from(Status::Skipped), NodeState::Skipped);
    assert_eq!(TickOutcome::from(Status::Skipped), TickOutcome::Skipped);
    assert_eq!(Status::from(TickOutcome::Skipped), Status::Skipped);
    assert_eq!(Status::from(TickOutcome::Running), Status::Running);
}

#[test]
fn node_error_wraps_message_and_path() {
    let err = NodeError::new("boom").at("/root/child");
    assert_eq!(err.node(), Some("/root/child"));
    assert_eq!(err.to_string(), "node '/root/child': boom");
    assert!(err.source().is_some());
}

#[derive(Debug)]
struct LowLevel;

impl fmt::Display for LowLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "low level failure")
    }
}

impl StdError for LowLevel {}

#[test]
fn node_error_wraps_std_error_source_chain() {
    let err = NodeError::with_source(LowLevel);
    assert_eq!(err.node(), None);
    assert_eq!(err.to_string(), "low level failure");
    let source = err.source().expect("source chain");
    assert_eq!(source.to_string(), "low level failure");
}

#[test]
fn error_enum_conversions_and_derived_display() {
    let port = Error::from(PortError::MissingValue {
        port: "target".into(),
    });
    assert_eq!(port.to_string(), "port 'target': missing value");
    assert!(matches!(port, Error::Port(_)));

    let port_required = Error::from(PortError::MissingRequired {
        port: "target".into(),
    });
    assert_eq!(
        port_required.to_string(),
        "required port 'target' is missing"
    );

    let mismatch = Error::from(BlackboardError::TypeMismatch {
        key: "k".into(),
        expected: "f64",
        actual: "u32",
    });
    assert_eq!(
        mismatch.to_string(),
        "blackboard key 'k': expected type 'f64', found 'u32'"
    );

    let dup = Error::from(RegistryError::DuplicateName {
        name: "MoveTo".into(),
    });
    assert_eq!(dup.to_string(), "node 'MoveTo' is already registered");

    let unknown = Error::from(RegistryError::UnknownNode {
        name: "Nope".into(),
    });
    assert_eq!(unknown.to_string(), "node 'Nope' is not registered");

    let build = Error::from(BuildError::new("bad tree"));
    assert_eq!(build.to_string(), "bad tree");

    let loader = Error::from(LoaderError::new("bad xml"));
    assert_eq!(loader.to_string(), "bad xml");

    let node = Error::from(NodeError::new("nope").at("root/a"));
    assert!(node.source().is_some());
    assert_eq!(node.source().unwrap().to_string(), "node 'root/a': nope");
}
