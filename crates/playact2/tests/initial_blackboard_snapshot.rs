use std::sync::{Arc, Mutex};

use playact2::*;

#[derive(Clone, Default)]
struct BlackboardRecorder {
    snapshots: Arc<Mutex<Vec<BlackboardSnapshot>>>,
}

impl Observer for BlackboardRecorder {
    fn on_event(&mut self, _event: &ObserverEvent) {}

    fn on_blackboard_snapshot(&mut self, snapshot: &BlackboardSnapshot) {
        self.snapshots.lock().unwrap().push(snapshot.clone());
    }
}

#[test]
fn observers_receive_initial_added_and_broadcast_blackboard_snapshots() {
    let mut blackboard = Blackboard::new();
    blackboard.set(&Key::<u32>::new("hp"), 7).unwrap();

    let recorder = BlackboardRecorder::default();
    let seen = Arc::clone(&recorder.snapshots);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(recorder))
        .with_blackboard(blackboard)
        .build(always_success())
        .unwrap();

    {
        let snapshots = seen.lock().unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].get_as::<u32>("hp"), Some(&7));
    }

    tree.set_blackboard(&Key::<u32>::new("hp"), 9).unwrap();
    let added = BlackboardRecorder::default();
    let added_seen = Arc::clone(&added.snapshots);
    tree.add_observer(Box::new(added));
    {
        let snapshots = added_seen.lock().unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].get_as::<u32>("hp"), Some(&9));
    }

    tree.set_blackboard(&Key::<u32>::new("hp"), 11).unwrap();
    tree.broadcast_tree_snapshot();
    let snapshots = added_seen.lock().unwrap();
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[1].get_as::<u32>("hp"), Some(&11));
}
