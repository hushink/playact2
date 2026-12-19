#![cfg(feature = "terminal")]

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_visualizer::VisualizerObserver;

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
fn terminal_visualizer_renders_tree_and_redraws_with_status_colors() {
    let buffer = SharedBuffer::default();
    let observer = VisualizerObserver::terminal_with_writer(buffer.clone());
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();

    let initial = buffer.text();
    assert_eq!(initial.matches("\x1b[2J").count(), 1, "{initial:?}");
    assert!(initial.contains("root"), "{initial:?}");
    assert!(initial.contains("leaf"), "{initial:?}");
    assert!(initial.contains("IDLE"), "{initial:?}");

    tree.tick_once().unwrap();
    let updated = buffer.text();
    assert_eq!(updated.matches("\x1b[2J").count(), 2, "{updated:?}");
    assert!(updated.contains("SUCCESS"), "{updated:?}");
    assert!(updated.contains("\x1b[32m"), "{updated:?}");
}
