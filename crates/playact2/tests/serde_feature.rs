#![cfg(feature = "serde")]

use playact2::*;

fn roundtrip<T>(value: T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = serde_json::to_string(&value).unwrap();
    let back: T = serde_json::from_str(&json).unwrap();
    assert_eq!(back, value);
}

#[test]
fn core_status_and_metadata_enums_roundtrip_json() {
    for value in [
        Status::Success,
        Status::Failure,
        Status::Running,
        Status::Skipped,
    ] {
        roundtrip(value);
    }
    for value in [
        NodeState::Idle,
        NodeState::Running,
        NodeState::Success,
        NodeState::Failure,
        NodeState::Skipped,
    ] {
        roundtrip(value);
    }
    for value in [
        TickOutcome::Running,
        TickOutcome::Success,
        TickOutcome::Failure,
        TickOutcome::Skipped,
    ] {
        roundtrip(value);
    }
    for value in [
        NodeKind::Action,
        NodeKind::Condition,
        NodeKind::Control,
        NodeKind::Decorator,
    ] {
        roundtrip(value);
    }
    for value in [
        PortDirection::Input,
        PortDirection::Output,
        PortDirection::InOut,
    ] {
        roundtrip(value);
    }
    roundtrip(GuardScope::Always);
    roundtrip(GuardScope::ActivationOnly);
    for value in [
        GuardOutcome::Continue,
        GuardOutcome::Skip,
        GuardOutcome::Failure,
        GuardOutcome::Success,
    ] {
        roundtrip(value);
    }
    roundtrip(NodeId::new(7));
    roundtrip(ObserverId::new(3));
    roundtrip(GuardId::new(4));
    roundtrip(HookId::new(5));
}
