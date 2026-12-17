use playact2::{Blackboard, Key};

#[test]
fn blackboard_keys_returns_sorted_key_names() {
    let mut bb = Blackboard::new();
    assert!(bb.keys().is_empty());
    bb.set(&Key::<u32>::new("b"), 1).unwrap();
    bb.set(&Key::<String>::new("a"), "x".into()).unwrap();
    bb.set(&Key::<bool>::new("c"), true).unwrap();
    assert_eq!(
        bb.keys(),
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
    bb.unset("b");
    assert_eq!(bb.keys(), vec!["a".to_string(), "c".to_string()]);
    bb.copy_entry("a", "aa").unwrap();
    assert_eq!(
        bb.keys(),
        vec!["a".to_string(), "aa".to_string(), "c".to_string()]
    );
    assert_eq!(
        bb.clear(),
        vec!["a".to_string(), "aa".to_string(), "c".to_string()]
    );
    assert!(bb.keys().is_empty());
}
