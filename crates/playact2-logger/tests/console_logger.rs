use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_logger::StdCoutLogger;

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn std_cout_logger_prints_human_readable_transitions_with_paths() {
    let buffer = SharedBuffer::default();
    let mut logger = StdCoutLogger::with_writer(buffer.clone());
    logger.set_timestamp_type(playact2_logger::TimestampType::Absolute);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();
    tree.tick_once().unwrap();

    let text = buffer.text();
    assert!(text.contains("root"), "{text}");
    assert!(text.contains("root/leaf"), "{text}");
    assert!(text.contains("IDLE -> SUCCESS"), "{text}");
    assert_eq!(text.lines().count(), 3, "{text}");

    let buffer2 = SharedBuffer::default();
    let mut logger2 = StdCoutLogger::with_writer(buffer2.clone());
    logger2.enable_transition_to_idle(false);
    let mut tree2 = TreeBuilder::new()
        .with_observer(Box::new(logger2))
        .build(always_success())
        .unwrap();
    tree2.tick_once().unwrap();
    tree2.halt().unwrap();
    let text2 = buffer2.text();
    assert!(!text2.contains("-> IDLE"), "{text2}");
    assert_eq!(text2.lines().count(), 1, "{text2}");
}
