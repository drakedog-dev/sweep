//! The event logs of Windows.

use windows_sys::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender,
    EvtRenderEventXml,
};

use super::{narrow, wide};

struct Event(EVT_HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle was checked when it was taken and is closed only here
        unsafe { EvtClose(self.0) };
    }
}

/// Events that match the query as XML, newest first. Nothing when the log cannot be read.
pub fn read(log: &str, query: &str, most: usize) -> Vec<String> {
    let (log, query) = (wide(log), wide(query));
    // SAFETY: both texts end with zeros; no session means this PC
    let found = unsafe { EvtQuery(0, log.as_ptr(), query.as_ptr(), EvtQueryChannelPath | EvtQueryReverseDirection) };
    let mut out = Vec::new();
    if found == 0 {
        return out;
    }
    let found = Event(found);
    let mut buf = vec![0u16; 8192];
    while out.len() < most {
        let (mut event, mut n) = (0, 0);
        // SAFETY: room for one handle, as stated
        if unsafe { EvtNext(found.0, 1, &mut event, 5000, 0, &mut n) } == 0 || n == 0 {
            break;
        }
        let event = Event(event);
        let (mut used, mut parts) = (0, 0);
        for _ in 0..2 {
            // SAFETY: the buffer is as long as stated, in bytes
            let ok = unsafe {
                EvtRender(
                    0,
                    event.0,
                    EvtRenderEventXml,
                    (buf.len() * 2) as u32,
                    buf.as_mut_ptr().cast(),
                    &mut used,
                    &mut parts,
                )
            };
            if ok != 0 {
                out.push(narrow(&buf[..(used as usize / 2).min(buf.len())]));
                break;
            }
            buf.resize((used as usize / 2 + 1).max(buf.len()), 0); // too small: now the length is known
        }
    }
    out
}
