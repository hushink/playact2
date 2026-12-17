use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, BlackboardError, Key, Node, NodeContext, NodeError, NodeKind, Output, Status,
    TreeBuilder, node,
};

fn u32_value(view: Option<&playact2::ValueView>) -> Option<u32> {
    view.and_then(|view| view.downcast_ref::<u32>().copied())
}

#[test]
fn subscribe_entry_notified_on_set_remove_unset_copy() {
    let mut bb = Blackboard::new();
    let log = Arc::new(Mutex::new(Vec::<(String, Option<u32>)>::new()));
    let log_for_cb = Arc::clone(&log);
    let _sub = bb.subscribe_entry(move |key, value| {
        log_for_cb
            .lock()
            .unwrap()
            .push((key.to_string(), u32_value(value)));
    });

    let a = Key::<u32>::new("a");
    bb.set(&a, 1).unwrap();
    assert!(matches!(
        bb.set(&Key::<String>::new("a"), "oops".to_string()),
        Err(BlackboardError::TypeMismatch { .. })
    ));
    bb.set(&a, 2).unwrap();
    assert!(bb.copy_entry("a", "b").unwrap());
    assert!(!bb.copy_entry("missing", "c").unwrap());
    assert_eq!(bb.remove(&a).unwrap(), Some(2));
    assert_eq!(bb.remove(&a).unwrap(), None);
    assert!(bb.unset("b"));
    assert!(!bb.unset("b"));

    assert_eq!(
        *log.lock().unwrap(),
        vec![
            ("a".to_string(), Some(1)),
            ("a".to_string(), Some(2)),
            ("b".to_string(), Some(2)),
            ("a".to_string(), None),
            ("b".to_string(), None),
        ]
    );
}

#[test]
fn unsubscribe_stops_callbacks_and_multiple_listeners_keep_order() {
    let mut bb = Blackboard::new();
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let order_one = Arc::clone(&order);
    let sub_one = bb.subscribe_entry(move |_, _| order_one.lock().unwrap().push("one"));
    let order_two = Arc::clone(&order);
    let sub_two = bb.subscribe_entry(move |_, _| order_two.lock().unwrap().push("two"));

    bb.set(&Key::<u32>::new("x"), 1).unwrap();
    assert_eq!(*order.lock().unwrap(), vec!["one", "two"]);

    sub_one.unsubscribe();
    order.lock().unwrap().clear();
    bb.set(&Key::<u32>::new("x"), 2).unwrap();
    assert_eq!(*order.lock().unwrap(), vec!["two"]);

    drop(sub_two);
    order.lock().unwrap().clear();
    bb.set(&Key::<u32>::new("x"), 3).unwrap();
    assert!(order.lock().unwrap().is_empty());
}

#[test]
fn tree_writes_and_node_outputs_notify_blackboard_subscribers() {
    struct WriteOut {
        out: Output<u32>,
    }

    impl Node for WriteOut {
        fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
            self.out.set(ctx, 42)?;
            Ok(Status::Success)
        }

        fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
            Ok(())
        }

        fn kind(&self) -> NodeKind {
            NodeKind::Action
        }
    }

    let mut tree = TreeBuilder::new()
        .build(node(WriteOut {
            out: Output::new(Key::new("out")),
        }))
        .unwrap();
    let log = Arc::new(Mutex::new(Vec::<(String, Option<u32>)>::new()));
    let log_for_cb = Arc::clone(&log);
    let _sub = tree.blackboard().subscribe_entry(move |key, value| {
        log_for_cb
            .lock()
            .unwrap()
            .push((key.to_string(), u32_value(value)));
    });

    tree.blackboard_mut()
        .set(&Key::<u32>::new("direct"), 7)
        .unwrap();
    tree.tick_once().unwrap();
    tree.blackboard_mut().unset("direct");

    assert_eq!(
        *log.lock().unwrap(),
        vec![
            ("direct".to_string(), Some(7)),
            ("out".to_string(), Some(42)),
            ("direct".to_string(), None),
        ]
    );
}
