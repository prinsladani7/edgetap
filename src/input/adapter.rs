use std::sync::mpsc::SyncSender;

use crate::events::{InputCapabilities, InputEvent};

/// Shared contract for all EdgeTap input adapters.
/// Every adapter must declare its honest `InputCapabilities` and coordinate space.
pub trait InputAdapter: Send {
    fn start(&mut self, tx: SyncSender<InputEvent>) -> Result<(), String>;
    fn stop(&mut self) -> Result<(), String>;
    fn capabilities(&self) -> InputCapabilities;
    fn dropped_events(&self) -> u64 {
        0
    }
}

/// Bounded-channel helper that avoids stalling OS input callbacks or `WM_POINTER` handlers.
/// Never blocks: returns `false` if the queue is full so caller can bump drop/coalesce counters.
#[inline]
pub fn try_send_nonblocking(tx: &SyncSender<InputEvent>, event: InputEvent) -> bool {
    tx.try_send(event).is_ok()
}
