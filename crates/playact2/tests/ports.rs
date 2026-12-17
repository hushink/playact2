mod common;

use common::{RecordingObserver, StubContext};
use playact2::{
    BlackboardChangeKind, Error, InOut, Input, Key, ObserverEvent, Output, PortError, PortValue,
    ValueView,
};

#[test]
fn required_input_missing_errors() {
    let ctx = StubContext::new();
    let input = Input::<u32>::new(Key::new("count"));
    assert_eq!(input.key(), &Key::<u32>::new("count"));
    assert!(input.is_required());

    match input.get(&ctx).unwrap_err() {
        Error::Port(PortError::MissingValue { port }) => assert_eq!(port, "count"),
        other => panic!("unexpected error: {other:?}"),
    }
    match input.get_optional(&ctx).unwrap_err() {
        Error::Port(PortError::MissingRequired { port }) => assert_eq!(port, "count"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn input_prefers_blackboard_value_over_default() {
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("count"), 3).unwrap();
    let input = Input::<u32>::new(Key::new("count")).with_default(9);
    assert_eq!(input.get(&ctx).unwrap(), 3);
    assert_eq!(input.get_optional(&ctx).unwrap(), Some(3));
    assert_eq!(input.default_value(), Some(&9));
}

#[test]
fn input_uses_default_when_missing() {
    let ctx = StubContext::new();
    let input = Input::<u32>::new(Key::new("count")).with_default(9);
    assert_eq!(input.get(&ctx).unwrap(), 9);
    assert_eq!(input.get_optional(&ctx).unwrap(), Some(9));
}

#[test]
fn optional_input_returns_none_when_missing() {
    let ctx = StubContext::new();
    let input = Input::<u32>::new(Key::new("count")).optional();
    assert!(!input.is_required());
    assert_eq!(input.get_optional(&ctx).unwrap(), None);
    match input.get(&ctx).unwrap_err() {
        Error::Port(PortError::MissingValue { port }) => assert_eq!(port, "count"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn input_type_mismatch_returns_blackboard_error() {
    let mut ctx = StubContext::new();
    ctx.blackboard.set(&Key::<u32>::new("count"), 1).unwrap();
    let input = Input::<f64>::new(Key::new("count"));
    assert!(matches!(input.get(&ctx).unwrap_err(), Error::Blackboard(_)));
}

#[test]
fn output_set_writes_blackboard_and_notifies_observer() {
    let mut ctx = StubContext::new();
    let (observer, events) = RecordingObserver::new();
    ctx.observers.push(Box::new(observer));

    let output = Output::<u32>::new(Key::new("result"));
    assert!(output.is_required());
    output.set(&mut ctx, 5).unwrap();

    assert_eq!(
        ctx.blackboard.get(&Key::<u32>::new("result")).unwrap(),
        Some(5)
    );
    let recorded = events.borrow();
    assert_eq!(recorded.len(), 1);
    match &recorded[0] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "result");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<u32>(), Some(&5));
                }
                other => panic!("unexpected change kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn inout_reads_and_writes() {
    let mut ctx = StubContext::new();
    let (observer, events) = RecordingObserver::new();
    ctx.observers.push(Box::new(observer));

    let port = InOut::<u32>::new(Key::new("counter")).with_default(10);
    assert_eq!(port.get(&ctx).unwrap(), 10);
    port.set(&mut ctx, 11).unwrap();
    assert_eq!(port.get(&ctx).unwrap(), 11);
    assert_eq!(port.get_optional(&ctx).unwrap(), Some(11));
    assert_eq!(events.borrow().len(), 1);

    let optional = InOut::<u32>::new(Key::new("missing")).optional();
    assert_eq!(optional.get_optional(&ctx).unwrap(), None);
}

#[test]
fn port_value_conversions_for_primitives() {
    assert_eq!(u32::from_port_str("42").unwrap(), 42);
    assert_eq!(42u32.to_port_str().unwrap(), "42");
    assert_eq!(i64::from_port_str("-7").unwrap(), -7);
    assert_eq!(f64::from_port_str("2.5").unwrap(), 2.5);
    assert_eq!(2.5f64.to_port_str().unwrap(), "2.5");
    assert_eq!(String::from_port_str("abc").unwrap(), "abc");
    assert_eq!("abc".to_string().to_port_str().unwrap(), "abc");
    assert!(u32::from_port_str("nope").is_err());
}

#[test]
fn port_value_bool_matches_upstream_spellings() {
    for truthy in ["1", "true", "TRUE", "True"] {
        assert!(
            bool::from_port_str(truthy).unwrap(),
            "expected true for {truthy}"
        );
    }
    for falsy in ["0", "false", "FALSE", "False"] {
        assert!(
            !bool::from_port_str(falsy).unwrap(),
            "expected false for {falsy}"
        );
    }
    assert_eq!(true.to_port_str().unwrap(), "true");
    assert_eq!(false.to_port_str().unwrap(), "false");
    assert!(bool::from_port_str("yes").is_err());
    assert!(bool::from_port_str("").is_err());
}

#[test]
fn value_view_reports_type_name() {
    let view = ValueView::new(1u32);
    assert!(view.type_name().contains("u32"));
    assert!(view.is::<u32>());
    assert!(!view.is::<i32>());
}
