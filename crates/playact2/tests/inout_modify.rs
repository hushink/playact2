mod common;

use common::{RecordingObserver, StubContext};
use playact2::*;

#[test]
fn inout_modify_reads_mutates_and_writes_back_with_observer_event() {
    let mut ctx = StubContext::new();
    let (observer, events) = RecordingObserver::new();
    ctx.observers.push(Box::new(observer));

    let port = InOut::<Vec<i32>>::new(Key::new("values")).with_default(vec![1]);
    port.modify(&mut ctx, |values| values.push(2)).unwrap();

    assert_eq!(port.get(&ctx).unwrap(), vec![1, 2]);
    let recorded = events.borrow();
    assert_eq!(recorded.len(), 1);
    match &recorded[0] {
        ObserverEvent::BlackboardChanged(change) => {
            assert_eq!(change.key, "values");
            match &change.kind {
                BlackboardChangeKind::Written(view) => {
                    assert_eq!(view.downcast_ref::<Vec<i32>>(), Some(&vec![1, 2]));
                }
                other => panic!("unexpected change kind: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn inout_modify_propagates_missing_value_without_writing() {
    let mut ctx = StubContext::new();
    let (observer, events) = RecordingObserver::new();
    ctx.observers.push(Box::new(observer));

    let port = InOut::<u32>::new(Key::new("missing"));
    let err = port.modify(&mut ctx, |value| *value += 1).unwrap_err();
    match err {
        Error::Port(PortError::MissingValue { port }) => assert_eq!(port, "missing"),
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(events.borrow().len(), 0);
}
